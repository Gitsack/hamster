-- $4: the show ended or a later season aired. NULL when that was not asked.
INSERT INTO seasons(tv_show_id,season_number,title,overview,poster_url,air_date,created_at,guide_checked_at,final_episode)
SELECT $1,$2,left(data->>'name',255),nullif(data->>'overview',''),
    CASE WHEN data->>'poster_path' LIKE '/%' THEN 'https://image.tmdb.org/t/p/w300'||(data->>'poster_path') END,
    nullif(data->>'air_date','')::date,now(),now(),
    -- A mid-season finale, or a finale followed by more episodes, ends nothing.
    CASE WHEN $4::boolean OR last.finale THEN last.n END
FROM (SELECT $3::jsonb AS data) guide
CROSS JOIN LATERAL (
    SELECT (e->>'episode_number')::integer AS n,coalesce(e->>'episode_type'='finale',false) AS finale
    FROM jsonb_array_elements(data->'episodes') e ORDER BY 1 DESC LIMIT 1
) last
ON CONFLICT(tv_show_id,season_number) DO UPDATE SET
    title=coalesce(excluded.title,seasons.title), overview=coalesce(excluded.overview,seasons.overview),
    poster_url=coalesce(excluded.poster_url,seasons.poster_url),
    air_date=coalesce(excluded.air_date,seasons.air_date),updated_at=now(),guide_checked_at=now(),
    final_episode=CASE WHEN excluded.final_episode IS NOT NULL OR $4 IS NOT NULL THEN excluded.final_episode
        WHEN seasons.final_episode=(SELECT max((e->>'episode_number')::integer) FROM jsonb_array_elements($3::jsonb->'episodes') e)
        THEN seasons.final_episode END
RETURNING id
