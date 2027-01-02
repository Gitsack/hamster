, page AS (
    -- Imports that need someone come first, so a long backlog never pushes them off the page.
    SELECT * FROM filtered ORDER BY stuck DESC,
      CASE WHEN $3 THEN created_at END ASC,
      CASE WHEN NOT $3 THEN coalesce(completed_at,updated_at,started_at,created_at) END DESC, id
    LIMIT $4 OFFSET $5
)
SELECT (SELECT count(*) FROM filtered),coalesce(json_agg(json_build_object(
    'id',d.id,'externalId',d.external_id,'title',d.title,'status',d.status,'mediaType',d.media_type,
    'progress',coalesce(d.progress,0),'size',d.size_bytes::text,'remaining',d.remaining_bytes::text,'eta',d.eta_seconds,
    'albumId',d.album_id,'movieId',d.movie_id,'tvShowId',d.tv_show_id,'episodeId',d.episode_id,'bookId',d.book_id,
    'artistId',a.artist_id,'albumTitle',a.title,'coverUrl',coalesce(m.poster_url,s.poster_url,a.image_url,b.cover_url),'trackId',d.nzb_info->>'trackId',
    'media',json_build_object('movieId',m.id,'movieTitle',m.title,'tvShowId',s.id,'tvShowTitle',s.title,
        'episodeTitle',e.title,'seasonNumber',e.season_number,'episodeNumber',e.episode_number,
        'albumId',a.id,'albumTitle',a.title,'bookId',b.id,'bookTitle',b.title),
    'downloadClient',coalesce(c.name,'Unknown'),'clientType',CASE WHEN c.enabled AND d.external_id IS NOT NULL THEN c.type END,
    'startedAt',d.started_at,'createdAt',d.created_at,'completedAt',d.completed_at,'updatedAt',d.updated_at,
    'severity',d.severity,'stuck',d.stuck,'stalled',d.stalled,'idleSeconds',CASE WHEN d.stalled THEN d.nzb_info->'idle'->'seconds' END,
    'stallHint',CASE WHEN d.stalled THEN d.nzb_info->>'hint' END,'replacing',coalesce((d.nzb_info->>'replacing')::float8>extract(epoch FROM now())-600,false),'recovery',d.nzb_info->'recovery','import',CASE WHEN d.status='importing' THEN d.nzb_info->'import' END,
    'errorMessage',d.error_message,'outputPath',d.output_path
) ORDER BY d.stuck DESC,CASE WHEN $3 THEN d.created_at END ASC,
    CASE WHEN NOT $3 THEN coalesce(d.completed_at,d.updated_at,d.started_at,d.created_at) END DESC,d.id),'[]'::json)
FROM page d LEFT JOIN download_clients c ON c.id=d.download_client_id
LEFT JOIN albums a ON a.id=d.album_id LEFT JOIN books b ON b.id=d.book_id
LEFT JOIN movies m ON m.id=d.movie_id
LEFT JOIN episodes e ON e.id=d.episode_id
LEFT JOIN tv_shows s ON s.id=coalesce(d.tv_show_id,e.tv_show_id)
