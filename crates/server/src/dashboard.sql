-- Count files, not entire artist discographies or author bibliographies.
-- Films known to be unreleased are upcoming, as in crates/movies/src/index.sql.
WITH shelves AS (
    SELECT 'movies' AS section, count(*) FILTER (WHERE has_file) AS owned,
        count(*) FILTER (WHERE NOT has_file AND (requested OR monitored) AND NOT unreleased) AS wanted,
        count(*) FILTER (WHERE NOT has_file AND (requested OR monitored) AND unreleased) AS upcoming, 0 AS creators
    FROM (SELECT *,coalesce(release_date>current_date,year>extract(year FROM current_date),false) AS unreleased FROM movies) m
    UNION ALL
    SELECT 'tvshows', count(*) FILTER (WHERE has_file),
        count(*) FILTER (WHERE requested AND NOT has_file AND (air_date IS NULL OR air_date <= current_date)), 0,
        count(DISTINCT tv_show_id) FILTER (WHERE has_file)
    FROM episodes
    UNION ALL
    SELECT 'books', count(*) FILTER (WHERE has_file), count(*) FILTER (WHERE requested AND NOT has_file), 0,
        count(DISTINCT author_id) FILTER (WHERE has_file)
    FROM books
    UNION ALL
    SELECT 'albums', count(*) FILTER (WHERE f.album_id IS NOT NULL),
        count(*) FILTER (WHERE a.requested AND f.album_id IS NULL), 0,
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
    'shelves',(SELECT json_object_agg(section,json_build_object('owned',owned,'wanted',wanted,'upcoming',upcoming,'creators',creators)) FROM shelves),
    'recent',coalesce((SELECT json_agg(additions ORDER BY imported DESC) FROM additions WHERE title IS NOT NULL),'[]'),
    'clients',(SELECT count(*) FROM download_clients WHERE enabled),
    'indexers',(SELECT count(*) FROM indexers WHERE enabled),
    'prowlarr',EXISTS(SELECT FROM prowlarr_configs WHERE sync_enabled),
    'stuck',coalesce((SELECT json_agg(title) FROM (
        SELECT title FROM downloads WHERE status='importing'
        AND coalesce(greatest(completed_at,updated_at),'-infinity') < now()-interval '10 minutes'
        ORDER BY updated_at LIMIT 3
    ) d),'[]')
)
