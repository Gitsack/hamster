WITH saved AS (
 SELECT (m->>'id')::uuid id, m->>'kind' kind, (m->>'at')::timestamptz stamp, m, u.preferences->'hiddenShows' hidden,
  row_number() OVER (ORDER BY (m->>'at')::timestamptz DESC) n
 FROM users u CROSS JOIN LATERAL jsonb_array_elements(u.preferences->'resume') m
 WHERE u.id=$1
), marks AS (
 SELECT *, n<=50 AND stamp>now()-interval '30 days' recent FROM saved
)
SELECT b.m || jsonb_build_object(
 'itemId',coalesce(v.id,s.id),
 'title',coalesce(v.title,t.title,e.title,k.title||coalesce(' · Part '||kf.part_number,'')),
 'subtitle',CASE WHEN e.id IS NOT NULL THEN concat(s.title,' · S',e.season_number,' E',e.episode_number)
                 ELSE coalesce(a.title,v.year::text,w.name) END,
 'art',coalesce(v.poster_url,s.poster_url,a.image_url,k.cover_url,'/api/v1/playback/artwork/books/'||k.id),
 'item',k.id,
 'show',s.title,'seasonNumber',e.season_number,'episodeNumber',e.episode_number,
 -- Too old for the dashboard, or removed from it along with its show. Details still resume it.
 'hidden',NOT b.recent OR coalesce(b.stamp<=(b.hidden->>s.id::text)::timestamptz,false),
 'section',CASE b.kind WHEN 'movie' THEN 'movies' WHEN 'episode' THEN 'tvshows' WHEN 'audiobook' THEN 'books' WHEN 'book' THEN 'books' ELSE 'albums' END,
 'duration',coalesce((b.m->>'duration')::float8,v.runtime*60,e.runtime*60,t.duration_ms/1000,CASE WHEN b.kind='audiobook' AND kf.part_number IS NULL THEN k.duration_minutes*60 END))
FROM marks b
LEFT JOIN movie_files mf ON b.kind='movie' AND mf.id=b.id
LEFT JOIN movies v ON v.id=mf.movie_id
LEFT JOIN episode_files ef ON b.kind='episode' AND ef.id=b.id
LEFT JOIN episodes e ON e.id=ef.episode_id
LEFT JOIN tv_shows s ON s.id=ef.tv_show_id
LEFT JOIN track_files tf ON b.kind='stream' AND tf.id=b.id
LEFT JOIN tracks t ON t.id=tf.track_id
LEFT JOIN albums a ON a.id=tf.album_id
LEFT JOIN book_files kf ON b.kind IN ('audiobook','book') AND kf.id=b.id
LEFT JOIN books k ON k.id=kf.book_id
LEFT JOIN authors w ON w.id=k.author_id
WHERE (b.recent OR b.m ? 'place') AND coalesce(v.title,t.title,e.title,k.title) IS NOT NULL
ORDER BY b.stamp DESC
