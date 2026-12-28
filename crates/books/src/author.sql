SELECT jsonb_build_object(
    'id', a.id, 'kind', a.kind, 'externalId', a.external_id, 'openlibraryId', a.openlibrary_id, 'name', a.name, 'overview', a.overview,
    'imageUrl', coalesce(a.image_url,
        CASE WHEN a.kind <> 'author' AND EXISTS(SELECT FROM books b WHERE b.author_id = a.id AND b.has_file)
        THEN '/api/v1/playback/artwork/authors/' || a.id END), 'monitored', a.monitored, 'monitoredAt', a.monitored_at,
    'addedAt', a.added_at,
    'qualityProfile', CASE WHEN q.id IS NOT NULL THEN jsonb_build_object('id', q.id, 'name', q.name) END,
    'rootFolder', CASE WHEN r.id IS NOT NULL THEN jsonb_build_object('id', r.id, 'path', r.path) END,
    'books', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'id', b.id, 'kind', b.kind, 'issue', b.issue, 'title', b.title, 'releaseDate', b.release_date, 'coverUrl', coalesce(b.cover_url,
                CASE WHEN EXISTS(SELECT FROM book_files f WHERE f.book_id = b.id AND f.relative_path ~* '\.(cbz|cbr|cb7|epub|pdf|m4b|m4a|mp3|flac|ogg|opus)$')
                THEN '/api/v1/playback/artwork/books/' || b.id END),
            'requested', b.requested, 'hasFile', b.has_file, 'seriesName', b.series_name,
            'seriesPosition', b.series_position,
            'file', (SELECT jsonb_build_object('id', f.id, 'path', f.relative_path) FROM book_files f WHERE f.book_id = b.id
                ORDER BY coalesce(f.date_added, f.created_at) DESC, f.id LIMIT 1)
        ) ORDER BY CASE WHEN a.kind <> 'author' THEN b.series_position END, b.title, b.id)
        FROM books b WHERE b.author_id = a.id
    ), '[]'::jsonb)
)
FROM authors a
LEFT JOIN quality_profiles q ON q.id = a.quality_profile_id
LEFT JOIN root_folders r ON r.id = a.root_folder_id
WHERE a.id = $1
