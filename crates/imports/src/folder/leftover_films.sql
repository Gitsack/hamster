-- Undone movies with the IMDb IDs that Hamster has itself. With $1 also movies that a check
-- linked, as long as the library has them without an IMDb ID.
SELECT to_jsonb(x) FROM (
SELECT t.id,false AS kept,t.snapshot->>'tmdb' AS tmdb,(t.snapshot->>'year')::integer AS year,
    t.snapshot->>'imdb' AS imdb,tags.tag
FROM folder_check_titles t CROSS JOIN LATERAL (
    SELECT CASE WHEN count(DISTINCT lower(tag[1]))=1 THEN min(lower(tag[1])) END AS tag
    FROM folder_check_files f, regexp_matches(f.relative_path,'[[{]imdb(?:id)?[-=](tt[0-9]+)[]}]','gi') tag
    WHERE f.title_id=t.id AND f.state='undone' AND f.relative_path ILIKE '%imdb%') tags
WHERE t.section='movies'
    AND EXISTS(SELECT FROM folder_check_files f WHERE f.title_id=t.id AND f.state='undone')
UNION ALL
SELECT t.id,true,coalesce(m.tmdb_id,own.tmdb),m.year,
    -- It belongs to the match of the check. The entry may be another film by now.
    CASE WHEN m.tmdb_id IS NULL OR own.tmdb IS NULL OR m.tmdb_id=own.tmdb THEN t.snapshot->>'imdb' END,
    tags.tag
FROM folder_check_titles t JOIN movies m ON m.id=t.library_id AND m.imdb_id IS NULL
CROSS JOIN LATERAL (
    -- An entry without a TMDB ID keeps none when a file is linked to it.
    SELECT coalesce(t.snapshot->>'tmdb',t.choice->>'providerId',
        CASE WHEN t.clear THEN t.options->0->>'providerId' END) AS tmdb) own
CROSS JOIN LATERAL (
    SELECT CASE WHEN count(DISTINCT lower(tag[1]))=1 THEN min(lower(tag[1])) END AS tag
    FROM folder_check_files f, regexp_matches(f.relative_path,'[[{]imdb(?:id)?[-=](tt[0-9]+)[]}]','gi') tag
    WHERE f.title_id=t.id AND f.state='added' AND f.relative_path ILIKE '%imdb%') tags
WHERE $1 AND t.section='movies'
    AND EXISTS(SELECT FROM folder_check_files f WHERE f.title_id=t.id AND f.state='added')
) x
