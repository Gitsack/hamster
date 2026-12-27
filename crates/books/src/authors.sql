SELECT jsonb_build_object(
    'id', a.id, 'kind', a.kind, 'name', a.name, 'overview', a.overview, 'imageUrl', coalesce(a.image_url,
        CASE WHEN a.kind <> 'author' AND t.owned > 0 THEN '/api/v1/playback/artwork/authors/' || a.id END),
    'monitored', a.monitored, 'ownedBookCount', coalesce(t.owned, 0),
    'requestedBookCount', coalesce(t.wanted, 0), 'bookCount', coalesce(t.owned + t.wanted, 0),
    'qualityProfile', q.name, 'rootFolder', r.path, 'addedAt', a.added_at
)
FROM authors a
LEFT JOIN (
    SELECT author_id, count(*) FILTER (WHERE has_file) AS owned,
        count(*) FILTER (WHERE requested AND NOT has_file) AS wanted
    FROM books WHERE requested OR has_file GROUP BY author_id
) t ON t.author_id = a.id
LEFT JOIN quality_profiles q ON q.id = a.quality_profile_id
LEFT JOIN root_folders r ON r.id = a.root_folder_id
WHERE a.monitored OR a.kind <> 'author' OR t.author_id IS NOT NULL
ORDER BY a.sort_name, a.name, a.id
