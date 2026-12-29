-- The episode to start next, one row per show the user has watched. The dashboard
-- lists every show not removed from it. Details pass $2 for one show, removed or
-- not. It continues after the episode seen last.
-- Specials are never offered and do not move that place. Watching one still
-- counts as activity.
WITH seen AS (
 SELECT DISTINCT ON (e.tv_show_id) e.tv_show_id, e.season_number, e.episode_number,
  max(w.watched_at) OVER (PARTITION BY e.tv_show_id) stamp
 FROM user_watched w JOIN episodes e ON e.id=w.item_id
 WHERE w.user_id=$1 AND w.kind='episode' AND ($2::uuid IS NULL OR e.tv_show_id=$2)
 -- Episodes marked together share a date, so the furthest one counts.
 ORDER BY e.tv_show_id, e.season_number=0, w.watched_at DESC, e.season_number DESC, e.episode_number DESC
)
SELECT json_build_object(
 'id',f.id,'kind','episode','itemId',t.id,'section','tvshows','at',s.stamp,'start',0,'transcode',false,
 'title',coalesce(n.title,'Episode '||n.episode_number),
 'subtitle',concat(t.title,' · S',n.season_number,' E',n.episode_number),
 'show',t.title,'seasonNumber',n.season_number,'episodeNumber',n.episode_number,
 'art',t.poster_url,'duration',n.runtime*60,'hidden',h.hidden)
FROM seen s
JOIN tv_shows t ON t.id=s.tv_show_id
JOIN users u ON u.id=$1
CROSS JOIN LATERAL (
 SELECT coalesce(s.stamp<=(u.preferences->'hiddenShows'->>t.id::text)::timestamptz,false) hidden
) h
-- Walks the index of the show from its place onwards and stops at the first hit.
CROSS JOIN LATERAL (
 SELECT c.id,c.tv_show_id,c.episode_file_id,c.title,c.season_number,c.episode_number,c.runtime
 FROM episodes c
 WHERE c.tv_show_id=s.tv_show_id
  AND (c.season_number,c.episode_number)>(s.season_number,s.episode_number)
  AND NOT EXISTS (SELECT FROM user_watched w WHERE w.user_id=$1 AND w.kind='episode' AND w.item_id=c.id)
  AND EXISTS (SELECT FROM episode_files f WHERE f.tv_show_id=c.tv_show_id AND (f.episode_id=c.id OR f.id=c.episode_file_id))
 ORDER BY c.season_number,c.episode_number LIMIT 1
) n
-- The same file the library plays.
CROSS JOIN LATERAL (
 SELECT f.id FROM episode_files f
 WHERE f.tv_show_id=n.tv_show_id AND (f.episode_id=n.id OR f.id=n.episode_file_id)
 ORDER BY coalesce(f.date_added,f.created_at) DESC,f.id LIMIT 1
) f
WHERE s.season_number>0
 AND ($2 IS NOT NULL OR NOT h.hidden)
ORDER BY s.stamp DESC, t.id LIMIT 50
