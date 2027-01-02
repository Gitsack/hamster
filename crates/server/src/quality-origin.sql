-- Where the quality of an imported film or episode came from. Files imported
-- earlier keep NULL. Nothing is filled in afterwards.
ALTER TABLE movie_files ADD COLUMN quality_origin jsonb;
ALTER TABLE episode_files ADD COLUMN quality_origin jsonb;
