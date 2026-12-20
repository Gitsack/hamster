, personal AS (
    SELECT media_type,external_id,title,poster_url,year,genres,created_at,NULL::bigint AS votes
    FROM recommendation_feedback WHERE user_id=$1 AND action=$2 AND NOT $3
    UNION ALL
    -- Admin review exposes only requested titles and counts. No identities,
    -- private watchlist entries, or user-supplied poster URLs.
    SELECT media_type,external_id,max(title),NULL,max(year),'{}'::text[],max(created_at),count(*)
    FROM recommendation_feedback WHERE $3 AND action='requested'
    GROUP BY media_type,external_id
)
SELECT json_build_object(
    'mediaType',p.media_type,'externalId',p.external_id,'title',p.title,
    'posterUrl',p.poster_url,'year',p.year,'genres',p.genres,'votes',p.votes,
    'createdAt',p.created_at,'section',c.section,'id',c.id,
    'available',coalesce(c.available,false),'inQueue',coalesce(c.requested,false)
)
FROM personal p
LEFT JOIN LATERAL (
    SELECT * FROM catalog WHERE kind=p.media_type
    AND p.external_id IN (external_id,provider_id,id::text)
    ORDER BY id LIMIT 1
) c ON true
WHERE NOT $3 OR (NOT coalesce(c.available,false) AND NOT coalesce(c.requested,false))
ORDER BY p.created_at DESC, p.external_id LIMIT 1000
