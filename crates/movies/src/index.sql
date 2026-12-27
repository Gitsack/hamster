-- Keep one result per movie even when legacy imports produced multiple files.
-- Don't load media_info for every file just to display the library.
SELECT json_build_object(
    'id', m.id, 'kind', m.kind, 'artistName', m.artist_name, 'tmdbId', m.tmdb_id, 'title', m.title, 'year', m.year,
    'rating', m.rating, 'genres', m.genres, 'runtime', m.runtime,
    'fileAddedAt', f.added, 'overview', m.overview, 'posterUrl', coalesce(m.poster_url,
        CASE WHEN m.kind = 'music_video' AND m.has_file THEN '/api/v1/playback/artwork/movies/' || m.id END),
    'status', m.status, 'requested', m.requested, 'monitored', m.monitored,
    'hasFile', m.has_file, 'qualityProfile', q.name, 'rootFolder', r.path,
    'addedAt', COALESCE(m.added_at, m.created_at)
)
FROM movies m
LEFT JOIN quality_profiles q ON q.id = m.quality_profile_id
LEFT JOIN root_folders r ON r.id = m.root_folder_id
LEFT JOIN (
    SELECT movie_id, MAX(COALESCE(date_added, created_at)) AS added
    FROM movie_files GROUP BY movie_id
) f ON f.movie_id = m.id
ORDER BY m.sort_title, m.id
