WITH settings AS (
    SELECT coalesce($2::text, s.for_you_mode, 'for-you') AS mode, s.for_you_types AS types,
           s.default_quality_profile_id AS profile_id
    FROM (SELECT $1::uuid AS user_id) u LEFT JOIN user_settings s USING (user_id)
), pools AS (
    SELECT p.media_type, p.cards, p.signals, p.built_at, p.stale
    FROM for_you_pools p JOIN settings s USING (mode)
    WHERE p.user_id = $1 AND p.media_type = ANY($3::text[])
), ranked AS (
    SELECT card, p.media_type,
        -- Keep the deal stable after feedback removes an earlier card.
        pos::numeric /
            CASE p.media_type WHEN 'movie' THEN 3 WHEN 'book' THEN 1 ELSE 2 END AS priority
    FROM pools p CROSS JOIN LATERAL jsonb_array_elements(p.cards) WITH ORDINALITY AS c(card,pos)
    WHERE card->>'mediaType' = p.media_type AND card->>'externalId' IS NOT NULL
      AND NOT EXISTS (
          SELECT FROM recommendation_feedback f
          WHERE f.user_id = $1 AND f.media_type = p.media_type AND f.external_id = card->>'externalId'
      )
), defaults AS (
    SELECT kind,
        (SELECT id FROM quality_profiles WHERE media_type = category OR media_type IS NULL
            ORDER BY (id = s.profile_id) DESC, media_type NULLS LAST, created_at, id LIMIT 1) AS profile,
        (SELECT id FROM root_folders WHERE media_type = category OR media_type IS NULL ORDER BY media_type NULLS LAST,created_at,id LIMIT 1) AS folder
    FROM settings s CROSS JOIN (VALUES ('movie','movies'), ('tv','tv'), ('album','music'), ('book','books')) AS kinds(kind,category)
)
SELECT jsonb_build_object(
    'mode', mode, 'enabledTypes', to_jsonb($3::text[]), 'preferences', jsonb_build_object('mode', mode, 'types', types),
    'counts', (SELECT jsonb_object_agg(kind,n) FROM (
        SELECT kind,count(r.media_type) AS n FROM unnest($3::text[]) kind
        LEFT JOIN ranked r ON r.media_type=kind GROUP BY kind
    ) counts),
    'cards', coalesce((SELECT jsonb_agg(card ORDER BY priority,media_type) FROM ranked
        WHERE types IS NULL OR cardinality(types)=0 OR media_type=ANY(types)),'[]'),
    'signals', coalesce((SELECT signals FROM pools WHERE signals IS NOT NULL ORDER BY built_at DESC LIMIT 1),
        '{"sources":[],"requests":0,"library":0}'),
    'requestDefaults', (SELECT jsonb_object_agg(kind, CASE WHEN profile IS NOT NULL AND folder IS NOT NULL
        THEN jsonb_build_object('qualityProfileId',profile,'rootFolderId',folder) END) FROM defaults),
    'refilling', '[]'::jsonb,
    'builtAt', (SELECT max(built_at) FROM pools),
    'stale', EXISTS(SELECT FROM pools WHERE stale)
) FROM settings
