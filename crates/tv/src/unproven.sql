SELECT t.id,t.tmdb_id::text,s.season_number
FROM seasons s JOIN tv_shows t ON t.id=s.tv_show_id
CROSS JOIN LATERAL (
    SELECT max(e.episode_number) AS last,bool_and(e.has_file) AS here FROM episodes e WHERE e.season_id=s.id
) list
CROSS JOIN LATERAL (
    SELECT max(coalesce(f.date_added,f.created_at)) AS at FROM episode_files f JOIN episodes e
      ON e.tv_show_id=f.tv_show_id AND (e.id=f.episode_id OR e.episode_file_id=f.id)
    WHERE e.season_id=s.id AND f.version_label IS NULL
) newest
WHERE s.season_number>0 AND t.tmdb_id ~ '^[1-9][0-9]{0,8}$'
    AND list.here AND s.final_episode IS DISTINCT FROM list.last
    AND (s.guide_checked_at IS NULL OR s.guide_checked_at<now()-interval '12 hours'
        OR (s.guide_checked_at<newest.at AND s.guide_checked_at>now()-interval '11 hours 30 minutes'))
    AND EXISTS(SELECT FROM recommendation_feedback f JOIN users u ON u.id=f.user_id
        CROSS JOIN LATERAL (SELECT u.preferences->'requestNotes'->(f.id::text) AS note) n
        WHERE f.action='requested' AND f.media_type='tv' AND f.external_id IN (t.tmdb_id,t.id::text)
          AND coalesce(CASE WHEN n.note->>'stamp'=extract(epoch from f.created_at)::text
              THEN (n.note->>'season')::integer END,1) IN (-1,s.season_number))
ORDER BY s.guide_checked_at NULLS FIRST,t.id LIMIT 1
