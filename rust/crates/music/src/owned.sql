SELECT t.musicbrainz_id, a.musicbrainz_release_group_id, t.title, a.id, f.id
FROM tracks t
JOIN albums a ON a.id = t.album_id
LEFT JOIN track_files f ON f.album_id = a.id AND
    (f.id = t.track_file_id OR (t.track_file_id IS NULL AND f.track_id = t.id))
WHERE t.has_file AND (t.musicbrainz_id = ANY($1) OR a.musicbrainz_release_group_id = ANY($2))
ORDER BY f.id NULLS LAST
