-- Undone movies by IMDb ID ($1), with their TMDB ID. What the library knew counts before what
-- the path says.
SELECT x.imdb,x.id,x.tmdb FROM (
    SELECT t.id,t.snapshot->>'tmdb' AS tmdb,coalesce(t.snapshot->>'imdb',(
        SELECT CASE WHEN count(DISTINCT lower(tag[1]))=1 THEN min(lower(tag[1])) END
        FROM folder_check_files f, regexp_matches(f.relative_path,'[[{]imdb(?:id)?[-=](tt[0-9]+)[]}]','gi') tag
        WHERE f.title_id=t.id AND f.state='undone' AND f.relative_path ILIKE '%imdb%')) AS imdb
    FROM folder_check_titles t WHERE t.section='movies'
        AND EXISTS(SELECT FROM folder_check_files f WHERE f.title_id=t.id AND f.state='undone')
) x WHERE x.imdb=ANY($1) ORDER BY x.tmdb
