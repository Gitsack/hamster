-- Shows count regular episodes on disk only. Specials never hold back a show.
SELECT json_build_object(
    'movies', coalesce((
        SELECT json_agg(json_build_object('id', item_id, 'watchedAt', watched_at))
        FROM user_watched WHERE user_id = $1 AND kind = 'movie'), '[]'),
    'shows', coalesce((
        SELECT json_agg(json_build_object('id', tv_show_id, 'watched', watched, 'available', available))
        FROM (
            SELECT e.tv_show_id, count(*) AS available, count(w.item_id) AS watched
            FROM episodes e
            LEFT JOIN user_watched w ON w.user_id = $1 AND w.kind = 'episode' AND w.item_id = e.id
            WHERE e.has_file AND e.season_number > 0
            GROUP BY e.tv_show_id
            HAVING count(w.item_id) > 0
        ) s), '[]')
)
