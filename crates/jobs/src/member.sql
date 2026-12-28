-- What a member may see. These names shadow the real tables for the rest of the query, so
-- counts, paging and search never touch another person's transfers, a client or a file path.
-- $user is replaced with the bind position of the member's ID.
WITH downloads AS (
    SELECT r.* FROM downloads d
    LEFT JOIN episodes e ON e.id=d.episode_id
    -- A release name is an internal too. Members see the title they asked for.
    CROSS JOIN LATERAL jsonb_populate_record(d,jsonb_build_object(
        'title',coalesce((SELECT title FROM movies WHERE id=d.movie_id),
            (SELECT title FROM tv_shows WHERE id=coalesce(d.tv_show_id,e.tv_show_id)),
            (SELECT title FROM albums WHERE id=d.album_id),
            (SELECT title FROM books WHERE id=d.book_id),'Download'),
        'external_id',NULL,'output_path',NULL,'indexer_id',NULL)) r
    WHERE EXISTS (
        SELECT FROM recommendation_feedback f JOIN users u ON u.id=f.user_id
        -- Same season rule as "My requests": the noted season, or the first one.
        CROSS JOIN LATERAL (SELECT coalesce(CASE
            WHEN u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
            THEN (u.preferences->'requestNotes'->(f.id::text)->>'season')::integer END,1) AS season) n
        WHERE f.user_id=$user AND f.action='requested' AND CASE f.media_type
            WHEN 'movie' THEN EXISTS(SELECT FROM movies m WHERE m.id=d.movie_id
                AND f.external_id IN (m.tmdb_id,m.id::text))
            WHEN 'album' THEN EXISTS(SELECT FROM albums a WHERE a.id=d.album_id
                AND f.external_id IN (a.musicbrainz_release_group_id::text,a.id::text))
            WHEN 'book' THEN EXISTS(SELECT FROM books b WHERE b.id=d.book_id
                AND f.external_id IN (CASE WHEN b.kind='ebook' THEN b.openlibrary_id END,b.id::text))
            ELSE EXISTS(SELECT FROM tv_shows s WHERE s.id=e.tv_show_id
                AND f.external_id IN (s.tmdb_id,s.id::text)
                AND (e.season_number=n.season OR (n.season=-1 AND e.season_number>0))) END
    )
), download_clients AS (SELECT * FROM download_clients WHERE false
), unmatched_files AS (SELECT * FROM unmatched_files WHERE false
), history AS (
    SELECT r.* FROM history h
    CROSS JOIN LATERAL jsonb_populate_record(h,jsonb_build_object('source_title',NULL,
        'data',jsonb_strip_nulls(jsonb_build_object('filesImported',h.data->'filesImported')))) r
    WHERE h.download_id IN (SELECT id FROM downloads) AND h.event_type NOT IN ('deleted','renamed')
), 
