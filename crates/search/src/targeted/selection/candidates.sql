-- Appended to requested.sql. Reuse the same eligibility rules for explicit
-- library requests. Private saves and per-person requests never enter this set.
, candidates AS (
  SELECT e.*, NULL::uuid AS file_id, NULL::text AS quality, NULL::integer AS cutoff
  FROM eligible e WHERE
    CASE e.section
      WHEN 'movies' THEN EXISTS (SELECT FROM movies m WHERE m.id=e.item_id AND NOT coalesce(m.needs_review,false)
        AND (m.kind='music_video' OR m.year IS NOT NULL) AND coalesce(m.year<=extract(year FROM current_date),true) AND (m.release_date IS NULL OR m.release_date<=current_date))
      WHEN 'tvshows' THEN EXISTS (SELECT FROM episodes x JOIN tv_shows s ON s.id=x.tv_show_id
        WHERE x.id=e.item_id AND x.air_date<=current_date AND NOT coalesce(s.needs_review,false))
      WHEN 'books' THEN EXISTS (SELECT FROM books b WHERE b.id=e.item_id AND (b.release_date IS NULL OR b.release_date<=current_date))
      WHEN 'albums' THEN EXISTS (SELECT FROM albums a WHERE a.id=e.item_id AND (a.release_date IS NULL OR a.release_date<=current_date))
    END
  UNION ALL
  SELECT 'movies', m.id, m.id, concat_ws(' ',m.title,m.year), p.id, m.created_at,
         f.id, coalesce(nullif(f.quality,''),regexp_replace(f.relative_path,'^.*/','')),p.cutoff
  FROM movies m JOIN movie_files f ON f.movie_id=m.id
    JOIN quality_profiles p ON p.id=m.quality_profile_id
  WHERE 'movies'=ANY($2) AND m.monitored AND m.has_file AND p.upgrade_allowed
    AND NOT coalesce(m.needs_review,false) AND (m.kind='music_video' OR m.year IS NOT NULL)
    AND NOT EXISTS (SELECT FROM movie_files x WHERE x.movie_id=m.id AND x.id<>f.id)
    AND NOT EXISTS (SELECT FROM active d WHERE d.movie_id=m.id)
    AND NOT EXISTS (SELECT FROM downloads d WHERE d.movie_id=m.id AND d.status='completed' AND d.created_at>f.created_at)
  UNION ALL
  SELECT 'tvshows', s.id, e.id, concat(s.title,' · S',e.season_number,' E',e.episode_number), p.id,e.created_at,
         f.id, coalesce(nullif(f.quality,''),regexp_replace(f.relative_path,'^.*/','')),p.cutoff
  FROM tv_shows s JOIN episodes e ON e.tv_show_id=s.id JOIN episode_files f ON f.episode_id=e.id
    JOIN quality_profiles p ON p.id=s.quality_profile_id
  WHERE 'tvshows'=ANY($2) AND s.monitored AND e.has_file AND p.upgrade_allowed
    AND NOT coalesce(s.needs_review,false)
    AND NOT EXISTS (SELECT FROM episode_files x WHERE x.episode_id=e.id AND x.id<>f.id)
    AND NOT EXISTS (SELECT FROM active d WHERE d.episode_id=e.id)
    AND NOT EXISTS (SELECT FROM downloads d WHERE d.episode_id=e.id AND d.status='completed' AND d.created_at>f.created_at)
)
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
    AND (SELECT count(*) FROM downloads d WHERE d.status='failed'
         AND coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=c.item_id
         AND coalesce(d.updated_at,d.created_at)>now()-interval '24 hours') < 3
ORDER BY c.file_id IS NOT NULL, a.updated_at NULLS FIRST, c.created_at, c.item_id
LIMIT 1
