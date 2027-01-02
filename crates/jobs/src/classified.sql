-- 'error' needs a decision. 'warning' and 'info' are routine and can be archived in bulk.
WITH classified AS (
    SELECT d.*,
        status='failed' AND coalesce(nzb_info @> '{"archivedFailure":true}'::jsonb,false) AS archived,
        CASE WHEN status <> 'failed' THEN NULL
            WHEN EXISTS (SELECT 1 FROM movie_files WHERE movie_id=d.movie_id)
              OR EXISTS (SELECT 1 FROM episode_files WHERE episode_id=d.episode_id)
              OR EXISTS (SELECT 1 FROM track_files f JOIN tracks t ON f.track_id=t.id WHERE t.album_id=d.album_id)
              OR EXISTS (SELECT 1 FROM book_files WHERE book_id=d.book_id)
              OR error_message ILIKE '%existing file is larger%' THEN 'info'
            -- The release itself is unusable. Checked first because these messages can also mention missing articles.
            WHEN error_message ~* 'crc (error|failed)|par2|not enough repair blocks|(repair|verification|unpack|unpacking|extraction) failed|damaged|corrupt|password protected|requires a password|encrypted|encryption' THEN 'error'
            WHEN error_message ~* 'not-complete|cannot be completed|incomplete|missing articles|not on your server|out of retention|no valid duration|no (video|audio|book) files found|timed out|timeout|fetch failed|url fetching failed|maximum retries|could not reach indexer|returned http|connection reset|connection refused|econnreset|temporarily unavailable|copyfile|the download folder exists but the file is missing' THEN 'warning'
            ELSE 'error'
        END AS severity,
        -- The monitor watches progress and sets this flag. See monitor.rs.
        status='downloading' AND coalesce(nzb_info @> '{"stalled":true}'::jsonb,false) AS stalled,
        -- Imports only: transfers that stop moving are 'stalled'.
        -- A reason from the importer counts at once, like in importStep() in queue.ts. 'settling' only
        -- says that the download just finished. It stays when later attempts save no reason.
        status='importing' AND (coalesce(nzb_info#>>'{import,code}','settling')<>'settling'
            OR coalesce(greatest(completed_at,updated_at),'-infinity') < now() - interval '10 minutes') AS stuck
    FROM downloads d
)
