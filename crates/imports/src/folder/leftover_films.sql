-- Undone movies with the IMDb IDs that Hamster has itself.
SELECT to_jsonb(x) FROM (
SELECT t.id,t.snapshot->>'tmdb' AS tmdb,(t.snapshot->>'year')::integer AS year,t.snapshot->>'imdb' AS imdb,(
    SELECT CASE WHEN count(DISTINCT lower(tag[1]))=1 THEN min(lower(tag[1])) END
    FROM folder_check_files f, regexp_matches(f.relative_path,'[[{]imdb(?:id)?[-=](tt[0-9]+)[]}]','gi') tag
    WHERE f.title_id=t.id AND f.state='undone' AND f.relative_path ILIKE '%imdb%') AS tag
FROM folder_check_titles t WHERE t.section='movies'
    AND EXISTS(SELECT FROM folder_check_files f WHERE f.title_id=t.id AND f.state='undone')
) x
