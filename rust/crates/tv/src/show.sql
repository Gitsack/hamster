SELECT json_build_object(
    'id', t.id, 'seriesType', coalesce(t.series_type, 'standard'), 'alternateTitles', t.alternate_titles, 'tmdbId', t.tmdb_id, 'title', t.title, 'originalTitle', t.original_title,
    'year', t.year, 'overview', t.overview, 'firstAired', t.first_aired, 'status', t.status,
    'network', t.network, 'posterUrl', t.poster_url, 'backdropUrl', t.backdrop_url,
    'rating', t.rating, 'genres', t.genres, 'requested', t.requested, 'monitored', t.monitored,
    'seasonCount', t.season_count, 'episodeCount', t.episode_count, 'addedAt', t.added_at,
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
    ) END
)
FROM tv_shows t
LEFT JOIN quality_profiles q ON q.id = t.quality_profile_id
LEFT JOIN root_folders r ON r.id = t.root_folder_id
WHERE t.id = $1
