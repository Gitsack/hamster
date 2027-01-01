-- The first rule of ready.sql that a waiting download does not meet.
SELECT CASE
    WHEN d.output_path IS NULL THEN 'missing'
    WHEN d.completed_at IS NULL OR d.completed_at >= now() - interval '1 minute' THEN 'settling'
    WHEN d.album_id IS NOT NULL OR d.release_id IS NOT NULL
      OR (d.tv_show_id IS NOT NULL AND d.episode_id IS NULL) THEN 'pack'
    WHEN num_nonnulls(d.movie_id,d.episode_id,d.book_id)<>1
      OR coalesce(d.nzb_info,'{}'::jsonb) @> '{"manualImportOnly":true}'::jsonb THEN 'unlinked'
    WHEN EXISTS (SELECT FROM downloads other WHERE other.id<>d.id
      AND other.status IN ('queued','downloading','paused','importing')
      AND (other.output_path=d.output_path OR other.movie_id=d.movie_id
           OR other.episode_id=d.episode_id OR other.book_id=d.book_id)) THEN 'duplicate'
    ELSE 'busy' END
FROM downloads d WHERE d.id=$1 AND d.status='importing'
