-- One row per wanted title. Rows of a show, artist or author stay together, so
-- the client folds neighbours into groups without splitting them by sort order.
WITH missing(section,id,item_id,title,subtitle,art,"tmdbId",group_id,group_title,season,number,last_search_at) AS (
    SELECT 'movies',id,id,title,year::text,poster_url,tmdb_id,id,title,NULL::integer,NULL::integer,NULL::timestamptz FROM movies
    -- Films known to be unreleased are upcoming, as in crates/movies/src/index.sql.
    WHERE (requested OR monitored) AND NOT has_file
        AND NOT coalesce(release_date>current_date,year>extract(year FROM current_date),false)
    UNION ALL
    SELECT 'tvshows',t.id,e.id,t.title,concat('S',e.season_number,' E',e.episode_number,' · ',e.title),t.poster_url,t.tmdb_id,
        t.id,t.title,e.season_number,e.episode_number,e.last_search_at
    FROM episodes e JOIN tv_shows t ON t.id=e.tv_show_id
    WHERE e.requested AND NOT e.has_file AND (e.air_date IS NULL OR e.air_date<=current_date)
    UNION ALL
    SELECT 'albums',a.id,a.id,a.title,ar.name,a.image_url,NULL,ar.id,ar.name,NULL,NULL,NULL FROM albums a JOIN artists ar ON ar.id=a.artist_id
    WHERE a.requested AND NOT EXISTS(SELECT FROM track_files f WHERE f.album_id=a.id)
    UNION ALL
    SELECT 'books',b.id,b.id,b.title,a.name,b.cover_url,NULL,a.id,a.name,NULL,NULL,NULL FROM books b JOIN authors a ON a.id=b.author_id
    WHERE b.requested AND NOT b.has_file
), matches AS (
    -- Same sort key as web/src/sort.ts: skip leading punctuation and an English article.
    SELECT *,coalesce(nullif(regexp_replace(lower(title),'^[[:space:][:punct:]¡¿«»“”‘’„]*((the|an|a)[[:space:]]+(?=[^[:space:]]))?',''),''),lower(title)) AS sort_key,
        coalesce(nullif(regexp_replace(lower(group_title),'^[[:space:][:punct:]¡¿«»“”‘’„]*((the|an|a)[[:space:]]+(?=[^[:space:]]))?',''),''),lower(group_title)) AS group_key,
        count(*) OVER (PARTITION BY section,group_id) AS group_total,
        count(*) OVER (PARTITION BY section,group_id,season) AS season_total
    FROM missing WHERE section=ANY($1::text[])
        AND strpos(lower(concat_ws(' ',title,subtitle)),lower($2))>0
), named AS (
    -- A single album or book shows its own title instead of a group heading.
    SELECT *,CASE WHEN group_total=1 THEN sort_key ELSE group_key END AS heading FROM matches
), page AS (
    SELECT *,row_number() OVER (
        ORDER BY CASE WHEN $3='Media Type' THEN section END,
             CASE WHEN $3='Name (Z–A)' THEN heading END DESC,heading,group_id,
             season,number,CASE WHEN $3='Name (Z–A)' THEN sort_key END DESC,sort_key,item_id
    ) AS position
    FROM named ORDER BY position LIMIT 50 OFFSET $4
)
SELECT json_build_object('total',(SELECT count(*) FROM matches),
    'items',coalesce(json_agg(json_build_object(
        'section',p.section,'id',p.id,'itemId',p.item_id,'title',p.title,'subtitle',p.subtitle,'art',p.art,'tmdbId',p."tmdbId",
        'groupId',p.group_id,'groupTitle',p.group_title,'groupTotal',p.group_total,'season',p.season,'seasonTotal',p.season_total,
        'downloading',EXISTS(SELECT FROM downloads d
            WHERE coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=p.item_id
            AND d.status IN ('queued','downloading','paused','importing')),
        -- Written by the search crate for scheduled and manual checks alike.
        'search',CASE WHEN a.key IS NOT NULL THEN (a.value-'attempt')||jsonb_build_object('checkedAt',a.updated_at)
            WHEN p.last_search_at IS NOT NULL THEN jsonb_build_object('checkedAt',p.last_search_at) END
    ) ORDER BY p.position),'[]'::json))
FROM page p
LEFT JOIN app_settings a ON a.key='searchAttempt:'||p.item_id
    AND NOT (a.value->>'phase'='checking' AND a.updated_at<now()-interval '5 minutes')
