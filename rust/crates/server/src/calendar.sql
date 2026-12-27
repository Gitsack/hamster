WITH releases(kind,section,id,target,title,description,day,owned,requested,art,tmdb_id) AS (
  SELECT 'episode','tvshows',e.id,e.tv_show_id,
    concat(t.title,' - S',lpad(e.season_number::text,greatest(2,length(e.season_number::text)),'0'), 'E', lpad(e.episode_number::text,greatest(2,length(e.episode_number::text)),'0'), ' - ',e.title),
    e.overview,e.air_date::date,e.has_file,e.requested,t.poster_url,t.tmdb_id
  FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id
  UNION ALL
  SELECT 'movie','movies',id,id,title||coalesce(' ('||year||')',''),overview,release_date::date,has_file,requested,poster_url,tmdb_id FROM movies
  UNION ALL
  SELECT 'album','albums',a.id,a.id,ar.name||' - '||a.title,NULL,a.release_date::date,
    EXISTS(SELECT FROM track_files f WHERE f.album_id=a.id),a.requested,a.image_url,NULL
  FROM albums a JOIN artists ar ON ar.id=a.artist_id
  UNION ALL
  SELECT 'book','books',b.id,b.id,CASE WHEN a.kind='author' THEN a.name||' - ' ELSE '' END||b.title,b.overview,b.release_date::date,b.has_file,b.requested,b.cover_url,NULL
  FROM books b JOIN authors a ON a.id=b.author_id
)
SELECT json_build_object('uid',kind||'-'||id||'@hamster','mediaType',kind,'section',section,'id',target,
  'title',title,'art',art,'tmdbId',tmdb_id,'description',description,'startDate',day,'hasFile',coalesce(owned,false))
FROM releases WHERE day BETWEEN $1 AND $2 AND ($3 OR requested) ORDER BY day,title,id
