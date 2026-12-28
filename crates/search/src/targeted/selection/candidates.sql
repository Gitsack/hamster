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
