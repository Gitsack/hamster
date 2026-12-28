WITH filtered AS (
    SELECT h.* FROM history h
    LEFT JOIN episodes he ON he.id=h.episode_id
    WHERE (cardinality($1::text[]) = 0 OR event_type = ANY($1))
    AND ($2::uuid IS NULL OR movie_id=$2)
    -- Older rows can carry only the episode, so scope by the episode's show too.
    -- Two branches, each with its own index, instead of one expression with none.
    AND ($3::uuid IS NULL OR h.tv_show_id=$3
        OR (h.tv_show_id IS NULL AND h.episode_id IN (SELECT id FROM episodes WHERE tv_show_id=$3)))
    AND ($12::int IS NULL OR he.season_number=$12)
    AND ($4::uuid IS NULL OR episode_id=$4)
    AND ($5::uuid IS NULL OR album_id=$5)
    AND ($6::uuid IS NULL OR book_id=$6)
    AND ($10::uuid IS NULL OR h.artist_id=$10
        OR EXISTS(SELECT 1 FROM albums a WHERE a.id=h.album_id AND a.artist_id=$10))
    AND ($11::uuid IS NULL OR EXISTS(SELECT 1 FROM books b WHERE b.id=h.book_id AND b.author_id=$11))
    AND ($9::text = '' OR strpos(lower(h.source_title),lower($9)) > 0
        OR EXISTS(SELECT 1 FROM movies m WHERE m.id=h.movie_id AND strpos(lower(m.title),lower($9))>0)
        OR strpos(lower(he.title),lower($9)) > 0
        OR EXISTS(SELECT 1 FROM tv_shows s WHERE s.id=coalesce(h.tv_show_id,he.tv_show_id) AND strpos(lower(s.title),lower($9))>0)
        OR EXISTS(SELECT 1 FROM albums a WHERE a.id=h.album_id AND strpos(lower(a.title),lower($9))>0)
        OR EXISTS(SELECT 1 FROM books b WHERE b.id=h.book_id AND strpos(lower(b.title),lower($9))>0))
), page AS (
    SELECT * FROM filtered ORDER BY created_at DESC, id LIMIT $7 OFFSET $8
)
SELECT (SELECT count(*) FROM filtered),coalesce(json_agg(json_build_object(
    'id',h.id,'eventType',h.event_type,'sourceTitle',h.source_title,'quality',h.quality,'createdAt',h.created_at,
    'coverUrl',coalesce(m.poster_url,s.poster_url,a.image_url,b.cover_url),
    'downloadId',h.download_id,'data',h.data - 'downloadUrl' - 'guid' - 'apiKey',
    -- The event's own reason wins. Otherwise use the one the Failed view shows for the same download.
    'errorMessage',CASE WHEN h.event_type IN ('download_failed','import_failed')
        THEN coalesce(nullif(h.data->>'error',''),d.error_message) END,
    'media',json_build_object('movieId',h.movie_id,'movieTitle',m.title,'tvShowId',coalesce(h.tv_show_id,e.tv_show_id),'tvShowTitle',s.title,
        'episodeId',h.episode_id,'episodeTitle',e.title,'seasonNumber',e.season_number,'episodeNumber',e.episode_number,
        'albumId',h.album_id,'albumTitle',a.title,'bookId',h.book_id,'bookTitle',b.title)
) ORDER BY h.created_at DESC,h.id),'[]'::json)
FROM page h
LEFT JOIN downloads d ON d.id=h.download_id
LEFT JOIN movies m ON m.id=h.movie_id
LEFT JOIN episodes e ON e.id=h.episode_id
LEFT JOIN tv_shows s ON s.id=coalesce(h.tv_show_id,e.tv_show_id)
LEFT JOIN albums a ON a.id=h.album_id
LEFT JOIN books b ON b.id=h.book_id
