-- An active transfer counts for the release it is linked to, as on the season page.
WITH active AS (
  SELECT movie_id,episode_id,album_id,book_id FROM downloads
  WHERE status IN ('queued','downloading','paused','importing')
), releases(kind,section,id,target,title,description,day,owned,requested,art,tmdb_id,upcoming,days) AS (
  SELECT 'episode','tvshows',e.id,e.tv_show_id,
    concat(t.title,' - S',lpad(e.season_number::text,greatest(2,length(e.season_number::text)),'0'), 'E', lpad(e.episode_number::text,greatest(2,length(e.episode_number::text)),'0'), ' - ',e.title),
    e.overview,e.air_date::date,e.has_file,e.requested,t.poster_url,t.tmdb_id,
    -- Only the date an episode airs is known, so it stays upcoming all that day and the client
    -- says Airs today. Its day is the server's, as for films.
    NOT coalesce(e.has_file,false) AND e.air_date>=current_date,e.air_date-current_date
  FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id
  UNION ALL
  SELECT 'movie','movies',id,id,title||coalesce(' ('||year||')',''),overview,release_date::date,has_file,requested OR monitored,poster_url,tmdb_id,
    -- As in crates/movies/src/index.sql. Everything listed here has a date, so no year is needed.
    -- The day count uses the same clock, so "Out today" never contradicts it in another time zone.
    NOT coalesce(has_file,false) AND release_date>current_date,release_date-current_date FROM movies
  UNION ALL
  SELECT 'album','albums',a.id,a.id,ar.name||' - '||a.title,NULL,a.release_date::date,
    EXISTS(SELECT FROM track_files f WHERE f.album_id=a.id),a.requested,a.image_url,NULL,NULL,NULL
  FROM albums a JOIN artists ar ON ar.id=a.artist_id
  UNION ALL
  SELECT 'book','books',b.id,b.id,CASE WHEN a.kind='author' THEN a.name||' - ' ELSE '' END||b.title,b.overview,b.release_date::date,b.has_file,b.requested,b.cover_url,NULL,NULL,NULL
  FROM books b JOIN authors a ON a.id=b.author_id
)
SELECT json_build_object('uid',kind||'-'||id||'@hamster','mediaType',kind,'section',section,'id',target,
  'title',title,'art',art,'tmdbId',tmdb_id,'description',description,'startDate',day,'hasFile',coalesce(owned,false),
  'requested',coalesce(requested,false),'upcoming',upcoming,'daysUntil',days,
  'downloading',EXISTS(SELECT FROM active a WHERE CASE kind WHEN 'movie' THEN a.movie_id
    WHEN 'episode' THEN a.episode_id WHEN 'album' THEN a.album_id ELSE a.book_id END=releases.id))
FROM releases WHERE day BETWEEN $1 AND $2 AND ($3 OR requested) ORDER BY day,title,id
