-- The next episode of the season, then of the seasons after it, that has a file.
-- Specials never lead into season 1. Picks the same file as the library (seasons.sql).
SELECT jsonb_build_object(
  'id', n.id,
  'title', coalesce(n.title, 'Episode ' || n.episode_number),
  'show', t.title,
  'season', CASE n.season_number WHEN 0 THEN 'Specials' ELSE 'Season ' || n.season_number END,
  'art', t.poster_url,
  'duration', n.runtime * 60)
FROM episode_files f
JOIN episodes e ON e.id = f.episode_id
JOIN tv_shows t ON t.id = f.tv_show_id
JOIN LATERAL (
  SELECT x.id, c.title, c.season_number, c.episode_number, c.runtime
  FROM episodes c JOIN episode_files x ON x.episode_id = c.id AND x.tv_show_id = c.tv_show_id
  WHERE c.tv_show_id = e.tv_show_id
    AND (c.season_number, c.episode_number) > (e.season_number, e.episode_number)
    AND (e.season_number > 0 OR c.season_number = 0)
  ORDER BY c.season_number, c.episode_number, coalesce(x.date_added, x.created_at) DESC, x.id
  LIMIT 1
) n ON true
WHERE f.id = $1
