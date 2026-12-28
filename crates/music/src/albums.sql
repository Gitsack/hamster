-- $1: artist filter, $2: album detail ID, $3: embedded artist discography.
-- 1.x uses release-group IDs only when matching a discography.
SELECT jsonb_build_object(
    'id', a.id, 'title', a.title, 'artistId', a.artist_id, 'artistName', ar.name,
    'musicbrainzId', CASE WHEN $3::boolean THEN a.musicbrainz_release_group_id ELSE a.musicbrainz_id END,
    'addedAt', a.created_at, 'albumType', a.album_type, 'secondaryTypes', a.secondary_types,
    'imageUrl', coalesce(a.image_url, CASE
        WHEN ($3 AND counts.files > 0) OR ($2::uuid IS NOT NULL AND EXISTS (
            SELECT 1 FROM track_files tf WHERE tf.album_id = a.id
        )) THEN '/api/v1/playback/artwork/' || a.id END),
    'requested', a.requested, 'trackCount', counts.tracks, 'fileCount', counts.files
) || jsonb_strip_nulls(jsonb_build_object('releaseDate', a.release_date))
  || CASE WHEN $2 IS NULL THEN '{}'::jsonb ELSE jsonb_build_object(
    'musicbrainzReleaseGroupId', a.musicbrainz_release_group_id,
    'qualityProfile', CASE WHEN q.id IS NOT NULL THEN jsonb_build_object('name',q.name) END,
    'rootFolder', CASE WHEN r.id IS NOT NULL THEN jsonb_build_object('path',r.path) END,
    'overview', a.overview, 'anyReleaseOk', a.any_release_ok,
    'tracks', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'id', t.id, 'title', t.title, 'discNumber', t.disc_number,
            'trackNumber', t.track_number, 'durationMs', t.duration_ms,
            'hasFile', t.has_file, 'trackFileId', coalesce(t.track_file_id, linked.id)
        ) ORDER BY t.disc_number, t.track_number, t.id)
        FROM tracks t
        -- Most imports link only track_files.track_id, so look the file up from that side too.
        LEFT JOIN LATERAL (
            SELECT f.id FROM track_files f
            WHERE t.track_file_id IS NULL AND f.track_id = t.id AND f.album_id = a.id
            ORDER BY f.created_at, f.id LIMIT 1
        ) linked ON true
        WHERE t.album_id = a.id
    ), '[]'::jsonb),
    'trackFiles', coalesce((
        SELECT jsonb_agg(jsonb_build_object(
            'id', f.id, 'path', f.relative_path, 'size', f.size_bytes, 'quality', f.quality,
            'downloadUrl', '/api/v1/files/tracks/' || f.id || '/download'
        ) || jsonb_strip_nulls(jsonb_build_object(
            'format', f.media_info->'codec', 'bitrate', f.media_info->'bitrate'
        )) ORDER BY f.relative_path, f.id)
        FROM track_files f WHERE f.album_id = a.id
    ), '[]'::jsonb)
) END
FROM albums a
JOIN artists ar ON ar.id = a.artist_id
LEFT JOIN quality_profiles q ON q.id = ar.quality_profile_id
LEFT JOIN root_folders r ON r.id = ar.root_folder_id
CROSS JOIN LATERAL (
    SELECT count(*) AS tracks, count(*) FILTER (WHERE has_file) AS files
    FROM tracks WHERE album_id = a.id
) counts
WHERE ($1::uuid IS NULL OR a.artist_id = $1) AND ($2 IS NULL OR a.id = $2)
ORDER BY a.release_date DESC, a.id
