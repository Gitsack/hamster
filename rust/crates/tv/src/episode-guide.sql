INSERT INTO episodes(tv_show_id,season_id,season_number,episode_number,tmdb_id,title,overview,air_date,runtime,still_url,created_at)
SELECT $1,$2,$3,episode_number,id,left(name,255),nullif(overview,''),nullif(air_date,'')::date,runtime,
    CASE WHEN still_path LIKE '/%' THEN 'https://image.tmdb.org/t/p/w300'||still_path END,now()
FROM jsonb_to_recordset($4::jsonb) AS ep(id text,episode_number int,name text,overview text,air_date text,runtime int,still_path text)
ON CONFLICT(tv_show_id,season_number,episode_number) DO UPDATE SET
    title=coalesce(excluded.title,episodes.title),overview=coalesce(excluded.overview,episodes.overview),
    air_date=coalesce(excluded.air_date,episodes.air_date),runtime=coalesce(excluded.runtime,episodes.runtime),
    still_url=coalesce(excluded.still_url,episodes.still_url),tmdb_id=coalesce(episodes.tmdb_id,excluded.tmdb_id),updated_at=now()
