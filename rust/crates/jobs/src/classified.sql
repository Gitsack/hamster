-- Keep this projection consistent with app/utils/failure_severity.ts.
WITH classified AS (
    SELECT d.*,
        status='failed' AND coalesce(nzb_info @> '{"archivedFailure":true}'::jsonb,false) AS archived,
        CASE WHEN status <> 'failed' THEN NULL
            WHEN EXISTS (SELECT 1 FROM movie_files WHERE movie_id=d.movie_id)
              OR EXISTS (SELECT 1 FROM episode_files WHERE episode_id=d.episode_id)
              OR EXISTS (SELECT 1 FROM track_files f JOIN tracks t ON f.track_id=t.id WHERE t.album_id=d.album_id)
              OR EXISTS (SELECT 1 FROM book_files WHERE book_id=d.book_id)
              OR error_message ILIKE '%existing file is larger%' THEN 'info'
            WHEN error_message ~* 'not-complete|cannot be completed|incomplete|missing articles|out of retention|crc error|par2|repair failed|verification failed|unpack failed|extraction failed|damaged|corrupt|no valid duration|password protected|encrypted|no (video|audio|book) files found|timed out|timeout|fetch failed|url fetching failed|maximum retries|could not reach indexer|returned http|connection reset|connection refused|econnreset|temporarily unavailable|copyfile|the download folder exists but the file is missing' THEN 'warning'
            ELSE 'error'
        END AS severity,
        status='importing' AND coalesce(greatest(completed_at,updated_at),'-infinity')
            < now() - interval '10 minutes' AS stuck
    FROM downloads d
)
