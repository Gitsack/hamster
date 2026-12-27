WITH assets(section,id,item,folder,title,art,bytes,quality,codec,added,variant) AS (
 SELECT 'movies',m.id,m.id,m.root_folder_id,m.title,m.poster_url,f.size_bytes,f.quality,coalesce(f.media_info->>'videoCodec',f.media_info->>'codec'),coalesce(f.date_added,f.created_at),false FROM movie_files f JOIN movies m ON m.id=f.movie_id
 UNION ALL SELECT 'tvshows',s.id,e.id,s.root_folder_id,concat(s.title,' · S',e.season_number,' E',e.episode_number),s.poster_url,f.size_bytes,f.quality,coalesce(f.media_info->>'videoCodec',f.media_info->>'codec'),coalesce(f.date_added,f.created_at),false FROM episode_files f JOIN episodes e ON e.id=f.episode_id JOIN tv_shows s ON s.id=e.tv_show_id
 UNION ALL SELECT 'books',b.id,b.id,a.root_folder_id,b.title,b.cover_url,f.size_bytes,coalesce(f.quality,f.format),NULL,coalesce(f.date_added,f.created_at),false FROM book_files f JOIN books b ON b.id=f.book_id JOIN authors a ON a.id=b.author_id
 UNION ALL SELECT 'albums',a.id,t.id,r.root_folder_id,concat(r.name,' · ',t.title),a.image_url,f.size_bytes,f.quality,coalesce(f.media_info->>'videoCodec',f.media_info->>'codec'),coalesce(f.date_added,f.created_at),false FROM track_files f JOIN albums a ON a.id=f.album_id JOIN tracks t ON t.id=f.track_id JOIN artists r ON r.id=a.artist_id
 UNION ALL SELECT CASE WHEN v.movie_id IS NOT NULL THEN 'movies' ELSE 'tvshows' END,
 coalesce(m.id,s.id),coalesce(m.id,e.id),coalesce(m.root_folder_id,s.root_folder_id),
 concat(coalesce(m.title,s.title),CASE WHEN e.id IS NOT NULL THEN concat(' · S',e.season_number,' E',e.episode_number) END,' · ',v.label),
 coalesce(m.poster_url,s.poster_url),v.size_bytes,v.label,coalesce(v.media_info->>'videoCodec',v.encoder),coalesce(v.completed_at,v.created_at),true
 FROM media_versions v LEFT JOIN movies m ON m.id=v.movie_id LEFT JOIN episodes e ON e.id=v.episode_id LEFT JOIN tv_shows s ON s.id=e.tv_show_id
 WHERE v.status='ready' AND v.size_bytes IS NOT NULL AND coalesce(m.id,s.id) IS NOT NULL
), files AS (
 SELECT section,id,item,folder,title,art,bytes,coalesce(nullif(quality,''),'Unknown') quality,codec,added,variant
 FROM assets
), copies AS (
 SELECT section,id,item,min(title) title,min(art) art,count(*) copies,sum(bytes)-max(bytes) bytes
 FROM files GROUP BY section,id,item HAVING count(*)>1
), catalog(section,id,title,art) AS (
 SELECT 'movies',id,title,poster_url FROM movies
 UNION ALL SELECT 'tvshows',id,title,poster_url FROM tv_shows
 UNION ALL SELECT 'books',id,title,cover_url FROM books
 UNION ALL SELECT 'albums',id,title,image_url FROM albums
), videos AS (
 SELECT section,id,title,art,bytes,quality,codec,variant,
   CASE WHEN quality ~* '\m(480[pi]?|dvd|sd|sdtv)\M' THEN 'upgrade'
        WHEN bytes >= 10737418240 AND codec ~* '(h[. ]?264|x264|avc|mpeg.?2|vc.?1)' THEN 'transcode'
   END AS suggestion
 FROM files f
 WHERE section IN ('tvshows','movies') AND NOT variant
 AND NOT EXISTS (SELECT FROM files v WHERE v.variant AND v.section=f.section AND v.item=f.item)
), volumes AS (
 SELECT r.id,r.name,r.path,coalesce(sum(bytes),0) bytes,coalesce(sum(bytes) FILTER(WHERE added>=now()-interval '30 days'),0) growth
 FROM root_folders r LEFT JOIN files f ON f.folder=r.id GROUP BY r.id
)
SELECT json_build_object(
 'folders',coalesce((SELECT json_agg(v ORDER BY v.bytes DESC) FROM volumes v),'[]'),
 'sections',coalesce((SELECT json_agg(t ORDER BY t.bytes DESC) FROM (
 SELECT section,count(*) files,sum(bytes) bytes,count(DISTINCT id) FILTER(WHERE coalesce(art,'')='') missing
 FROM files GROUP BY section) t),'[]'),
 'qualities',coalesce((SELECT json_agg(t) FROM (SELECT quality,count(*) files,sum(bytes) bytes FROM files GROUP BY quality ORDER BY sum(bytes) DESC LIMIT 15) t),'[]'),
 'largest',coalesce((SELECT json_agg(t) FROM (SELECT section,id,title,art,bytes,quality,codec,variant FROM files ORDER BY bytes DESC LIMIT 40) t),'[]'),
 'copies',coalesce((SELECT json_agg(t) FROM (SELECT * FROM copies ORDER BY bytes DESC LIMIT 40) t),'[]'),
 'extra',coalesce((SELECT sum(bytes) FROM copies),0),
 'video',coalesce((SELECT json_agg(t) FROM (SELECT * FROM videos WHERE suggestion IS NOT NULL ORDER BY bytes DESC,id LIMIT 40) t),'[]'),
 'links',(SELECT count(*) FROM catalog WHERE coalesce(trim(art),'')<>''),
 'missing',(SELECT count(*) FROM catalog WHERE coalesce(trim(art),'')=''),
 'artwork',coalesce((SELECT json_agg(t) FROM (SELECT section,id,title FROM catalog WHERE coalesce(trim(art),'')='' ORDER BY id,section LIMIT 40) t),'[]')
)
