, page AS (
    SELECT * FROM filtered ORDER BY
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
    'stallHint',CASE WHEN d.stalled THEN d.nzb_info->>'hint' END,'replacing',coalesce((d.nzb_info->>'replacing')::float8>extract(epoch FROM now())-600,false),'recovery',d.nzb_info->'recovery',
    -- Missing titles that Hamster retries by itself, or would if nobody had paused that. Scheduled
    -- searches wait while a download runs, so only automatic replacement acts on a stalled one.
    'retries',CASE WHEN (d.stalled OR d.status='failed' AND d.severity<>'info') AND num_nonnulls(d.movie_id,d.episode_id,d.album_id,d.book_id)=1
        AND NOT coalesce(m.has_file,e.has_file,b.has_file,EXISTS(SELECT 1 FROM track_files WHERE album_id=a.id)) THEN
      CASE WHEN p.key IS NOT NULL THEN json_build_object('paused',true,'at',p.created_at,'by',p.value->>'by',
          'running',(SELECT coalesce(rc.name,'the download client') FROM downloads r LEFT JOIN download_clients rc ON rc.id=r.download_client_id
            WHERE r.status IN ('queued','downloading','paused','importing')
            AND coalesce(r.episode_id,r.movie_id,r.album_id,r.book_id)=coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)
            ORDER BY r.created_at DESC LIMIT 1))
        WHEN EXISTS(SELECT 1 FROM app_settings WHERE key='downloadRecovery' AND value->>'autoRetry'='true')
          OR NOT d.stalled AND coalesce(m.requested,e.requested,a.requested,b.requested,false) AND EXISTS(
            SELECT 1 FROM app_settings WHERE key='searchAutomation' AND value->'rules'->
              CASE WHEN m.id IS NOT NULL THEN 'movies' WHEN e.id IS NOT NULL THEN 'tvshows' WHEN a.id IS NOT NULL THEN 'albums' ELSE 'books' END->>'mode'='automatic')
        THEN json_build_object('paused',false) END END,
    'errorMessage',d.error_message,'outputPath',d.output_path
) ORDER BY CASE WHEN $3 THEN d.created_at END ASC,
    CASE WHEN NOT $3 THEN coalesce(d.completed_at,d.updated_at,d.started_at,d.created_at) END DESC,d.id),'[]'::json)
FROM page d LEFT JOIN download_clients c ON c.id=d.download_client_id
LEFT JOIN albums a ON a.id=d.album_id LEFT JOIN books b ON b.id=d.book_id
LEFT JOIN movies m ON m.id=d.movie_id
LEFT JOIN episodes e ON e.id=d.episode_id
LEFT JOIN tv_shows s ON s.id=coalesce(d.tv_show_id,e.tv_show_id)
LEFT JOIN app_settings p ON p.key='retryPause:'||coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)
