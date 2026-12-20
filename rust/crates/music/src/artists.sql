-- $1: optional artist ID. Unmonitored artists without requests or files
-- stay out of the library, but remain directly accessible by ID.
WITH catalog AS (
    SELECT a.artist_id, a.requested, a.release_date, a.id, a.image_url,
           EXISTS (SELECT 1 FROM track_files f WHERE f.album_id = a.id) AS owned
    FROM albums a
    WHERE $1::uuid IS NULL OR a.artist_id = $1
), totals AS (
    SELECT artist_id,
           count(*) FILTER (WHERE owned) AS owned,
           count(*) FILTER (WHERE requested) AS requested,
           (array_agg(coalesce(image_url, '/api/v1/playback/artwork/' || id)
             ORDER BY release_date DESC, id) FILTER (WHERE image_url IS NOT NULL OR owned))[1] AS cover
    FROM catalog GROUP BY artist_id
)
SELECT jsonb_build_object(
    'id', a.id, 'name', a.name, 'sortName', a.sort_name,
    'musicbrainzId', a.musicbrainz_id, 'status', a.status,
    'artistType', a.artist_type, 'country', a.country, 'monitored', a.monitored,
    'qualityProfile', CASE WHEN q.id IS NOT NULL THEN jsonb_build_object('id',q.id,'name',q.name) END,
    'rootFolder', CASE WHEN r.id IS NOT NULL THEN jsonb_build_object('id',r.id,'path',r.path) END
) || CASE WHEN $1 IS NULL THEN jsonb_build_object(
    'imageUrl', coalesce(nullif(a.image_url,''), t.cover),
    'addedAt', coalesce(a.added_at, a.created_at),
    'ownedAlbumCount', coalesce(t.owned, 0), 'requestedAlbumCount', coalesce(t.requested, 0),
    'albumCount', coalesce(t.owned + t.requested, 0)
) ELSE jsonb_build_object(
    'imageUrl', a.image_url, 'overview', a.overview, 'disambiguation', a.disambiguation,
    'monitoredAt', a.monitored_at
) || jsonb_strip_nulls(jsonb_build_object('formedAt',a.formed_at,'endedAt',a.ended_at)) END
FROM artists a
LEFT JOIN totals t ON a.id = t.artist_id
LEFT JOIN quality_profiles q ON q.id = a.quality_profile_id
LEFT JOIN root_folders r ON r.id = a.root_folder_id
WHERE a.id = $1 OR ($1 IS NULL AND (a.monitored OR t.owned > 0 OR t.requested > 0))
ORDER BY a.sort_name, a.name, a.id
