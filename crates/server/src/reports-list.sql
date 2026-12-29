-- $1 limits the list to one person and leaves out who reported or resolved it.
-- $2 picks open (false) or resolved (true) reports. NULL lists both, open first.
SELECT jsonb_build_object(
    'total', (SELECT count(*) FROM problem_reports r
        WHERE ($1::uuid IS NULL OR r.user_id = $1) AND ($2::boolean IS NULL OR (r.resolved_at IS NOT NULL) = $2)),
    'items', coalesce((SELECT jsonb_agg(x.data ORDER BY x.n) FROM (
        SELECT row_number() OVER (ORDER BY r.resolved_at DESC NULLS FIRST, r.created_at DESC, r.id) AS n,
            jsonb_build_object(
                'id', r.id, 'section', r.section, 'itemId', r.item_id, 'partId', r.part_id,
                'title', r.title, 'partTitle', r.part_title, 'reason', r.reason, 'note', r.note,
                'createdAt', r.created_at, 'resolvedAt', r.resolved_at, 'reply', r.reply,
                'kind', item.kind, 'cover', item.cover, 'inLibrary', item.id IS NOT NULL,
                'hasFile', coalesce(item.has_file, false)
            ) || CASE WHEN $1 IS NULL THEN jsonb_build_object(
                'reporter', coalesce(nullif(u.full_name, ''), u.email),
                'resolvedBy', coalesce(nullif(a.full_name, ''), a.email)
            ) ELSE '{}' END AS data
        FROM problem_reports r
        JOIN users u ON u.id = r.user_id
        LEFT JOIN users a ON a.id = r.resolved_by
        LEFT JOIN LATERAL (
            SELECT id, kind::text, poster_url::text AS cover, has_file FROM movies WHERE r.section = 'movies' AND id = r.item_id
            UNION ALL
            SELECT id, NULL, poster_url, NULL FROM tv_shows WHERE r.section = 'tvshows' AND id = r.item_id
            UNION ALL
            SELECT id, NULL, image_url, EXISTS (SELECT FROM track_files f WHERE f.album_id = r.item_id) FROM albums WHERE r.section = 'albums' AND id = r.item_id
            UNION ALL
            SELECT id, NULL, image_url, NULL FROM artists WHERE r.section = 'artists' AND id = r.item_id
            UNION ALL
            SELECT id, kind, cover_url, has_file FROM books WHERE r.section = 'books' AND id = r.item_id
            UNION ALL
            SELECT id, kind, image_url, NULL FROM authors WHERE r.section = 'authors' AND id = r.item_id
        ) item ON true
        WHERE ($1 IS NULL OR r.user_id = $1) AND ($2 IS NULL OR (r.resolved_at IS NOT NULL) = $2)
        ORDER BY n
        LIMIT 200
    ) x), '[]')
)
