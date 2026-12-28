-- Appended to candidates.sql, so every file listed here can also be searched.
-- Rust compares each quality with its profile, then slices the page.
SELECT c.profile_id, p.items, c.cutoff, c.quality, jsonb_build_object(
    'section',c.section,'id',c.parent_id,'itemId',c.item_id,'title',coalesce(m.title,s.title),
    'subtitle',CASE WHEN m.id IS NULL THEN concat('S',e.season_number,' E',e.episode_number,' · ',e.title) ELSE m.year::text END,
    'art',coalesce(m.poster_url,s.poster_url),'tmdbId',coalesce(m.tmdb_id,s.tmdb_id),
    'groupId',c.parent_id,'groupTitle',coalesce(m.title,s.title),'season',e.season_number,'downloading',false,
    'profile',p.name,
    'search',CASE WHEN a.key IS NOT NULL THEN (a.value-'attempt')||jsonb_build_object('checkedAt',a.updated_at)
        WHEN e.last_search_at IS NOT NULL THEN jsonb_build_object('checkedAt',e.last_search_at) END)
FROM candidates c
JOIN quality_profiles p ON p.id=c.profile_id
LEFT JOIN movies m ON c.section='movies' AND m.id=c.item_id
LEFT JOIN episodes e ON c.section='tvshows' AND e.id=c.item_id
LEFT JOIN tv_shows s ON s.id=e.tv_show_id
LEFT JOIN app_settings a ON a.key='searchAttempt:'||c.item_id
    AND NOT (a.value->>'phase'='checking' AND a.updated_at<now()-interval '5 minutes')
-- Same sort key as web/src/sort.ts and the Missing list.
CROSS JOIN LATERAL (SELECT coalesce(m.title,s.title) AS title) t
CROSS JOIN LATERAL (
    SELECT coalesce(nullif(regexp_replace(lower(t.title),'^[[:space:][:punct:]¡¿«»“”‘’„]*((the|an|a)[[:space:]]+(?=[^[:space:]]))?',''),''),lower(t.title)) AS title
) k
WHERE c.file_id IS NOT NULL AND c.section=ANY($1::text[])
    AND strpos(lower(concat_ws(' ',coalesce(m.title,s.title),'S'||e.season_number||' E'||e.episode_number,e.title,m.year)),lower($3))>0
ORDER BY CASE WHEN $4='Media Type' THEN c.section END,
    CASE WHEN $4='Name (Z–A)' THEN k.title END DESC,
    k.title,c.parent_id,e.season_number,e.episode_number,c.item_id
