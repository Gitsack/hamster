-- Count files, not entire artist discographies or author bibliographies.
WITH patience AS (
    -- Same as in jobs/src/classified.sql.
    SELECT CASE WHEN EXISTS (SELECT FROM pg_locks l JOIN pg_stat_activity a USING (pid)
            WHERE l.locktype='advisory' AND l.granted AND l.objsubid=1
              AND l.database=(SELECT oid FROM pg_database WHERE datname=current_database())
              AND l.classid=1214344521 AND l.objid IN (1836085876,1836085877)
              AND a.xact_start > now()-interval '3 hours')
          OR EXISTS (SELECT FROM public.downloads WHERE status='completed' AND updated_at > now()-interval '2 minutes')
        THEN interval '1 day' ELSE interval '10 minutes' END AS time
), shelves AS (
    SELECT 'movies' AS section, count(*) FILTER (WHERE has_file) AS owned,
        count(*) FILTER (WHERE NOT has_file AND (requested OR monitored)) AS wanted, 0 AS creators FROM movies
    UNION ALL
    SELECT 'tvshows', count(*) FILTER (WHERE has_file),
        count(*) FILTER (WHERE requested AND NOT has_file AND (air_date IS NULL OR air_date <= current_date)),
        count(DISTINCT tv_show_id) FILTER (WHERE has_file)
    FROM episodes
    UNION ALL
    SELECT 'books', count(*) FILTER (WHERE has_file), count(*) FILTER (WHERE requested AND NOT has_file),
        count(DISTINCT author_id) FILTER (WHERE has_file)
    FROM books
    UNION ALL
    SELECT 'albums', count(*) FILTER (WHERE f.album_id IS NOT NULL),
        count(*) FILTER (WHERE a.requested AND f.album_id IS NULL),
        count(DISTINCT artist_id) FILTER (WHERE f.album_id IS NOT NULL)
    FROM albums a LEFT JOIN (SELECT DISTINCT album_id FROM track_files) f ON f.album_id=a.id
), recent AS (
    SELECT CASE WHEN h.movie_id IS NOT NULL THEN 'movies'
                WHEN coalesce(h.tv_show_id,e.tv_show_id) IS NOT NULL THEN 'tvshows'
                WHEN h.album_id IS NOT NULL THEN 'albums' ELSE 'books' END AS section,
        coalesce(h.movie_id,h.tv_show_id,e.tv_show_id,h.album_id,h.book_id) AS id,
        h.created_at
    FROM history h LEFT JOIN episodes e ON e.id=h.episode_id
    WHERE h.event_type='import_completed'
    ORDER BY h.created_at DESC LIMIT 100
), files AS (
    SELECT 'movies' AS section, movie_id AS id, coalesce(date_added,created_at) AS created_at,true AS on_disk FROM movie_files
    UNION ALL SELECT 'tvshows',tv_show_id,coalesce(date_added,created_at),true FROM episode_files
    UNION ALL SELECT 'books',book_id,coalesce(date_added,created_at),true FROM book_files
    UNION ALL SELECT 'albums',album_id,coalesce(date_added,created_at),true FROM track_files
    UNION ALL SELECT *,false FROM recent
), imports AS (
    SELECT section,id,max(created_at) AS imported
    FROM files WHERE id IS NOT NULL GROUP BY section,id HAVING count(*) FILTER (WHERE on_disk)>0
    ORDER BY imported DESC LIMIT 12
), additions AS (
    SELECT i.*,coalesce(m.title,t.title,a.title,b.title) AS title,
        coalesce(m.poster_url,t.poster_url,a.image_url,b.cover_url) AS art,
        coalesce(m.tmdb_id,t.tmdb_id) AS "tmdbId"
    FROM imports i
    LEFT JOIN movies m ON i.section='movies' AND m.id=i.id
    LEFT JOIN tv_shows t ON i.section='tvshows' AND t.id=i.id
    LEFT JOIN albums a ON i.section='albums' AND a.id=i.id
    LEFT JOIN books b ON i.section='books' AND b.id=i.id
)
SELECT json_build_object(
    'shelves',(SELECT json_object_agg(section,json_build_object('owned',owned,'wanted',wanted,'creators',creators)) FROM shelves),
    'recent',coalesce((SELECT json_agg(additions ORDER BY imported DESC) FROM additions WHERE title IS NOT NULL),'[]'),
    'clients',(SELECT count(*) FROM download_clients WHERE enabled),
    'indexers',(SELECT count(*) FROM indexers WHERE enabled),
    'prowlarr',EXISTS(SELECT FROM prowlarr_configs WHERE sync_enabled),
    'stuck',coalesce((SELECT json_agg(title) FROM (
        SELECT title FROM downloads WHERE status='importing'
        -- Same rule as in jobs/src/classified.sql.
        AND (coalesce(nzb_info#>>'{import,code}','settling')<>'settling'
            OR coalesce(greatest(completed_at,updated_at),'-infinity') < now()-(SELECT time FROM patience))
        ORDER BY updated_at LIMIT 3
    ) d),'[]')
)
