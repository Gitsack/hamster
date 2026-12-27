-- $1 selects a single book with full metadata. $2 and $3 filter list requests.
SELECT jsonb_build_object(
    'id', b.id, 'kind', b.kind, 'issue', b.issue, 'narrator', b.narrator,
    'durationMinutes', b.duration_minutes, 'title', b.title, 'authorId', b.author_id, 'authorName', a.name,
    'releaseDate', b.release_date, 'coverUrl', coalesce(b.cover_url,
        CASE WHEN f.info->>'path' ~* '\.(cbz|cbr|cb7|epub|pdf|m4b|m4a|mp3|flac|ogg|opus)$' THEN '/api/v1/playback/artwork/books/' || b.id END), 'file', f.info,
    'requested', b.requested, 'hasFile', b.has_file, 'seriesName', b.series_name,
    'seriesPosition', b.series_position, 'addedAt', coalesce(b.added_at, b.created_at)
) || CASE WHEN $1::uuid IS NULL THEN '{}'::jsonb ELSE jsonb_build_object(
    'openlibraryId', b.openlibrary_id, 'isbn', b.isbn, 'isbn13', b.isbn13,
    'overview', b.overview, 'pageCount', b.page_count, 'publisher', b.publisher,
    'rating', b.rating, 'genres', b.genres, 'bookFile', f.info,
    'audioFiles', CASE WHEN b.kind = 'audiobook' THEN coalesce((
        SELECT jsonb_agg(jsonb_build_object('id', x.id, 'path', x.relative_path,
            'part', x.part_number, 'size', x.size_bytes) ORDER BY x.part_number, x.relative_path, x.id)
        FROM book_files x WHERE x.book_id = b.id
    ), '[]'::jsonb) END,
    'author', jsonb_build_object('id', a.id, 'kind', a.kind, 'name', a.name, 'imageUrl', a.image_url,
        'overview', a.overview, 'monitored', a.monitored, 'openlibraryId', a.openlibrary_id),
    'qualityProfile', CASE WHEN q.id IS NOT NULL THEN jsonb_build_object('name', q.name) END,
    'rootFolder', CASE WHEN r.id IS NOT NULL THEN jsonb_build_object('path', r.path) END
) END
FROM books b
JOIN authors a ON a.id = b.author_id
LEFT JOIN quality_profiles q ON $1::uuid IS NOT NULL AND q.id = a.quality_profile_id
LEFT JOIN root_folders r ON $1::uuid IS NOT NULL AND r.id = a.root_folder_id
LEFT JOIN (
    SELECT DISTINCT ON (book_id) book_id, jsonb_build_object(
        'id', id, 'path', relative_path, 'size', size_bytes, 'format', format,
        'addedAt', coalesce(date_added, created_at)
    ) AS info
    FROM book_files
    WHERE $1::uuid IS NULL OR book_id = $1
    ORDER BY book_id, coalesce(date_added, created_at) DESC, id
) f ON f.book_id = b.id
WHERE ($1::uuid IS NULL OR b.id = $1)
  AND ($2::uuid IS NULL OR b.author_id = $2)
  AND (NOT $3::boolean OR b.requested OR b.has_file)
ORDER BY b.sort_title, b.title, b.id
