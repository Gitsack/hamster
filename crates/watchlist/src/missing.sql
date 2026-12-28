WITH missing(section,id,title,subtitle,art,"tmdbId") AS (
    SELECT 'movies',id,title,year::text,poster_url,tmdb_id FROM movies
    WHERE (requested OR monitored) AND NOT has_file
    UNION ALL
    SELECT 'tvshows',t.id,t.title,concat('S',e.season_number,' E',e.episode_number,' · ',e.title),t.poster_url,t.tmdb_id
    FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id
    WHERE e.requested AND NOT e.has_file AND (e.air_date IS NULL OR e.air_date<=current_date)
    UNION ALL
    SELECT 'albums',a.id,a.title,ar.name,a.image_url,NULL FROM albums a JOIN artists ar ON ar.id=a.artist_id
    WHERE a.requested AND NOT EXISTS(SELECT FROM track_files f WHERE f.album_id=a.id)
    UNION ALL
    SELECT 'books',b.id,b.title,a.name,b.cover_url,NULL FROM books b JOIN authors a ON a.id=b.author_id
    WHERE b.requested AND NOT b.has_file
), matches AS (
    -- Same sort key as web/src/sort.ts: skip leading punctuation and an English article.
    SELECT *,coalesce(nullif(regexp_replace(lower(title),'^[[:space:][:punct:]¡¿«»“”‘’„]*((the|an|a)[[:space:]]+(?=[^[:space:]]))?',''),''),lower(title)) AS sort_key FROM missing WHERE section=ANY($1::text[])
        AND strpos(lower(concat_ws(' ',title,subtitle)),lower($2))>0
)
SELECT json_build_object('total',(SELECT count(*) FROM matches),
    'items',coalesce(json_agg(page),'[]'::json))
FROM (
    SELECT section,id,title,subtitle,art,"tmdbId" FROM matches
    ORDER BY CASE WHEN $3='Media Type' THEN section END,
             CASE WHEN $3='Name (Z–A)' THEN sort_key END DESC,sort_key,id,subtitle
    LIMIT 50 OFFSET $4
) page
