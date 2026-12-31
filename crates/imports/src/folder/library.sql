-- Library entries that the titles of a check could mean: by TMDB number, or by name for
-- entries without one and, without a TMDB key ($4), for all of them. $5 are IMDb IDs.
WITH active AS (
    SELECT movie_id, tv_show_id, episode_id FROM downloads
    WHERE status IN ('queued','downloading','paused','importing')
), rules AS (
    SELECT value->'rules' AS value FROM app_settings WHERE key='searchAutomation'
), upgrading AS (
    SELECT s.section FROM (VALUES ('movies'),('tvshows')) s(section), rules r
    WHERE r.value->s.section->>'mode'='automatic' AND (r.value->s.section->>'upgrades')::boolean
)
SELECT to_jsonb(x) FROM (
    SELECT m.id, 'movies' AS section, m.tmdb_id, m.imdb_id, m.title, m.year, m.requested,
        CASE WHEN m.root_folder_id IS DISTINCT FROM $1 THEN coalesce(r.name,'no library folder') END AS elsewhere,
        coalesce((SELECT relative_path FROM movie_files WHERE movie_id=m.id ORDER BY relative_path LIMIT 1),
            CASE WHEN m.has_file THEN '' END) AS path,
        EXISTS(SELECT FROM active WHERE movie_id=m.id) AS downloading,
        m.monitored AND coalesce(p.upgrade_allowed,false) AND 'movies' IN (SELECT section FROM upgrading) AS upgrades
    FROM movies m LEFT JOIN root_folders r ON r.id=m.root_folder_id
        LEFT JOIN quality_profiles p ON p.id=m.quality_profile_id
    WHERE m.kind='movie' AND (m.tmdb_id=ANY($2) OR (m.tmdb_id IS NULL AND m.imdb_id=ANY($5)) OR ((m.tmdb_id IS NULL OR $4) AND m.year=ANY($3))
        -- Those that may be the same film under another title, see near() in review.rs.
        OR (NOT $4 AND m.tmdb_id IS NULL AND m.imdb_id IS NOT NULL AND NOT coalesce(m.has_file,false)
            AND (m.year IS NULL OR m.year-1=ANY($3) OR m.year+1=ANY($3))))
    UNION ALL
    SELECT s.id, 'tvshows', s.tmdb_id, NULL, s.title, s.year, coalesce(s.requested,false),
        CASE WHEN s.root_folder_id IS DISTINCT FROM $1 THEN coalesce(r.name,'no library folder') END,
        NULL, EXISTS(SELECT FROM active WHERE tv_show_id=s.id AND episode_id IS NULL),
        s.monitored AND coalesce(p.upgrade_allowed,false) AND 'tvshows' IN (SELECT section FROM upgrading)
    FROM tv_shows s LEFT JOIN root_folders r ON r.id=s.root_folder_id
        LEFT JOIN quality_profiles p ON p.id=s.quality_profile_id
    WHERE s.tmdb_id=ANY($2) OR ((s.tmdb_id IS NULL OR $4) AND s.year=ANY($3))
) x
