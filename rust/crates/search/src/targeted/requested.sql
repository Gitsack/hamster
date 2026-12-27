WITH active AS (
  SELECT movie_id,episode_id,book_id,album_id FROM downloads
  WHERE status IN ('queued','downloading','paused','importing')
), eligible(section,parent_id,item_id,title,profile_id,created_at) AS (
  SELECT 'movies',m.id,m.id,concat_ws(' ',m.title,CASE WHEN m.kind='movie' THEN m.year END),m.quality_profile_id,m.created_at FROM movies m
  WHERE m.requested AND NOT m.has_file
    AND NOT EXISTS(SELECT FROM movie_files f WHERE f.movie_id=m.id)
    AND NOT EXISTS(SELECT FROM active d WHERE d.movie_id=m.id)
  UNION ALL
  SELECT 'tvshows',s.id,e.id,concat(s.title,' · S',e.season_number,' E',e.episode_number),s.quality_profile_id,e.created_at
  FROM episodes e JOIN tv_shows s ON s.id=e.tv_show_id
  WHERE e.requested AND NOT e.has_file
    AND NOT EXISTS(SELECT FROM episode_files f WHERE f.episode_id=e.id)
    AND NOT EXISTS(SELECT FROM active d WHERE d.episode_id=e.id)
  UNION ALL
  SELECT 'books',b.id,b.id,CASE WHEN b.kind IN ('comic','manga','magazine') THEN b.title ELSE concat(a.name,' · ',b.title,CASE WHEN b.kind='audiobook' THEN ' (Audiobook)' END) END,a.quality_profile_id,b.created_at
  FROM books b JOIN authors a ON a.id=b.author_id
  WHERE b.requested AND NOT b.has_file
    AND NOT EXISTS(SELECT FROM book_files f WHERE f.book_id=b.id)
    AND NOT EXISTS(SELECT FROM active d WHERE d.book_id=b.id)
  UNION ALL
  SELECT 'albums',b.id,b.id,concat(a.name,' · ',b.title),a.quality_profile_id,b.created_at
  FROM albums b JOIN artists a ON a.id=b.artist_id
  WHERE b.requested
    AND NOT EXISTS(SELECT FROM track_files f WHERE f.album_id=b.id)
    AND NOT EXISTS(SELECT FROM active d WHERE d.album_id=b.id)
)
