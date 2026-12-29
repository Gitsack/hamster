-- Appended to candidates.sql. The one title whose turn it is.
SELECT c.section,c.parent_id,c.item_id,c.title,c.profile_id,c.file_id,c.quality,c.cutoff
FROM candidates c
LEFT JOIN app_settings a ON a.key='searchAttempt:'||c.item_id
WHERE c.section=ANY($1) AND c.profile_id IS NOT NULL
    AND ($3::uuid IS NULL OR c.item_id=$3)
    AND (a.key IS NULL OR (a.value->>'phase'='sending' AND a.value->>'attempt' = $4::text) OR (a.value->>'phase' NOT IN ('sending','hold') AND
        ($3 IS NOT NULL OR a.updated_at < now() - CASE
           WHEN a.value->>'phase'='checking' THEN interval '5 minutes'
           WHEN c.file_id IS NOT NULL THEN interval '1 day'
           WHEN a.value->>'phase'='suggested' THEN interval '6 hours'
           ELSE interval '30 minutes' END)))
    -- An administrator paused retries of this title. Upgrades keep their own schedule.
    AND ($3 IS NOT NULL OR c.file_id IS NOT NULL
         OR NOT EXISTS (SELECT FROM app_settings p WHERE p.key='retryPause:'||c.item_id))
    -- The client's storage failed ($5), not the release. Wait 30 minutes, then 1, 2, 4 and at
    -- most 6 hours, because every try during an outage can cost a whole download.
    AND ($3 IS NOT NULL OR NOT EXISTS (SELECT FROM (
         SELECT max(coalesce(d.updated_at,d.created_at)) AS last, count(*) AS tries
         FROM downloads d WHERE d.status='failed' AND d.error_message ~* $5
         AND coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=c.item_id
         AND coalesce(d.updated_at,d.created_at)>now()-interval '24 hours') s
         WHERE s.last > now()-least(interval '6 hours',interval '30 minutes'*power(2,least(s.tries,5)-1))))
    AND (SELECT count(*) FROM downloads d WHERE d.status='failed'
         AND coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=c.item_id
         AND coalesce(d.error_message,'') !~* $5
         AND coalesce(d.updated_at,d.created_at)>now()-interval '24 hours') < 3
ORDER BY c.file_id IS NOT NULL, a.updated_at NULLS FIRST, c.created_at, c.item_id
LIMIT 1
