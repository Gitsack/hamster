-- Appended to the shared catalog.sql. $1 one person, $2 one request, $3 only people
-- with a push device. Every value is a fact; lib.rs decides what to announce.
, asked AS (
    SELECT f.id,f.user_id,f.media_type,f.external_id,f.created_at,f.title,f.poster_url,
        CASE WHEN u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
            THEN u.preferences->'requestNotes'->(f.id::text) END AS note,
        u.preferences->'resume' AS resume,a.had,a.reason,a.read,a.sent
    FROM recommendation_feedback f JOIN users u ON u.id=f.user_id
    LEFT JOIN request_answers a ON a.request_id=f.id AND a.asked_at=f.created_at
    WHERE f.action='requested' AND ($1::uuid IS NULL OR f.user_id=$1) AND ($2::uuid IS NULL OR f.id=$2)
        AND (NOT $3 OR EXISTS(SELECT FROM push_devices d WHERE d.user_id=f.user_id))
), found AS (
    SELECT a.*,c.section,c.id AS item,coalesce((a.note->>'season')::integer,1) AS season
    FROM asked a LEFT JOIN LATERAL (
        SELECT * FROM catalog WHERE kind=a.media_type AND a.external_id IN (external_id,provider_id,id::text)
        ORDER BY id LIMIT 1
    ) c ON true
)
SELECT jsonb_build_object(
    'request',f.id,'user',f.user_id,'mediaType',f.media_type,'externalId',f.external_id,
    'askedAt',f.created_at,'title',coalesce(t.title,f.title,'Untitled'),'art',coalesce(t.art,f.poster_url),
    'section',f.section,'item',f.item,'declined',coalesce(f.note->>'declined'='true',false),
    'reason',f.reason,'had',f.had,'read',coalesce(f.read,'{}'),'sent',coalesce(f.sent,'{}'),
    'whole',f.media_type='tv' AND f.season=-1,
    'scopes',coalesce(s.scopes,'[]'))
FROM found f
LEFT JOIN LATERAL (
    SELECT title::text,poster_url::text AS art FROM movies WHERE f.media_type='movie' AND id=f.item
    UNION ALL SELECT title,poster_url FROM tv_shows WHERE f.media_type='tv' AND id=f.item
    UNION ALL SELECT title,image_url FROM albums WHERE f.media_type='album' AND id=f.item
    UNION ALL SELECT title,cover_url FROM books WHERE f.media_type='book' AND id=f.item
) t ON true
LEFT JOIN LATERAL (
    -- Movies. Converted versions are not a new file.
    SELECT jsonb_build_array(jsonb_build_object('total',1,'present',m.has_file::integer,'play',(
            SELECT jsonb_build_object('kind','movie','rank',0,'files',jsonb_build_array(jsonb_build_object(
                'id',x.id,'title',m.title,'subtitle',coalesce(m.year::text,''),'duration',m.runtime*60)
                || coalesce((SELECT jsonb_build_object('start',r->'start','transcode',r->'transcode','at',r->'at')
                    FROM jsonb_array_elements(f.resume) r WHERE r->>'id'=x.id::text LIMIT 1),'{}')))
            FROM movie_files x WHERE x.movie_id=m.id AND x.version_label IS NULL
            ORDER BY coalesce(x.date_added,x.created_at) DESC,x.id LIMIT 1))) AS scopes
    FROM movies m WHERE f.media_type='movie' AND m.id=f.item
    UNION ALL
    SELECT jsonb_agg(z.scope ORDER BY z.n)
    FROM (
        SELECT e.season_number AS n,jsonb_build_object('season',e.season_number,'total',count(*),
            'present',count(*) FILTER (WHERE e.has_file),'last',max(e.episode_number),
            'final',max(s.final_episode),'checked',max(s.guide_checked_at),
            'provider',bool_or(w.tmdb_id ~ '^[1-9][0-9]{0,8}$'),'added',coalesce((
                SELECT jsonb_agg(at ORDER BY at) FROM (
                    SELECT coalesce(x.date_added,x.created_at) AS at FROM episode_files x
                    WHERE x.tv_show_id=f.item AND x.version_label IS NULL
                      AND EXISTS(SELECT FROM episodes o WHERE o.tv_show_id=x.tv_show_id AND o.season_number=e.season_number
                          AND (o.id=x.episode_id OR o.episode_file_id=x.id))
                ) q WHERE at>f.created_at),'[]'),'play',(
                SELECT jsonb_build_object('kind','episode','rank',p.rank,'season',p.season_number,'episode',p.episode_number,
                    'files',jsonb_build_array(jsonb_build_object('id',p.file,'title',coalesce(p.title,'Episode '||p.episode_number),
                        'subtitle',concat(t.title,' · S',p.season_number,' E',p.episode_number),
                        'show',t.title,'duration',p.runtime*60) || p.mark))
                FROM (
                    -- As on the show's page: resume, then what follows the last episode seen,
                    -- then the first unwatched one, then the first.
                    SELECT c.season_number,c.episode_number,c.title,c.runtime,x.id AS file,coalesce(r.mark,'{}') AS mark,
                        CASE WHEN r.mark IS NOT NULL THEN 0
                             WHEN EXISTS(SELECT FROM user_watched v WHERE v.user_id=f.user_id AND v.kind='episode' AND v.item_id=c.id) THEN 3
                             WHEN (c.season_number,c.episode_number)>(l.season_number,l.episode_number) THEN 1
                             ELSE 2 END AS rank
                    FROM episodes c
                    JOIN LATERAL (
                        SELECT i.id FROM episode_files i WHERE i.tv_show_id=c.tv_show_id AND i.version_label IS NULL
                          AND (i.episode_id=c.id OR i.id=c.episode_file_id)
                        ORDER BY coalesce(i.date_added,i.created_at) DESC,i.id LIMIT 1
                    ) x ON true
                    LEFT JOIN LATERAL (
                        SELECT jsonb_build_object('start',m->'start','transcode',m->'transcode','at',m->'at') AS mark
                        FROM jsonb_array_elements(f.resume) m
                        WHERE m->>'id'=x.id::text AND (m->>'at')::timestamptz>now()-interval '30 days' LIMIT 1
                    ) r ON true
                    LEFT JOIN LATERAL (
                        SELECT o.season_number,o.episode_number FROM user_watched v JOIN episodes o ON o.id=v.episode_id
                        WHERE v.user_id=f.user_id AND v.kind='episode' AND o.tv_show_id=c.tv_show_id AND o.season_number>0
                        ORDER BY v.watched_at DESC,o.season_number DESC,o.episode_number DESC LIMIT 1
                    ) l ON true
                    WHERE c.tv_show_id=f.item AND c.season_number=e.season_number AND c.has_file
                    ORDER BY rank,(r.mark->>'at')::timestamptz DESC NULLS LAST,c.episode_number LIMIT 1
                ) p)) AS scope
        FROM episodes e JOIN tv_shows w ON w.id=e.tv_show_id
        LEFT JOIN seasons s ON s.id=e.season_id
        WHERE f.media_type='tv' AND e.tv_show_id=f.item
          AND (e.season_number=f.season OR (f.season=-1 AND e.season_number>0))
        GROUP BY e.season_number
    ) z HAVING count(*)>0
    UNION ALL
    SELECT jsonb_build_array(jsonb_build_object('total',nullif(c.total,0),'present',greatest(c.present,least(n.files,1)),'added',coalesce(n.added,'[]'),'play',n.play))
    FROM albums a
    CROSS JOIN LATERAL (SELECT count(*) AS total,count(*) FILTER (WHERE has_file) AS present FROM tracks WHERE album_id=a.id) c
    CROSS JOIN LATERAL (
        SELECT count(*) AS files,
            jsonb_agg(at ORDER BY at) FILTER (WHERE at>f.created_at) AS added,
            CASE WHEN count(*)>0 THEN jsonb_build_object('kind','stream','rank',0,'files',jsonb_agg(jsonb_build_object(
                'id',id,'title',title,'subtitle',a.title,'artist',artist,'album',a.title,'duration',duration)
                ORDER BY disc_number NULLS LAST,track_number NULLS LAST,relative_path)) END AS play
        FROM (
            SELECT x.id,x.relative_path,coalesce(x.date_added,x.created_at) AS at,k.disc_number,k.track_number,
                coalesce(k.title,regexp_replace(x.relative_path,'^.*/','')) AS title,k.duration_ms/1000 AS duration,
                (SELECT name FROM artists WHERE id=a.artist_id) AS artist
            FROM track_files x LEFT JOIN LATERAL (
                SELECT * FROM tracks t WHERE t.album_id=a.id AND (t.id=x.track_id OR t.track_file_id=x.id)
                ORDER BY t.disc_number,t.track_number LIMIT 1
            ) k ON true
            WHERE x.album_id=a.id
        ) q
    ) n
    WHERE f.media_type='album' AND a.id=f.item
    UNION ALL
    SELECT jsonb_build_array(jsonb_build_object('total',CASE WHEN b.kind='audiobook' THEN NULL ELSE 1 END,
            'present',CASE WHEN b.kind='audiobook' THEN n.files ELSE b.has_file::integer END,'added',coalesce(n.added,'[]'),'play',n.play))
    FROM books b CROSS JOIN LATERAL (
        SELECT count(*) AS files,
            jsonb_agg(at ORDER BY at) FILTER (WHERE at>f.created_at) AS added,
            CASE WHEN count(*)>0 THEN jsonb_build_object('rank',0,'kind',CASE WHEN b.kind='audiobook' THEN 'audiobook' ELSE 'book' END,
                'files',jsonb_agg(jsonb_build_object('id',x.id,'path',x.relative_path,'subtitle',(SELECT name FROM authors WHERE id=b.author_id),
                    'title',b.title||CASE WHEN x.part_number IS NULL THEN '' ELSE ' · Part '||x.part_number END)
                    || coalesce((SELECT jsonb_build_object('start',r->'start','transcode',r->'transcode','at',r->'at','duration',r->'duration')
                        FROM jsonb_array_elements(f.resume) r WHERE r->>'id'=x.id::text LIMIT 1),'{}')
                    ORDER BY CASE WHEN b.kind='audiobook' THEN x.part_number END NULLS LAST,
                        CASE WHEN b.kind='audiobook' THEN NULL ELSE at END DESC,x.relative_path)) END AS play
        FROM (SELECT *,coalesce(date_added,created_at) AS at FROM book_files WHERE book_id=b.id) x
    ) n
    WHERE f.media_type='book' AND b.id=f.item
) s ON true
-- One page needs no more. Sending and upgrading go through all of them.
ORDER BY f.created_at DESC,f.id LIMIT CASE WHEN $1::uuid IS NOT NULL THEN 2000 END
