ALTER TABLE movie_versions RENAME TO media_versions;
ALTER TABLE media_versions
    ALTER COLUMN movie_id DROP NOT NULL,
    ADD COLUMN episode_id uuid CONSTRAINT media_versions_episode_id_foreign REFERENCES episodes(id) ON DELETE CASCADE,
    ADD COLUMN tv_show_id uuid CONSTRAINT media_versions_tv_show_id_foreign REFERENCES tv_shows(id) ON DELETE CASCADE,
    ADD CONSTRAINT media_versions_episode_id_label_unique UNIQUE (episode_id, label),
    ADD CONSTRAINT media_versions_one_owner CHECK ((movie_id IS NULL) <> (episode_id IS NULL));
CREATE INDEX media_versions_tv_show_id_index ON media_versions(tv_show_id);
ALTER TABLE episode_files ADD COLUMN version_label varchar(64);
ALTER TABLE version_profiles ADD COLUMN for_movies boolean NOT NULL DEFAULT true,
    ADD COLUMN for_tv boolean NOT NULL DEFAULT true;
