-- Older imports may link only one side of the track/file relationship.
WITH reverse_link AS (
    SELECT DISTINCT ON (track_file_id) track_file_id, id, album_id
    FROM tracks
    WHERE track_file_id IS NOT NULL AND ($1::uuid IS NULL OR album_id = $1)
    ORDER BY track_file_id, id
)
SELECT CASE WHEN $1 IS NOT NULL THEN
    jsonb_build_object(
        'id', f.id, 'path', f.relative_path, 'relativePath', f.relative_path,
        'size', f.size_bytes::text, 'quality', f.quality,
        'track', CASE WHEN t.id IS NOT NULL THEN jsonb_build_object(
            'id', t.id, 'title', t.title, 'discNumber', t.disc_number,
            'trackNumber', t.track_number) END
    ) || jsonb_strip_nulls(jsonb_build_object(
        'format', f.media_info->'codec', 'bitrate', f.media_info->'bitrate',
        'sampleRate', f.media_info->'sampleRate', 'channels', f.media_info->'channels'
    ))
ELSE jsonb_build_object(
    'id', f.id, 'path', f.relative_path, 'size', f.size_bytes, 'format', f.quality,
    'addedAt', coalesce(f.date_added, f.created_at),
    'title', coalesce(t.title, regexp_replace(f.relative_path, '^.*/', '')),
    'duration', round(nullif(t.duration_ms, 0) / 1000.0),
    'artist', ar.name, 'album', a.title, 'albumId', a.id, 'trackId', t.id,
    'coverUrl', coalesce(a.image_url, '/api/v1/playback/artwork/' || a.id)
) END
FROM track_files f
JOIN albums a ON a.id = f.album_id
JOIN artists ar ON ar.id = a.artist_id
LEFT JOIN reverse_link r ON f.track_id IS NULL AND r.track_file_id = f.id AND r.album_id = a.id
LEFT JOIN tracks t ON t.id = coalesce(f.track_id, r.id) AND t.album_id = a.id
-- Same sort key as web/src/sort.ts: skip leading punctuation and an English article.
CROSS JOIN LATERAL (
    SELECT coalesce(nullif(regexp_replace(lower(coalesce(t.title, f.relative_path)),'^[[:space:][:punct:]¡¿«»“”‘’„]*((the|an|a)[[:space:]]+(?=[^[:space:]]))?',''),''),lower(coalesce(t.title, f.relative_path))) AS title,
        coalesce(nullif(regexp_replace(lower(a.title),'^[[:space:][:punct:]¡¿«»“”‘’„]*((the|an|a)[[:space:]]+(?=[^[:space:]]))?',''),''),lower(a.title)) AS album,
        coalesce(nullif(regexp_replace(lower(ar.name),'^[[:space:][:punct:]¡¿«»“”‘’„]*((the|an|a)[[:space:]]+(?=[^[:space:]]))?',''),''),lower(ar.name)) AS artist
) k
WHERE ($1 IS NULL OR a.id = $1)
    AND ($2::text = '' OR strpos(lower(concat_ws(' ', ar.name, a.title, t.title, f.relative_path)), lower($2)) > 0)
ORDER BY CASE WHEN $5='Name (A–Z)' THEN k.title END,
    CASE WHEN $5='Name (Z–A)' THEN k.title END DESC,
    CASE WHEN $5='Recently Added' THEN coalesce(f.date_added,f.created_at) END DESC,
    CASE WHEN $5='Oldest Added' THEN coalesce(f.date_added,f.created_at) END,
    CASE WHEN $5='Album' THEN k.album END,
    CASE WHEN $5='File Size' THEN f.size_bytes END DESC,
    k.artist, k.album, a.id, f.relative_path, f.id
LIMIT $3 OFFSET $4
