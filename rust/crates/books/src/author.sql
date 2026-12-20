SELECT jsonb_build_object(
    'id', a.id, 'openlibraryId', a.openlibrary_id, 'name', a.name, 'overview', a.overview,
    'imageUrl', a.image_url, 'monitored', a.monitored, 'monitoredAt', a.monitored_at,
    'addedAt', a.added_at,
    'qualityProfile', CASE WHEN q.id IS NOT NULL THEN jsonb_build_object('id', q.id, 'name', q.name) END,
    'rootFolder', CASE WHEN r.id IS NOT NULL THEN jsonb_build_object('id', r.id, 'path', r.path) END,
    'books', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'id', b.id, 'title', b.title, 'releaseDate', b.release_date, 'coverUrl', b.cover_url,
            'requested', b.requested, 'hasFile', b.has_file, 'seriesName', b.series_name,
            'seriesPosition', b.series_position
        ) ORDER BY b.title, b.id)
        FROM books b WHERE b.author_id = a.id
    ), '[]'::jsonb)
)
FROM authors a
LEFT JOIN quality_profiles q ON q.id = a.quality_profile_id
LEFT JOIN root_folders r ON r.id = a.root_folder_id
WHERE a.id = $1
