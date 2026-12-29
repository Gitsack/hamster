WITH favorites AS (
 SELECT lower(g) genre,count(*) affinity
 FROM (SELECT genres FROM recommendation_feedback WHERE user_id=$1
       AND media_type='movie' AND action IN ('interested','requested')
       ORDER BY created_at DESC LIMIT 80) picks CROSS JOIN LATERAL unnest(genres) g
 GROUP BY 1
), candidates AS (
 SELECT m.*,coalesce((SELECT max(affinity) FROM favorites WHERE strpos(lower(m.genres::text),genre)>0),0) fit
 FROM movies m WHERE m.has_file AND m.kind='movie' AND ($2::int IS NULL OR m.runtime BETWEEN 1 AND $2)
 AND ($3='' OR strpos(lower(m.genres::text),lower($3))>0)
 AND NOT EXISTS (SELECT FROM recommendation_feedback f WHERE f.user_id=$1 AND f.media_type='movie'
  AND f.external_id=m.tmdb_id AND f.action='skipped')
 AND NOT EXISTS (SELECT FROM user_watched w WHERE w.user_id=$1 AND w.kind='movie' AND w.item_id=m.id)
)
SELECT json_build_object('id',id,'title',title,'art',poster_url,'tmdbId',tmdb_id,'section','movies',
 'year',year,'runtime',runtime,'rating',rating,'fit',fit>0)
FROM candidates
ORDER BY (least(fit,5)*0.4+coalesce(rating,5)+get_byte(decode(md5(id::text||current_date::text),'hex'),0)/170.0) DESC, id LIMIT 24
