-- What people did with a title that no lock on it can hold back: these rows do not point at
-- the title with a foreign key. $1 is the movie or show, $2 its section, $3 the linked movies
-- or episodes, $4 when the files were added, $5 the file records that were made, $6 whether
-- the check created the title, $7 its TMDB ID. Watchlists and playback are private, so
-- both only count as use.
SELECT array_remove(ARRAY[
    CASE WHEN EXISTS(SELECT FROM users u, jsonb_array_elements(coalesce(u.preferences->'resume','[]')) m
        WHERE m->>'id'=ANY(SELECT unnest($5)::text))
        OR EXISTS(SELECT FROM recommendation_feedback WHERE action='interested' AND created_at>=$4
            AND media_type=CASE $2 WHEN 'movies' THEN 'movie' ELSE 'tv' END AND external_id IN ($7,$1::text))
        THEN 'used' END,
    CASE WHEN EXISTS(SELECT FROM recommendation_feedback WHERE action='requested' AND created_at>=$4
            AND media_type=CASE $2 WHEN 'movies' THEN 'movie' ELSE 'tv' END AND external_id IN ($7,$1::text))
        THEN 'requested' END,
    CASE WHEN EXISTS(SELECT FROM media_tags WHERE media_id=$1 AND ($6 OR created_at>=$4)) THEN 'tagged' END,
    CASE WHEN EXISTS(SELECT FROM problem_reports WHERE (item_id=$1 OR part_id=ANY($3)) AND ($6 OR created_at>=$4))
        THEN 'reported' END
], NULL)
