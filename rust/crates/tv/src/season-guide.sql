INSERT INTO seasons(tv_show_id,season_number,title,overview,poster_url,air_date,created_at)
SELECT $1,$2,left(data->>'name',255),nullif(data->>'overview',''),
    CASE WHEN data->>'poster_path' LIKE '/%' THEN 'https://image.tmdb.org/t/p/w300'||(data->>'poster_path') END,
    nullif(data->>'air_date','')::date,now()
FROM (SELECT $3::jsonb AS data) guide
ON CONFLICT(tv_show_id,season_number) DO UPDATE SET
    title=coalesce(excluded.title,seasons.title), overview=coalesce(excluded.overview,seasons.overview),
    poster_url=coalesce(excluded.poster_url,seasons.poster_url),
    air_date=coalesce(excluded.air_date,seasons.air_date),updated_at=now()
RETURNING id
