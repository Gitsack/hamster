-- What a member may see. These names shadow the real tables for the rest of the query, so
-- counts, paging and search never touch another person's transfers, a client or a file path.
-- $user is replaced with the bind position of the member's ID.
WITH asked AS MATERIALIZED (
    SELECT f.media_type||' '||f.external_id AS key,n.season
    FROM recommendation_feedback f JOIN users u ON u.id=f.user_id
    -- Same season rule as "My requests": the noted season, or the first one.
    CROSS JOIN LATERAL (SELECT coalesce(CASE
        WHEN u.preferences->'requestNotes'->(f.id::text)->>'stamp'=extract(epoch from f.created_at)::text
        THEN (u.preferences->'requestNotes'->(f.id::text)->>'season')::integer END,1) AS season) n
    WHERE f.user_id=$user AND f.action='requested'
), wanted AS MATERIALIZED (
    -- Resolve the requests to library IDs once. Comparing them with every download instead
    -- takes seconds on a large library. A single text key leaves the planner one join to hash.
    -- Joining on the media type as well makes it pair up every title of that type first.
    SELECT coalesce(e.id,t.id) AS id
    FROM (
        SELECT 'movie' AS kind,id,ARRAY[tmdb_id::text,id::text] AS ids FROM movies
        UNION ALL SELECT 'album',id,ARRAY[musicbrainz_release_group_id::text,id::text] FROM albums
        UNION ALL SELECT 'book',id,ARRAY[CASE WHEN kind='ebook' THEN openlibrary_id::text END,id::text] FROM books
        UNION ALL SELECT 'tv',id,ARRAY[tmdb_id::text,id::text] FROM tv_shows
    ) t CROSS JOIN LATERAL unnest(t.ids) i(id)
    JOIN asked f ON f.key=t.kind||' '||i.id
    -- Only the requested season's episodes count, never the show itself.
    LEFT JOIN episodes e ON t.kind='tv' AND e.tv_show_id=t.id
        AND (e.season_number=f.season OR (f.season=-1 AND e.season_number>0))
    WHERE t.kind<>'tv' OR e.id IS NOT NULL
), downloads AS (
    SELECT r.* FROM downloads d
    LEFT JOIN episodes e ON e.id=d.episode_id
    -- A release name is an internal too. Members see the title they asked for. The code of an
    -- import's reason only decides whether it is stuck. for_member() drops it from the rows.
    CROSS JOIN LATERAL jsonb_populate_record(d,jsonb_build_object(
        'title',coalesce((SELECT title FROM movies WHERE id=d.movie_id),
            (SELECT title FROM tv_shows WHERE id=coalesce(d.tv_show_id,e.tv_show_id)),
            (SELECT title FROM albums WHERE id=d.album_id),
            (SELECT title FROM books WHERE id=d.book_id),'Download'),
        'external_id',NULL,'output_path',NULL,'indexer_id',NULL,
        'nzb_info',CASE WHEN jsonb_typeof(d.nzb_info)='object' THEN d.nzb_info-'import'
            ||CASE WHEN jsonb_typeof(d.nzb_info->'import')='object'
                THEN jsonb_build_object('import',jsonb_build_object('code',d.nzb_info#>'{import,code}'))
                ELSE '{}' END END)) r
    -- A download belongs to exactly one of these, and one key keeps this a hash join.
    WHERE coalesce(d.movie_id,d.episode_id,d.album_id,d.book_id) IN (SELECT id FROM wanted)
), download_clients AS (SELECT * FROM download_clients WHERE false
), unmatched_files AS (SELECT * FROM unmatched_files WHERE false
), history AS (
    SELECT r.* FROM history h
    CROSS JOIN LATERAL jsonb_populate_record(h,jsonb_build_object('source_title',NULL,
        'data',jsonb_strip_nulls(jsonb_build_object('filesImported',h.data->'filesImported','retry',h.data->'retry')))) r
    WHERE h.download_id IN (SELECT id FROM downloads) AND h.event_type NOT IN ('deleted','renamed')
), 