SELECT jsonb_build_object(
    'id', f.id, 'trackId', t.id, 'title', t.title, 'trackNumber', t.track_number,
    'discNumber', t.disc_number, 'duration', nullif(t.duration_ms, 0) / 1000.0,
    'album', jsonb_build_object('id', a.id, 'title', a.title, 'coverUrl',
        coalesce(a.image_url, '/api/v1/playback/artwork/' || a.id)),
    'artist', jsonb_build_object('id', ar.id, 'name', ar.name),
    'streamUrl', '/api/v1/playback/stream/' || f.id,
    'quality', f.quality
) || jsonb_strip_nulls(jsonb_build_object(
    'format', f.media_info->'codec', 'bitrate', f.media_info->'bitrate',
    'sampleRate', f.media_info->'sampleRate'
))
FROM track_files f
JOIN tracks t ON t.id = f.track_id AND t.album_id = f.album_id
JOIN albums a ON a.id = f.album_id
JOIN artists ar ON ar.id = a.artist_id
WHERE ($1::uuid IS NULL OR f.id = $1) AND ($2::uuid IS NULL OR f.album_id = $2)
ORDER BY t.disc_number, t.track_number, f.id
