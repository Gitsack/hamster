-- Everything that happened to a title since its files were added ($4). $1 is the movie or
-- show, $2 its section, $3 the linked movies or episodes, $5 the file records that were
-- made, $6 whether the check created the title: then every trace of use is a later one.
SELECT array_remove(ARRAY[
    CASE WHEN EXISTS(SELECT FROM user_watched w WHERE ($6 OR w.watched_at>=$4)
        AND w.item_id IN (SELECT unnest($3) UNION SELECT id FROM episodes WHERE tv_show_id=$1 AND $6))
        THEN 'watched' END,
    CASE WHEN EXISTS(SELECT FROM users u, jsonb_array_elements(coalesce(u.preferences->'resume','[]')) m
        WHERE m->>'id'=ANY(SELECT unnest($5)::text)) THEN 'started' END,
    CASE WHEN EXISTS(SELECT FROM media_tags WHERE media_id=$1 AND ($6 OR created_at>=$4)) THEN 'tagged' END,
    CASE WHEN EXISTS(SELECT FROM problem_reports WHERE (item_id=$1 OR part_id=ANY($3)) AND ($6 OR created_at>=$4))
        THEN 'reported' END,
    CASE WHEN $2='tvshows' AND EXISTS(SELECT FROM app_settings WHERE key='futureEpisodes:'||$1::text AND ($6 OR created_at>=$4))
        THEN 'followed' END,
    CASE WHEN EXISTS(SELECT FROM episodes WHERE requested AND tv_show_id=$1 AND ($6 OR id=ANY($3)))
        OR EXISTS(SELECT FROM seasons WHERE requested AND tv_show_id=$1 AND $6)
        THEN 'requested' END,
    CASE WHEN EXISTS(SELECT FROM downloads WHERE ($6 OR created_at>=$4)
        AND (movie_id=$1 OR episode_id=ANY($3) OR (tv_show_id=$1 AND (episode_id IS NULL OR $6)))) THEN 'download' END,
    CASE WHEN EXISTS(SELECT FROM blacklisted_releases WHERE ($6 OR created_at>=$4) AND (movie_id=$1 OR episode_id=ANY($3)))
        OR EXISTS(SELECT FROM history WHERE ($6 OR created_at>=$4) AND (movie_id=$1 OR episode_id=ANY($3) OR (tv_show_id=$1 AND $6)))
        THEN 'download' END,
    CASE WHEN EXISTS(SELECT FROM media_versions WHERE ($6 OR created_at>=$4) AND (movie_id=$1 OR episode_id=ANY($3)))
        THEN 'version' END,
    CASE WHEN EXISTS(SELECT FROM movie_files WHERE movie_id=$1 AND id<>ALL($5))
        OR EXISTS(SELECT FROM episode_files WHERE id<>ALL($5) AND (episode_id=ANY($3) OR (tv_show_id=$1 AND $6)))
        THEN 'other_file' END
], NULL)
