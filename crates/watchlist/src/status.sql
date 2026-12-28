-- One row per provider key: the matching library entry, its file coverage, whether it
-- is wanted, and the newest active transfer. $1 is the section, $2 the provider keys.
-- Creators aggregate their albums or books. TV counts aired regular episodes only.
WITH keys(key) AS (SELECT DISTINCT unnest($2::text[])),
entry(key,id,files,total,wanted) AS (
    SELECT DISTINCT ON (m.tmdb_id) m.tmdb_id,m.id,m.has_file::int,1,coalesce(m.requested,false)
    FROM movies m JOIN keys k ON k.key=m.tmdb_id WHERE $1='movies' AND m.kind='movie'
    UNION ALL
    SELECT DISTINCT ON (t.tmdb_id) t.tmdb_id,t.id,
        (SELECT count(*) FROM episodes e WHERE e.tv_show_id=t.id AND e.season_number>0 AND e.has_file)::int,
        (SELECT count(*) FROM episodes e WHERE e.tv_show_id=t.id AND e.season_number>0
            AND (e.has_file OR e.air_date<=current_date))::int,
        coalesce(t.requested,false) OR EXISTS(SELECT FROM episodes e WHERE e.tv_show_id=t.id AND e.requested AND NOT e.has_file)
    FROM tv_shows t JOIN keys k ON k.key=t.tmdb_id WHERE $1='tvshows'
    UNION ALL
    SELECT DISTINCT ON (a.musicbrainz_release_group_id) a.musicbrainz_release_group_id::text,a.id,
        (SELECT count(*) FROM tracks r WHERE r.album_id=a.id AND r.has_file)::int,
        (SELECT count(*) FROM tracks r WHERE r.album_id=a.id)::int,a.requested
    FROM albums a JOIN keys k ON k.key=a.musicbrainz_release_group_id::text WHERE $1='albums'
    UNION ALL
    SELECT DISTINCT ON (b.openlibrary_id) b.openlibrary_id,b.id,coalesce(b.has_file,false)::int,1,coalesce(b.requested,false)
    FROM books b JOIN keys k ON k.key=b.openlibrary_id WHERE $1='books' AND b.kind='ebook'
    UNION ALL
    SELECT DISTINCT ON (p.musicbrainz_id) p.musicbrainz_id::text,p.id,
        (SELECT count(*) FROM tracks r JOIN albums a ON a.id=r.album_id WHERE a.artist_id=p.id AND a.monitored AND r.has_file)::int,
        (SELECT count(*) FROM tracks r JOIN albums a ON a.id=r.album_id WHERE a.artist_id=p.id AND a.monitored)::int,
        EXISTS(SELECT FROM albums a WHERE a.artist_id=p.id AND a.requested)
    FROM artists p JOIN keys k ON k.key=p.musicbrainz_id::text WHERE $1='artists'
    UNION ALL
    SELECT DISTINCT ON (p.openlibrary_id) p.openlibrary_id,p.id,
        (SELECT count(*) FROM books b WHERE b.author_id=p.id AND b.has_file)::int,
        (SELECT count(*) FROM books b WHERE b.author_id=p.id)::int,
        EXISTS(SELECT FROM books b WHERE b.author_id=p.id AND b.requested)
    FROM authors p JOIN keys k ON k.key=p.openlibrary_id WHERE $1='authors'
)
SELECT k.key,e.id,coalesce(e.files,0),coalesce(e.total,0),
    coalesce(e.wanted,false) OR EXISTS(SELECT FROM recommendation_feedback f
        WHERE f.action='requested' AND f.external_id=k.key AND f.media_type=CASE $1
            WHEN 'movies' THEN 'movie' WHEN 'tvshows' THEN 'tv' WHEN 'albums' THEN 'album' WHEN 'books' THEN 'book' END),
    (SELECT d.id FROM downloads d
        WHERE d.status IN ('queued','downloading','paused','importing') AND CASE $1
            WHEN 'movies' THEN d.movie_id=e.id
            WHEN 'tvshows' THEN d.tv_show_id=e.id
            WHEN 'albums' THEN d.album_id=e.id
            WHEN 'books' THEN d.book_id=e.id
            WHEN 'artists' THEN d.album_id IN (SELECT a.id FROM albums a WHERE a.artist_id=e.id)
            WHEN 'authors' THEN d.book_id IN (SELECT b.id FROM books b WHERE b.author_id=e.id)
        END
        ORDER BY d.created_at DESC LIMIT 1)
FROM keys k LEFT JOIN entry e ON e.key=k.key
