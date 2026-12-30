-- Keeps the IMDb IDs $2 of the films with the TMDB IDs $1 with the checks that linked them.
UPDATE folder_check_titles t SET snapshot=t.snapshot||jsonb_build_object('imdb',x.imdb)
FROM unnest($1::text[],$2::text[]) AS x(tmdb,imdb)
WHERE t.section='movies' AND t.snapshot IS NOT NULL AND t.snapshot->>'imdb' IS NULL
    AND x.tmdb=coalesce(t.snapshot->>'tmdb',t.choice->>'providerId',
        CASE WHEN t.clear THEN t.options->0->>'providerId' END)
    AND EXISTS(SELECT FROM folder_check_files f WHERE f.title_id=t.id AND f.state='added')
