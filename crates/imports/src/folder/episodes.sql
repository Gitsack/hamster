SELECT to_jsonb(x) FROM (
    SELECT e.id, e.tv_show_id AS show, e.season_number AS season, e.episode_number AS number, e.title,
        coalesce(e.requested,false) AS requested,
        coalesce((SELECT relative_path FROM episode_files WHERE episode_id=e.id ORDER BY relative_path LIMIT 1),
            CASE WHEN e.has_file THEN '' END) AS path,
        EXISTS(SELECT FROM downloads d WHERE d.episode_id=e.id
            AND d.status IN ('queued','downloading','paused','importing')) AS downloading
    FROM episodes e WHERE e.tv_show_id=ANY($1)
) x
