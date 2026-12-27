WITH catalog(section,id,title,note,art,extra,tmdb) AS (
 SELECT 'movies',id,title,year::text,poster_url,original_title,tmdb_id FROM movies
 UNION ALL SELECT 'tvshows',id,title,year::text,poster_url,original_title,tmdb_id FROM tv_shows
 UNION ALL SELECT 'books',b.id,b.title,a.name,b.cover_url,b.series_name,NULL FROM books b LEFT JOIN authors a ON a.id=b.author_id
 UNION ALL SELECT 'albums',b.id,b.title,a.name,b.image_url,NULL,NULL FROM albums b LEFT JOIN artists a ON a.id=b.artist_id
 UNION ALL SELECT 'artists',id,name,NULL,image_url,NULL,NULL FROM artists
 UNION ALL SELECT 'authors',id,name,CASE WHEN kind<>'author' THEN initcap(kind) END,image_url,NULL,NULL FROM authors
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
SELECT json_build_object('section',section,'id',id,'title',title,'note',note,'art',art,'tmdbId',tmdb)
FROM (SELECT * FROM hits WHERE pos<=4 ORDER BY pos,lower(title)=lower($1) DESC,section) h
UNION ALL SELECT json_build_object('section','transfer','id',id,'title',title,'note',status,'art',art) FROM transfers
