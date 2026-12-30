-- Files that an undo took out of the library and that nothing there replaces. $1 is the
-- section, $2 the checked titles, $3 the requested seasons: -1 for all regular ones, null
-- for a movie. $4 is a single episode of them. $5 are the TMDB and library IDs of the
-- title. The newest check of a file knows it best.
SELECT DISTINCT ON (r.id,f.relative_path) r.id,r.name,r.path,c.id,f.relative_path,f.stamp
FROM folder_check_files f JOIN folder_checks c ON c.id=f.check_id JOIN root_folders r ON r.id=c.root_folder_id
WHERE f.state='undone' AND f.title_id=ANY($2)
    AND ($3::integer[] IS NULL OR f.season=ANY($3) OR (-1=ANY($3) AND f.season>0))
    AND ($4::integer IS NULL OR $4=ANY(f.episodes))
    -- Linked again, to this title or another one.
    AND NOT EXISTS(SELECT FROM movie_files x JOIN movies m ON m.id=x.movie_id
        WHERE m.root_folder_id=r.id AND x.relative_path=f.relative_path)
    AND NOT EXISTS(SELECT FROM episode_files x JOIN tv_shows s ON s.id=x.tv_show_id
        WHERE s.root_folder_id=r.id AND x.relative_path=f.relative_path)
    -- An approval asks for nothing that already has a file.
    AND NOT EXISTS(SELECT FROM movies m WHERE $1='movies' AND m.has_file AND (m.tmdb_id=ANY($5) OR m.id::text=ANY($5)))
    AND NOT EXISTS(SELECT FROM episodes e JOIN tv_shows s ON s.id=e.tv_show_id
        WHERE $1='tvshows' AND e.has_file AND (s.tmdb_id=ANY($5) OR s.id::text=ANY($5))
            AND e.season_number=f.season AND e.episode_number=ANY(f.episodes))
ORDER BY r.id,f.relative_path,c.created_at DESC LIMIT 2000
