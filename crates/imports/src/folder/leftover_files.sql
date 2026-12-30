-- Files of undone movies ($1) that nothing in the library replaces, by the rules of
-- leftover.sql.
SELECT f.title_id,r.id,r.name,r.path,f.check_id,f.relative_path,f.stamp
FROM folder_check_files f JOIN folder_check_titles t ON t.id=f.title_id
    JOIN folder_checks c ON c.id=f.check_id JOIN root_folders r ON r.id=c.root_folder_id
WHERE f.state='undone' AND f.title_id=ANY($1)
    AND NOT EXISTS(SELECT FROM movie_files x JOIN movies m ON m.id=x.movie_id
        WHERE m.root_folder_id=r.id AND x.relative_path=f.relative_path)
    AND NOT EXISTS(SELECT FROM episode_files x JOIN tv_shows s ON s.id=x.tv_show_id
        WHERE s.root_folder_id=r.id AND x.relative_path=f.relative_path)
    AND NOT EXISTS(SELECT FROM movies m WHERE m.has_file AND (m.tmdb_id=t.snapshot->>'tmdb' OR m.id=t.library_id))
LIMIT $2
