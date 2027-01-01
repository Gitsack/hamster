SELECT d.output_path, CASE WHEN b.kind='audiobook' THEN 'audiobooks' ELSE d.media_type END AS media, coalesce(m.id,e.id,b.id) AS target,
       coalesce(m.title,t.title,b.title) AS title, d.title AS release,
       CASE WHEN m.id IS NOT NULL THEN coalesce(m.year::text,'')
            WHEN e.id IS NOT NULL THEN concat('s', to_char(e.season_number,'FM00'), 'e', lpad(e.episode_number::text,greatest(2,length(e.episode_number::text)),'0'))
            ELSE a.name END AS detail
FROM downloads d
LEFT JOIN movies m ON m.id=d.movie_id
LEFT JOIN episodes e ON e.id=d.episode_id
LEFT JOIN tv_shows t ON t.id=e.tv_show_id
LEFT JOIN books b ON b.id=d.book_id
LEFT JOIN authors a ON a.id=b.author_id
WHERE d.id=$1 AND d.status='importing' AND d.progress=100 AND d.remaining_bytes=0
  AND d.completed_at < now() - interval '1 minute'
  AND d.output_path IS NOT NULL AND d.error_message IS NULL
  AND NOT (coalesce(d.nzb_info,'{}'::jsonb) @> '{"manualImportOnly":true}'::jsonb)
  AND d.album_id IS NULL AND d.release_id IS NULL
  AND num_nonnulls(d.movie_id,d.episode_id,d.book_id)=1
  AND ((d.media_type='movies' AND m.id IS NOT NULL AND d.tv_show_id IS NULL)
    OR (d.media_type='books' AND b.id IS NOT NULL AND d.tv_show_id IS NULL)
    OR (d.media_type='tv' AND t.id IS NOT NULL AND (d.tv_show_id IS NULL OR d.tv_show_id=t.id)
        AND e.season_number BETWEEN 0 AND 99 AND e.episode_number BETWEEN 1 AND 9999))
  AND NOT EXISTS (
      SELECT FROM downloads other
      WHERE other.id<>d.id AND other.status IN ('queued','downloading','paused','importing')
      AND (other.output_path=d.output_path OR other.movie_id=d.movie_id
           OR other.episode_id=d.episode_id OR other.book_id=d.book_id)
  )
FOR UPDATE OF d SKIP LOCKED
