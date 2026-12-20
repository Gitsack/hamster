SELECT json_build_object('mediaType', c.kind,'externalId',coalesce(f.external_id,c.external_id),
    'saved',coalesce(f.action='interested',false),'requested',coalesce(f.action='requested',false))
FROM catalog c
LEFT JOIN recommendation_feedback f ON f.user_id=$1 AND f.media_type=c.kind
    AND f.external_id IN (c.external_id,c.provider_id,c.id::text)
WHERE c.section=$2 AND c.id=$3
ORDER BY f.created_at DESC NULLS LAST LIMIT 1
