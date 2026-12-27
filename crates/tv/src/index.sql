SELECT json_build_object(
    'id', t.id, 'seriesType', coalesce(t.series_type, 'standard'), 'tmdbId', t.tmdb_id, 'title', t.title, 'year', t.year,
    'rating', t.rating, 'genres', t.genres, 'overview', t.overview,
    'posterUrl', t.poster_url, 'status', t.status, 'network', t.network,
    'requested', t.requested, 'monitored', t.monitored,
    'seasonCount', t.season_count, 'episodeCount', t.episode_count,
    'downloadedEpisodeCount', COALESCE(e.downloaded, 0),
    'qualityProfile', q.name, 'rootFolder', r.path,
    'addedAt', COALESCE(t.added_at, t.created_at)
)
FROM tv_shows t
LEFT JOIN quality_profiles q ON q.id = t.quality_profile_id
LEFT JOIN root_folders r ON r.id = t.root_folder_id
LEFT JOIN (
    SELECT tv_show_id, count(*) AS downloaded
    FROM episodes WHERE has_file GROUP BY tv_show_id
) e ON e.tv_show_id = t.id
ORDER BY t.sort_title, t.id
