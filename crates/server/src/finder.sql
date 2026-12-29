WITH catalog(section,id,title,note,art,extra,tmdb,kind) AS (
 SELECT 'movies',id,title,year::text,poster_url,concat_ws(' ',original_title,artist_name),tmdb_id,kind FROM movies
 UNION ALL SELECT 'tvshows',id,title,year::text,poster_url,original_title,tmdb_id,NULL FROM tv_shows
 UNION ALL SELECT 'books',b.id,b.title,a.name,b.cover_url,b.series_name,NULL,b.kind FROM books b LEFT JOIN authors a ON a.id=b.author_id
 UNION ALL SELECT 'albums',b.id,b.title,a.name,b.image_url,NULL,NULL,NULL FROM albums b LEFT JOIN artists a ON a.id=b.artist_id
 UNION ALL SELECT 'artists',id,name,NULL,image_url,NULL,NULL,NULL FROM artists
 UNION ALL SELECT 'authors',id,name,NULL,image_url,CASE WHEN kind<>'author' THEN kind END,NULL,kind FROM authors
), hits AS (
 SELECT *,row_number() OVER(PARTITION BY section ORDER BY lower(title)=lower($1) DESC,
    strpos(lower(title),lower($1))=1 DESC,title,id) AS pos FROM catalog
 WHERE strpos(lower(title),lower($1))>0 OR strpos(lower(note),lower($1))>0 OR strpos(lower(extra),lower($1))>0
), transfers AS (
 SELECT d.id,d.title,d.status,coalesce(m.poster_url,s.poster_url,a.image_url,b.cover_url) art
 FROM downloads d LEFT JOIN movies m ON m.id=d.movie_id LEFT JOIN episodes e ON e.id=d.episode_id
 LEFT JOIN tv_shows s ON s.id=coalesce(d.tv_show_id,e.tv_show_id)
 LEFT JOIN albums a ON a.id=d.album_id LEFT JOIN books b ON b.id=d.book_id
 WHERE d.status IN ('queued','downloading','paused','failed','importing')
 AND NOT coalesce(d.nzb_info @> '{"archivedFailure":true}'::jsonb,false)
 AND (strpos(lower(d.title),lower($1))>0 OR strpos(lower(coalesce(m.title,s.title,a.title,b.title)),lower($1))>0)
 ORDER BY d.status='failed',d.created_at DESC LIMIT 6
)
(SELECT json_build_object('section',section,'id',h.id,'title',title,'note',note,'art',art,'tmdbId',tmdb,'kind',kind,
 'hasFile',coalesce(o.owned>0,false),'partial',coalesce(o.owned>0 AND o.owned<o.total,false),'requested',coalesce(o.requested,false),
 'upcoming',coalesce(o.upcoming,false))
FROM (SELECT * FROM hits WHERE pos<=4) h
-- Same rules as the library lists, counted only for the few titles shown.
LEFT JOIN LATERAL (
 SELECT has_file::int AS owned,1 AS total,requested,
  NOT coalesce(has_file,false) AND coalesce(release_date>current_date,year>extract(year FROM current_date),false) AS upcoming FROM movies WHERE section='movies' AND id=h.id
 UNION ALL SELECT (SELECT count(*) FROM episodes WHERE tv_show_id=t.id AND has_file),t.episode_count,t.requested,false
  FROM tv_shows t WHERE section='tvshows' AND t.id=h.id
 UNION ALL SELECT has_file::int,1,requested,false FROM books WHERE section='books' AND id=h.id
 UNION ALL SELECT (SELECT count(*) FROM tracks WHERE album_id=a.id AND has_file),
  (SELECT count(*) FROM tracks WHERE album_id=a.id),a.requested,false FROM albums a WHERE section='albums' AND a.id=h.id
 UNION ALL SELECT count(*) FILTER (WHERE EXISTS(SELECT FROM track_files f WHERE f.album_id=a.id)),NULL,bool_or(a.requested),false
  FROM albums a WHERE a.artist_id=h.id HAVING section='artists'
 UNION ALL SELECT count(*) FILTER (WHERE has_file),NULL,bool_or(requested),false FROM books WHERE author_id=h.id HAVING section='authors'
) o ON true
ORDER BY pos,lower(title)=lower($1) DESC,section)
UNION ALL SELECT json_build_object('section','transfer','id',id,'title',title,'note',status,'art',art) FROM transfers
