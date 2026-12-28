-- Appended to candidates.sql. Titles for one "Search all visible" run.
SELECT c.item_id FROM candidates c
LEFT JOIN app_settings a ON a.key='searchAttempt:'||c.item_id
WHERE c.item_id=ANY($1::uuid[]) AND c.profile_id IS NOT NULL
    AND coalesce(a.value->>'phase','') NOT IN ('sending','hold')
ORDER BY a.updated_at NULLS FIRST, array_position($1::uuid[],c.item_id)
LIMIT $3
