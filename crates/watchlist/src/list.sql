, personal AS (
    -- Sharing a display name is opt-in for one request only. Never return an
    -- email, account ID, private feedback, or arbitrary remote poster URL.
    SELECT f.*, CASE WHEN u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
        THEN u.preferences->'requestNotes'->(f.id::text) END AS note,
        u.full_name
    FROM recommendation_feedback f LEFT JOIN users u ON u.id=f.user_id
    WHERE f.action=$2 AND ($3 OR f.user_id=$1)
), grouped AS (
    SELECT media_type,external_id,max(title) AS title,max(year) AS year,
        CASE WHEN NOT $3 THEN max(poster_url)
             WHEN media_type IN ('movie','tv') THEN 'https://image.tmdb.org/t/p/w342/'||
               max(substring(poster_url FROM '^https://image[.]tmdb[.]org/t/p/(?:w[0-9]{2,4}|original)/([A-Za-z0-9_-]{1,80}[.](?:jpg|png))$'))
        END AS poster_url,
        CASE WHEN NOT $3 THEN (array_agg(to_jsonb(genres)))[1] END AS genres,
        CASE WHEN $3 THEN count(*) END AS votes,
        CASE WHEN $3 THEN array_agg(full_name ORDER BY created_at)
            FILTER (WHERE note->>'share'='true' AND length(trim(full_name))>0) END AS requesters,
        CASE WHEN media_type='tv' AND $2='requested' THEN coalesce((note->>'season')::integer,1) END AS season,
        bool_and(coalesce(note->>'declined','')='true') AS declined,
        max(created_at) AS created_at
    -- A declined request leaves the review. Asking again starts a new one.
    FROM personal WHERE NOT $3 OR note->>'declined' IS DISTINCT FROM 'true' GROUP BY media_type, external_id, season
), titles AS (
    SELECT p.*,c.section,c.id,c.available AS owned,c.requested,
        CASE p.media_type
          WHEN 'movie' THEN (SELECT title FROM movies WHERE id=c.id)
          WHEN 'book' THEN (SELECT title FROM books WHERE id=c.id)
          WHEN 'album' THEN (SELECT title FROM albums WHERE id=c.id)
          WHEN 'tv' THEN (SELECT title FROM tv_shows WHERE id=c.id)
        END AS library_title,
        CASE p.media_type
          WHEN 'movie' THEN (SELECT poster_url FROM movies WHERE id=c.id)
          WHEN 'book' THEN (SELECT cover_url FROM books WHERE id=c.id)
          WHEN 'album' THEN (SELECT image_url FROM albums WHERE id=c.id)
          WHEN 'tv' THEN coalesce((SELECT poster_url FROM seasons WHERE tv_show_id=c.id AND season_number=p.season),
            (SELECT poster_url FROM tv_shows WHERE id=c.id))
        END AS artwork,
        CASE p.media_type
          WHEN 'movie' THEN (SELECT release_date FROM movies WHERE id=c.id)
          WHEN 'book' THEN (SELECT release_date FROM books WHERE id=c.id)
          WHEN 'album' THEN (SELECT release_date FROM albums WHERE id=c.id)
          WHEN 'tv' THEN (SELECT min(air_date) FROM episodes WHERE tv_show_id=c.id AND air_date>=current_date AND NOT has_file
            AND (p.season IS NULL OR season_number=p.season OR (p.season=-1 AND season_number>0)))
        END AS release
    FROM grouped p LEFT JOIN LATERAL (
        SELECT * FROM catalog WHERE kind=p.media_type AND p.external_id IN (external_id,provider_id,id::text)
        ORDER BY id LIMIT 1
    ) c ON true
), scoped AS (
    SELECT t.*,ep.total,ep.present,
      coalesce(CASE WHEN season IS NOT NULL THEN ep.complete ELSE owned END,false) AS available,
      coalesce(CASE WHEN season IS NOT NULL THEN ep.wanted ELSE requested END,false) AS wanted
    FROM titles t
    LEFT JOIN LATERAL (
        SELECT count(*) AS total,count(*) FILTER (WHERE has_file) AS present,
            bool_and(coalesce(has_file,false)) AS complete,bool_and(coalesce(episodes.requested OR has_file,false)) AS wanted
        FROM episodes WHERE tv_show_id=t.id AND (season_number=t.season OR (t.season=-1 AND season_number>0))
    ) ep ON t.season IS NOT NULL
)
SELECT json_build_object(
    'mediaType',p.media_type,'externalId',p.external_id,'title',coalesce(p.library_title,p.title),
    'posterUrl',coalesce(p.artwork,p.poster_url),'year',p.year,'genres',p.genres,'votes',p.votes,
    'createdAt',p.created_at,'section',p.section,'id',p.id,'season',p.season,
    'available',p.available,'inQueue',p.wanted,'requesters',p.requesters,'releaseDate',p.release,
    -- Films and episodes count down on the server's clock, which also decides what is upcoming.
    'daysUntil',CASE WHEN p.media_type IN ('movie','tv') THEN p.release-current_date END,
    'status',CASE WHEN p.available THEN 'available'
        WHEN d.status IS NOT NULL THEN d.status WHEN p.wanted THEN 'requested'
        WHEN $2='requested' AND p.declined THEN 'declined'
        WHEN $2='requested' THEN 'pending' ELSE 'saved' END,
    'episodes',p.total,'onDisk',p.present,'progress',d.progress
)
FROM scoped p
-- Saving is private and is not a request, so a saved title never shows someone else's transfer.
LEFT JOIN LATERAL (
    SELECT status,progress FROM downloads d
    WHERE $2='requested' AND p.id IS NOT NULL AND (
        (p.media_type='movie' AND movie_id=p.id) OR (p.media_type='book' AND book_id=p.id)
        OR (p.media_type='album' AND album_id=p.id)
        OR (p.media_type='tv' AND tv_show_id=p.id AND (p.season IS NULL OR EXISTS(
           SELECT FROM episodes e WHERE e.id=d.episode_id AND e.tv_show_id=p.id
             AND (e.season_number=p.season OR (p.season=-1 AND e.season_number>0))))))
    AND (status IN ('queued','downloading','importing','paused')
        OR (status='failed' AND created_at>=p.created_at AND NOT coalesce(nzb_info @> '{"archivedFailure":true}'::jsonb,false)))
    ORDER BY status='failed', created_at DESC LIMIT 1
) d ON NOT p.available
WHERE NOT $3 OR (NOT p.available AND NOT p.wanted)
ORDER BY p.created_at DESC, p.external_id LIMIT 1000
