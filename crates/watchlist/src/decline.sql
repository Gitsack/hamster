-- One user has at most one request per title, so each account is updated once.
WITH declined AS (
UPDATE users u SET preferences=jsonb_set(coalesce(u.preferences,'{}'),'{requestNotes}',
    coalesce(u.preferences->'requestNotes','{}') || jsonb_build_object(r.id::text,
        coalesce(r.note,'{}') || jsonb_build_object('stamp',r.stamp,'declined',true)))
FROM (
    SELECT f.id,f.user_id,s.stamp,
        CASE WHEN a.preferences->'requestNotes'->(f.id::text)->>'stamp'=s.stamp
            THEN a.preferences->'requestNotes'->(f.id::text) END AS note
    FROM recommendation_feedback f JOIN users a ON a.id=f.user_id
    CROSS JOIN LATERAL (SELECT extract(epoch from f.created_at)::text AS stamp) s
    WHERE f.media_type=$1 AND f.external_id=$2 AND f.action='requested'
) r
WHERE u.id=r.user_id AND ($3::integer IS NULL OR $3=coalesce((r.note->>'season')::integer,1))
    AND coalesce(r.note->>'declined','')<>'true'
RETURNING r.id
), explained AS (
    INSERT INTO request_answers(request_id,asked_at,reason)
    SELECT f.id,f.created_at,nullif($4,'') FROM declined d JOIN recommendation_feedback f ON f.id=d.id
    ON CONFLICT(request_id) DO UPDATE SET asked_at=excluded.asked_at,reason=excluded.reason
)
SELECT count(*) FROM declined
