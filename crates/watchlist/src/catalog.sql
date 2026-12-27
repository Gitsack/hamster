-- Movie and TV feedback uses TMDB IDs, with a local fallback for manual titles.
-- Albums and books may be identified by either the legacy local ID or a provider ID.
WITH catalog(kind,section,id,external_id,provider_id,requested,available) AS NOT MATERIALIZED (
    SELECT 'movie','movies',m.id,coalesce(m.tmdb_id,m.id::text),m.tmdb_id,m.requested,m.has_file
    FROM movies m
    UNION ALL
    SELECT 'tv','tvshows',t.id,coalesce(t.tmdb_id,t.id::text),t.tmdb_id,t.requested,
        EXISTS(SELECT FROM episodes e WHERE e.tv_show_id=t.id AND e.has_file)
    FROM tv_shows t
    UNION ALL
    SELECT 'album','albums',a.id,a.id::text,a.musicbrainz_release_group_id::text,a.requested,
        EXISTS(SELECT FROM track_files f WHERE f.album_id=a.id)
    FROM albums a
    UNION ALL
    SELECT 'book','books',b.id,b.id::text,CASE WHEN b.kind='ebook' THEN b.openlibrary_id END,b.requested,b.has_file
    FROM books b
)
