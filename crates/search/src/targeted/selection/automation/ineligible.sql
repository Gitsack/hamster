-- Why candidates.sql leaves out one title, in the order someone would fix it.
WITH item(id,profile_id,requested,released) AS (
    SELECT id,quality_profile_id,requested OR has_file,release_date FROM movies WHERE id=$1
    UNION ALL
    SELECT e.id,s.quality_profile_id,e.requested OR e.has_file,e.air_date
    FROM episodes e JOIN tv_shows s ON s.id=e.tv_show_id WHERE e.id=$1
    UNION ALL
    SELECT b.id,a.quality_profile_id,b.requested OR b.has_file,b.release_date
    FROM books b JOIN authors a ON a.id=b.author_id WHERE b.id=$1
    UNION ALL
    SELECT b.id,a.quality_profile_id,b.requested,b.release_date
    FROM albums b JOIN artists a ON a.id=b.artist_id WHERE b.id=$1
)
SELECT CASE
    WHEN EXISTS(SELECT FROM downloads d WHERE coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=$1
        AND d.status IN ('queued','downloading','paused','importing')) THEN 'Already in the queue.'
    WHEN EXISTS(SELECT FROM app_settings WHERE key='searchAttempt:'||$1 AND value->>'phase' IN ('sending','hold'))
        THEN 'Check the download client, then clear the hold in Automation.'
    WHEN NOT coalesce(requested,false) THEN 'Request this title for the library first.'
    WHEN profile_id IS NULL THEN 'Assign a quality profile first.'
    WHEN released>current_date THEN 'Not released yet.'
    WHEN (SELECT count(*) FROM downloads d WHERE d.status='failed'
        AND coalesce(d.episode_id,d.movie_id,d.album_id,d.book_id)=$1
        AND coalesce(d.error_message,'') !~* $2
        AND coalesce(d.updated_at,d.created_at)>now()-interval '24 hours')>=3
        THEN 'Three downloads failed today. Choose a release yourself or try again tomorrow.'
    ELSE 'Check the release date and match on its page.'
END FROM item
