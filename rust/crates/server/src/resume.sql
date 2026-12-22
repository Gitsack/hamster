WITH marks AS (
 SELECT (m->>'id')::uuid id, m->>'kind' kind, (m->>'at')::timestamptz stamp, m
 FROM users u CROSS JOIN LATERAL jsonb_array_elements(u.preferences->'resume') m
 WHERE u.id=$1 AND (m->>'at')::timestamptz>now()-interval '30 days'
)
SELECT b.m || jsonb_build_object(
 'title',coalesce(v.title, t.title,e.title),
 'subtitle',CASE WHEN e.id IS NOT NULL THEN concat(s.title,' · S',e.season_number,' E',e.episode_number)
                 ELSE coalesce(a.title,v.year::text) END,
 'art',coalesce(v.poster_url,s.poster_url,a.image_url),
 'section',CASE b.kind WHEN 'movie' THEN 'movies' WHEN 'episode' THEN 'tvshows' ELSE 'albums' END,
 'duration',coalesce(v.runtime*60,e.runtime*60,t.duration_ms/1000))
FROM marks b
LEFT JOIN movie_files mf ON b.kind='movie' AND mf.id=b.id
LEFT JOIN movies v ON v.id=mf.movie_id
LEFT JOIN episode_files ef ON b.kind='episode' AND ef.id=b.id
LEFT JOIN episodes e ON e.id=ef.episode_id
LEFT JOIN tv_shows s ON s.id=ef.tv_show_id
LEFT JOIN track_files tf ON b.kind='stream' AND tf.id=b.id
LEFT JOIN tracks t ON t.id=tf.track_id
LEFT JOIN albums a ON a.id=tf.album_id
WHERE coalesce(v.title,t.title,e.title) IS NOT NULL
ORDER BY b.stamp DESC
