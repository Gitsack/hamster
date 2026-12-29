-- Only project public fields. The pg driver used by 1.x exposes bigints as strings.
SELECT json_build_object(
    'id', m.id, 'kind', m.kind, 'artistName', m.artist_name, 'tmdbId', m.tmdb_id, 'imdbId', m.imdb_id, 'title', m.title,
    'originalTitle', m.original_title, 'year', m.year, 'overview', m.overview,
    'releaseDate', m.release_date, 'runtime', m.runtime, 'status', m.status,
    'posterUrl', coalesce(m.poster_url,
        CASE WHEN m.kind = 'music_video' AND m.has_file THEN '/api/v1/playback/artwork/movies/' || m.id END), 'backdropUrl', m.backdrop_url, 'rating', m.rating,
    'genres', m.genres, 'requested', m.requested, 'monitored', m.monitored,
    'hasFile', m.has_file, 'addedAt', m.added_at,
    'upcoming', NOT coalesce(m.has_file,false) AND coalesce(m.release_date>current_date,m.year>extract(year FROM current_date),false),
    'qualityProfile', CASE WHEN q.id IS NOT NULL THEN json_build_object(
        'id', q.id, 'name', q.name, 'mediaType', q.media_type, 'cutoff', q.cutoff,
        'items', q.items, 'upgradeAllowed', q.upgrade_allowed, 'requirements', q.requirements,
        'minSizeMb', q.min_size_mb, 'maxSizeMb', q.max_size_mb,
        'createdAt', q.created_at, 'updatedAt', q.updated_at
    ) END,
    'rootFolder', CASE WHEN r.id IS NOT NULL THEN json_build_object(
        'id', r.id, 'name', r.name, 'path', r.path, 'mediaType', r.media_type,
        'accessible', r.accessible, 'freeSpaceBytes', r.free_space_bytes::text,
        'totalSpaceBytes', r.total_space_bytes::text, 'lastScannedAt', r.last_scanned_at,
        'scanStatus', r.scan_status, 'createdAt', r.created_at, 'updatedAt', r.updated_at
    ) END,
    'movieFile', CASE WHEN f.id IS NOT NULL THEN json_build_object(
        'id', f.id, 'path', f.relative_path, 'size', f.size_bytes::text,
        'quality', f.quality, 'mediaInfo', f.media_info, 'versionLabel', f.version_label,
        'downloadUrl', '/api/v1/files/movies/' || f.id::text || '/download'
    ) END
)
FROM movies m
LEFT JOIN quality_profiles q ON q.id = m.quality_profile_id
LEFT JOIN root_folders r ON r.id = m.root_folder_id
LEFT JOIN movie_files f ON f.movie_id = m.id
WHERE m.id = $1
ORDER BY COALESCE(f.date_added, f.created_at) DESC, f.id
LIMIT 1
