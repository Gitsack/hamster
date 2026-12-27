CREATE TABLE version_profiles (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name varchar(64) NOT NULL,
    label varchar(64) NOT NULL CONSTRAINT version_profiles_label_unique UNIQUE,
    max_height integer NOT NULL DEFAULT 1080,
    quality varchar(16) NOT NULL DEFAULT 'balanced',
    audio varchar(16) NOT NULL DEFAULT 'stereo',
    subtitles boolean NOT NULL DEFAULT true,
    auto boolean NOT NULL DEFAULT false,
    created_at timestamptz NOT NULL,
    updated_at timestamptz
);
CREATE TABLE movie_versions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    movie_id uuid NOT NULL CONSTRAINT movie_versions_movie_id_foreign REFERENCES movies(id) ON DELETE CASCADE,
    profile_id uuid CONSTRAINT movie_versions_profile_id_foreign REFERENCES version_profiles(id) ON DELETE SET NULL,
    label varchar(64) NOT NULL,
    status varchar(16) NOT NULL DEFAULT 'queued',
    relative_path varchar(255),
    size_bytes bigint,
    media_info json,
    error text,
    staged_source_path text,
    encoder varchar(16),
    heartbeat_at timestamptz,
    completed_at timestamptz,
    created_at timestamptz NOT NULL,
    updated_at timestamptz,
    CONSTRAINT movie_versions_movie_id_label_unique UNIQUE (movie_id, label)
);
CREATE INDEX movie_versions_status_index ON movie_versions(status);
ALTER TABLE movie_files ADD COLUMN version_label varchar(64);
