, filtered AS (
    SELECT d.* FROM classified d WHERE d.status = ANY($1)
      -- Search before counting and paging. The ordinary queue needs no lookups here.
      AND ($6 = '' OR strpos(lower(d.title), lower($6)) > 0
        OR strpos(lower(d.error_message), lower($6)) > 0
        OR EXISTS(SELECT FROM download_clients c WHERE c.id=d.download_client_id AND strpos(lower(c.name), lower($6)) > 0)
        OR EXISTS(SELECT FROM movies m WHERE m.id=d.movie_id AND strpos(lower(m.title), lower($6)) > 0)
        OR EXISTS(SELECT FROM albums a WHERE a.id=d.album_id AND strpos(lower(a.title), lower($6)) > 0)
        OR EXISTS(SELECT FROM books b WHERE b.id=d.book_id AND strpos(lower(b.title), lower($6)) > 0)
        OR EXISTS(SELECT FROM episodes e WHERE e.id=d.episode_id AND strpos(lower(e.title), lower($6)) > 0)
        OR EXISTS(SELECT FROM tv_shows s WHERE s.id=coalesce(d.tv_show_id,(SELECT tv_show_id FROM episodes WHERE id=d.episode_id))
          AND strpos(lower(s.title), lower($6)) > 0))
      AND archived = ($2 = 'archived')
      -- Stuck imports need attention like failures do. The others finish on their own.
      AND ($2 IN ('all','archived') OR ($2 = 'attention' AND (severity = 'error' OR stuck))
        OR ($2 = 'routine' AND (severity IN ('warning','info') OR (status = 'importing' AND NOT stuck))))
)
