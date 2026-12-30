-- $2 NULL is the whole show overview. Only load file metadata on season drilldown.
WITH active AS (
    SELECT DISTINCT episode_id FROM downloads
    WHERE tv_show_id = $1 AND status IN ('queued', 'downloading', 'paused', 'importing')
), files AS (
    SELECT DISTINCT ON (episode_id) *
    FROM episode_files
    WHERE tv_show_id = $1
    ORDER BY episode_id, COALESCE(date_added, created_at) DESC, id
)
SELECT json_build_object(
    'id', s.id, 'seasonNumber', s.season_number, 'title', s.title, 'overview', s.overview,
    'airDate', s.air_date, 'posterUrl', s.poster_url, 'episodeCount', s.episode_count,
    'downloadedCount', count(*) FILTER (WHERE e.has_file),
    'downloadingCount', count(a.episode_id),
    'requestedCount', count(*) FILTER (WHERE e.requested AND NOT e.has_file AND a.episode_id IS NULL),
    -- Reflect the original stale season flag correction without updating the source DB.
    'requested', s.requested AND ($2 IS NOT NULL OR count(a.episode_id) > 0
        OR count(*) FILTER (WHERE e.requested AND NOT e.has_file) > 0),
    'episodes', COALESCE(json_agg(json_build_object(
        'id', e.id, 'episodeNumber', e.episode_number, 'title', e.title, 'overview', e.overview,
        -- Counted on the server's clock, like Calendar. The browser may be a day off.
        'airDate', e.air_date, 'daysUntil', e.air_date-current_date, 'runtime', e.runtime, 'stillUrl', e.still_url,
        'episodeFileId', COALESCE(f.id,e.episode_file_id), 'requested', e.requested, 'hasFile', e.has_file, 'downloading', a.episode_id IS NOT NULL,
        'qualityAssessment', NULL,
        'episodeFile', CASE WHEN $2::integer IS NOT NULL AND f.id IS NOT NULL THEN json_build_object(
            'id', f.id, 'path', f.relative_path, 'size', f.size_bytes::text,
            'quality', f.quality, 'mediaInfo', f.media_info,
            'downloadUrl', '/api/v1/files/episodes/' || f.id::text || '/download'
        ) END
    ) ORDER BY e.episode_number) FILTER (WHERE e.id IS NOT NULL), '[]'::json)
)
FROM seasons s
LEFT JOIN episodes e ON e.season_id = s.id AND e.tv_show_id = s.tv_show_id
LEFT JOIN active a ON a.episode_id = e.id
LEFT JOIN files f ON f.episode_id = e.id
WHERE s.tv_show_id = $1 AND ($2 IS NULL OR s.season_number = $2)
GROUP BY s.id
ORDER BY s.season_number
