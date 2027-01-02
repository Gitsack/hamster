-- One row per provider key: the matching library entry, its file coverage, whether it
-- is wanted, the newest active transfer and the member's own request. $1 is the section,
-- $2 the provider keys, $3 the account and $4 whether it is an administrator.
-- Only administrators learn that somebody else asked for a title.
-- Creators aggregate their albums or books. TV counts aired regular episodes only.
WITH keys(key) AS (SELECT DISTINCT unnest($2::text[])),
entry(key,id,files,total,wanted) AS (
    SELECT DISTINCT ON (m.tmdb_id) m.tmdb_id,m.id,m.has_file::int,1,coalesce(m.requested,false)
    FROM movies m JOIN keys k ON k.key=m.tmdb_id WHERE $1='movies' AND m.kind='movie'
    UNION ALL
    SELECT DISTINCT ON (t.tmdb_id) t.tmdb_id,t.id,
        (SELECT count(*) FROM episodes e WHERE e.tv_show_id=t.id AND e.season_number>0 AND e.has_file)::int,
        (SELECT count(*) FROM episodes e WHERE e.tv_show_id=t.id AND e.season_number>0
            AND (e.has_file OR e.air_date<=current_date))::int,
        coalesce(t.requested,false) OR EXISTS(SELECT FROM episodes e WHERE e.tv_show_id=t.id AND e.requested AND NOT e.has_file)
    FROM tv_shows t JOIN keys k ON k.key=t.tmdb_id WHERE $1='tvshows'
    UNION ALL
    SELECT DISTINCT ON (a.musicbrainz_release_group_id) a.musicbrainz_release_group_id::text,a.id,
        (SELECT count(*) FROM tracks r WHERE r.album_id=a.id AND r.has_file)::int,
        (SELECT count(*) FROM tracks r WHERE r.album_id=a.id)::int,a.requested
    FROM albums a JOIN keys k ON k.key=a.musicbrainz_release_group_id::text WHERE $1='albums'
    UNION ALL
    SELECT DISTINCT ON (b.openlibrary_id) b.openlibrary_id,b.id,coalesce(b.has_file,false)::int,1,coalesce(b.requested,false)
    FROM books b JOIN keys k ON k.key=b.openlibrary_id WHERE $1='books' AND b.kind='ebook'
    UNION ALL
    SELECT DISTINCT ON (p.musicbrainz_id) p.musicbrainz_id::text,p.id,
        (SELECT count(*) FROM tracks r JOIN albums a ON a.id=r.album_id WHERE a.artist_id=p.id AND a.monitored AND r.has_file)::int,
        (SELECT count(*) FROM tracks r JOIN albums a ON a.id=r.album_id WHERE a.artist_id=p.id AND a.monitored)::int,
        EXISTS(SELECT FROM albums a WHERE a.artist_id=p.id AND a.requested)
    FROM artists p JOIN keys k ON k.key=p.musicbrainz_id::text WHERE $1='artists'
    UNION ALL
    SELECT DISTINCT ON (p.openlibrary_id) p.openlibrary_id,p.id,
        (SELECT count(*) FROM books b WHERE b.author_id=p.id AND b.has_file)::int,
        (SELECT count(*) FROM books b WHERE b.author_id=p.id)::int,
        EXISTS(SELECT FROM books b WHERE b.author_id=p.id AND b.requested)
    FROM authors p JOIN keys k ON k.key=p.openlibrary_id WHERE $1='authors'
), asked(external_id,user_id,created_at,note) AS (
    SELECT f.external_id,f.user_id,f.created_at,
        CASE WHEN u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
            THEN u.preferences->'requestNotes'->(f.id::text) END
    FROM recommendation_feedback f LEFT JOIN users u ON u.id=f.user_id
    WHERE f.action='requested' AND f.media_type=CASE $1
        WHEN 'movies' THEN 'movie' WHEN 'tvshows' THEN 'tv' WHEN 'albums' THEN 'album' WHEN 'books' THEN 'book' END
        AND ($4 OR f.user_id=$3)
)
SELECT k.key,e.id,coalesce(e.files,0),coalesce(e.total,0),
    coalesce(e.wanted,false) OR CASE WHEN $4 THEN EXISTS(SELECT FROM asked f WHERE f.external_id=k.key)
        ELSE coalesce(mine.state='pending',false) END,
    (SELECT d.id FROM downloads d
        WHERE d.status IN ('queued','downloading','paused','importing') AND CASE $1
            WHEN 'movies' THEN d.movie_id=e.id
            WHEN 'tvshows' THEN d.tv_show_id=e.id
            WHEN 'albums' THEN d.album_id=e.id
            WHEN 'books' THEN d.book_id=e.id
            WHEN 'artists' THEN d.album_id IN (SELECT a.id FROM albums a WHERE a.artist_id=e.id)
            WHEN 'authors' THEN d.book_id IN (SELECT b.id FROM books b WHERE b.author_id=e.id)
        END
        ORDER BY d.created_at DESC LIMIT 1),
    mine.state,
    -- An unreleased film in the library, as in crates/movies/src/index.sql.
    CASE WHEN NOT coalesce(m.has_file,false) AND coalesce(m.release_date>current_date,m.year>extract(year FROM current_date),false)
        THEN jsonb_build_object('releaseDate',m.release_date,'year',m.year) END
FROM keys k LEFT JOIN entry e ON e.key=k.key
LEFT JOIN movies m ON $1='movies' AND m.id=e.id
-- The same states as My requests. A request made from the library may carry its local ID.
LEFT JOIN LATERAL (
    SELECT CASE
        WHEN CASE WHEN $1='tvshows' THEN (SELECT bool_and(coalesce(ep.requested OR ep.has_file,false)) FROM episodes ep
                WHERE ep.tv_show_id=e.id AND (ep.season_number=s.season OR (s.season=-1 AND ep.season_number>0)))
            ELSE e.wanted OR (e.total>0 AND e.files>=e.total) END THEN 'approved'
        WHEN f.note->>'declined'='true' THEN 'declined'
        ELSE 'pending' END AS state
    FROM asked f CROSS JOIN LATERAL (SELECT coalesce((f.note->>'season')::integer,1) AS season) s
    WHERE NOT $4 AND f.external_id IN (k.key,e.id::text)
    ORDER BY f.created_at DESC LIMIT 1
) mine ON true
