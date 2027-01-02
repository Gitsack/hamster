-- Fresh installations use a single native schema revision.
CREATE TABLE public.hamster_schema (
    singleton boolean PRIMARY KEY DEFAULT true CHECK (singleton),
    version integer NOT NULL
);
INSERT INTO public.hamster_schema (version) VALUES (66);
CREATE TYPE public.import_list_media_type AS ENUM (
    'movies',
    'tv',
    'music',
    'books'
);
CREATE TYPE public.import_list_type AS ENUM (
    'trakt_watchlist',
    'trakt_list',
    'imdb_list',
    'simkl_watchlist'
);
CREATE TABLE public.albums (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    artist_id uuid NOT NULL,
    musicbrainz_id uuid,
    musicbrainz_release_group_id uuid,
    title character varying(500) NOT NULL,
    overview text,
    album_type text DEFAULT 'album'::text,
    secondary_types character varying[] DEFAULT '{}'::character varying[],
    release_date date,
    image_url text,
    monitored boolean DEFAULT true NOT NULL,
    requested boolean DEFAULT false NOT NULL,
    any_release_ok boolean DEFAULT true NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    CONSTRAINT albums_album_type_check CHECK ((album_type = ANY (ARRAY['album'::text, 'ep'::text, 'single'::text, 'compilation'::text, 'live'::text, 'remix'::text, 'other'::text])))
);
CREATE TABLE public.api_keys (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL,
    name character varying(255) NOT NULL,
    key character varying(64) NOT NULL,
    last_used_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.app_settings (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    key character varying(255) NOT NULL,
    value jsonb NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.artists (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    musicbrainz_id uuid,
    name character varying(500) NOT NULL,
    sort_name character varying(500),
    disambiguation text,
    overview text,
    status text DEFAULT 'unknown'::text,
    artist_type character varying(100),
    country character varying(3),
    formed_at date,
    ended_at date,
    image_url text,
    monitored boolean DEFAULT false NOT NULL,
    quality_profile_id uuid,
    root_folder_id uuid,
    added_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    needs_review boolean DEFAULT false,
    monitored_at timestamp with time zone,
    CONSTRAINT artists_status_check CHECK ((status = ANY (ARRAY['continuing'::text, 'ended'::text, 'unknown'::text])))
);
CREATE TABLE public.authors (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    goodreads_id character varying(255),
    openlibrary_id character varying(255),
    name character varying(255) NOT NULL,
    sort_name character varying(255),
    overview text,
    image_url character varying(255),
    quality_profile_id uuid,
    root_folder_id uuid,
    added_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    needs_review boolean DEFAULT false,
    monitored boolean DEFAULT false NOT NULL,
    monitored_at timestamp with time zone,
    kind character varying(16) DEFAULT 'author'::character varying NOT NULL,
    external_id character varying(255),
    CONSTRAINT authors_kind_check CHECK (((kind)::text = ANY ((ARRAY['author'::character varying, 'comic'::character varying, 'manga'::character varying, 'magazine'::character varying])::text[])))
);
CREATE TABLE public.blacklisted_releases (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    guid character varying(500) NOT NULL,
    indexer character varying(255) NOT NULL,
    title character varying(500) NOT NULL,
    movie_id uuid,
    episode_id uuid,
    album_id uuid,
    book_id uuid,
    reason text NOT NULL,
    failure_type character varying(100) NOT NULL,
    blacklisted_at timestamp with time zone NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.book_files (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    book_id uuid NOT NULL,
    relative_path text NOT NULL,
    size_bytes bigint NOT NULL,
    format character varying(255),
    quality character varying(255),
    date_added timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    part_number integer
);
CREATE TABLE public.books (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    author_id uuid NOT NULL,
    goodreads_id character varying(255),
    openlibrary_id character varying(255),
    isbn character varying(255),
    isbn13 character varying(255),
    title character varying(255) NOT NULL,
    sort_title character varying(255),
    overview text,
    release_date date,
    page_count integer,
    publisher character varying(255),
    language character varying(255),
    cover_url character varying(255),
    rating real,
    ratings_count integer,
    genres json,
    series_name character varying(255),
    series_position real,
    requested boolean DEFAULT false,
    has_file boolean DEFAULT false,
    added_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    kind character varying(16) DEFAULT 'ebook'::character varying NOT NULL,
    issue character varying(32),
    narrator character varying(255),
    duration_minutes integer,
    CONSTRAINT books_kind_check CHECK (((kind)::text = ANY ((ARRAY['ebook'::character varying, 'audiobook'::character varying, 'comic'::character varying, 'manga'::character varying, 'magazine'::character varying])::text[])))
);
CREATE TABLE public.custom_formats (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    include_when_renaming boolean DEFAULT false NOT NULL,
    specifications jsonb DEFAULT '[]'::jsonb NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.download_client_tags (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    tag_id uuid NOT NULL,
    download_client_id uuid NOT NULL,
    created_at timestamp with time zone NOT NULL
);
CREATE TABLE public.download_clients (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    type text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    priority integer DEFAULT 1 NOT NULL,
    settings jsonb DEFAULT '{}'::jsonb NOT NULL,
    remove_completed_downloads boolean DEFAULT true NOT NULL,
    remove_failed_downloads boolean DEFAULT true NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    CONSTRAINT download_clients_type_check CHECK ((type = ANY (ARRAY['sabnzbd'::text, 'nzbget'::text, 'qbittorrent'::text, 'transmission'::text, 'deluge'::text, 'rtorrent'::text])))
);
CREATE TABLE public.downloads (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    download_client_id uuid,
    external_id character varying(255),
    title character varying(500) NOT NULL,
    status text DEFAULT 'queued'::text,
    progress numeric(5,2) DEFAULT '0'::numeric,
    size_bytes bigint,
    remaining_bytes bigint,
    eta_seconds integer,
    album_id uuid,
    release_id uuid,
    indexer_id uuid,
    media_type character varying(255),
    movie_id uuid,
    tv_show_id uuid,
    episode_id uuid,
    book_id uuid,
    nzb_info jsonb DEFAULT '{}'::jsonb,
    output_path text,
    error_message text,
    started_at timestamp with time zone,
    completed_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    CONSTRAINT downloads_status_check CHECK ((status = ANY (ARRAY['queued'::text, 'downloading'::text, 'paused'::text, 'completed'::text, 'failed'::text, 'importing'::text])))
);
CREATE TABLE public.episode_files (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    episode_id uuid NOT NULL,
    tv_show_id uuid NOT NULL,
    relative_path text NOT NULL,
    size_bytes bigint NOT NULL,
    quality character varying(255),
    media_info json,
    date_added timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    version_label character varying(64)
);
CREATE TABLE public.episodes (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    tv_show_id uuid NOT NULL,
    season_id uuid NOT NULL,
    tmdb_id character varying(255),
    imdb_id character varying(255),
    season_number integer NOT NULL,
    episode_number integer NOT NULL,
    title character varying(255),
    overview text,
    air_date date,
    runtime integer,
    still_url character varying(255),
    rating real,
    votes integer,
    requested boolean DEFAULT false,
    has_file boolean DEFAULT false,
    episode_file_id uuid,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    last_search_at timestamp with time zone
);
CREATE TABLE public.for_you_pools (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL,
    mode character varying(16) NOT NULL,
    media_type character varying(8) NOT NULL,
    cards jsonb DEFAULT '[]'::jsonb NOT NULL,
    signals jsonb,
    stale boolean DEFAULT false NOT NULL,
    built_at timestamp with time zone NOT NULL
);
CREATE TABLE public.history (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    event_type text NOT NULL,
    source_title text,
    album_id uuid,
    artist_id uuid,
    track_file_id uuid,
    download_id uuid,
    quality character varying(50),
    data jsonb DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL,
    movie_id uuid,
    tv_show_id uuid,
    episode_id uuid,
    book_id uuid,
    movie_file_id uuid,
    episode_file_id uuid,
    book_file_id uuid,
    CONSTRAINT history_event_type_check CHECK ((event_type = ANY (ARRAY['grabbed'::text, 'download_completed'::text, 'download_failed'::text, 'import_completed'::text, 'import_failed'::text, 'deleted'::text, 'renamed'::text])))
);
CREATE TABLE public.import_lists (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    type public.import_list_type NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    settings jsonb DEFAULT '{}'::jsonb NOT NULL,
    media_type public.import_list_media_type NOT NULL,
    quality_profile_id uuid,
    root_folder_id uuid,
    auto_add boolean DEFAULT false NOT NULL,
    sync_interval_minutes integer DEFAULT 360 NOT NULL,
    last_synced_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.indexer_tags (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    tag_id uuid NOT NULL,
    indexer_id uuid NOT NULL,
    created_at timestamp with time zone NOT NULL
);
CREATE TABLE public.indexers (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    type text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    priority integer DEFAULT 25 NOT NULL,
    settings jsonb DEFAULT '{}'::jsonb NOT NULL,
    supports_search boolean DEFAULT true NOT NULL,
    supports_rss boolean DEFAULT true NOT NULL,
    prowlarr_indexer_id integer,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    CONSTRAINT indexers_type_check CHECK ((type = ANY (ARRAY['newznab'::text, 'prowlarr'::text])))
);
CREATE TABLE public.media_server_configs (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    type character varying(50) NOT NULL,
    host character varying(255) NOT NULL,
    port integer NOT NULL,
    api_key character varying(500) NOT NULL,
    use_ssl boolean DEFAULT false,
    enabled boolean DEFAULT true,
    library_sections jsonb DEFAULT '[]'::jsonb,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.media_tags (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    tag_id uuid NOT NULL,
    media_type character varying(50) NOT NULL,
    media_id uuid NOT NULL,
    created_at timestamp with time zone NOT NULL
);
CREATE TABLE public.media_versions (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    movie_id uuid,
    profile_id uuid,
    label character varying(64) NOT NULL,
    status character varying(16) DEFAULT 'queued'::character varying NOT NULL,
    relative_path text,
    size_bytes bigint,
    media_info json,
    error text,
    staged_source_path text,
    encoder character varying(16),
    heartbeat_at timestamp with time zone,
    completed_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    episode_id uuid,
    tv_show_id uuid,
    keep_only boolean DEFAULT false NOT NULL,
    CONSTRAINT media_versions_one_owner CHECK (((movie_id IS NULL) <> (episode_id IS NULL)))
);
CREATE TABLE public.metadata_profiles (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    primary_album_types character varying[] DEFAULT '{}'::character varying[],
    secondary_album_types character varying[] DEFAULT '{}'::character varying[],
    release_statuses character varying[] DEFAULT '{}'::character varying[],
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.movie_files (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    movie_id uuid NOT NULL,
    relative_path text NOT NULL,
    size_bytes bigint NOT NULL,
    quality character varying(255),
    media_info json,
    date_added timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    version_label character varying(64)
);
CREATE TABLE public.movies (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    tmdb_id character varying(255),
    imdb_id character varying(255),
    title character varying(255) NOT NULL,
    original_title character varying(255),
    sort_title character varying(255),
    overview text,
    release_date date,
    year integer,
    runtime integer,
    status character varying(255),
    poster_url character varying(255),
    backdrop_url character varying(255),
    rating real,
    votes integer,
    genres json,
    requested boolean DEFAULT false,
    has_file boolean DEFAULT false,
    quality_profile_id uuid,
    root_folder_id uuid,
    added_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    needs_review boolean DEFAULT false,
    monitored boolean DEFAULT false NOT NULL,
    original_language character varying(10),
    kind character varying(16) DEFAULT 'movie'::character varying NOT NULL,
    artist_name character varying(255),
    musicbrainz_id character varying(64),
    CONSTRAINT movies_kind_check CHECK (((kind)::text = ANY ((ARRAY['movie'::character varying, 'music_video'::character varying])::text[])))
);
CREATE TABLE public.notification_history (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    provider_id uuid,
    event_type character varying(50) NOT NULL,
    title character varying(255) NOT NULL,
    message text,
    success boolean DEFAULT false,
    error_message text,
    created_at timestamp with time zone NOT NULL
);
CREATE TABLE public.notification_providers (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    type character varying(50) NOT NULL,
    enabled boolean DEFAULT true,
    settings jsonb NOT NULL,
    on_grab boolean DEFAULT false,
    on_download_complete boolean DEFAULT true,
    on_import_complete boolean DEFAULT true,
    on_import_failed boolean DEFAULT true,
    on_upgrade boolean DEFAULT true,
    on_rename boolean DEFAULT false,
    on_delete boolean DEFAULT false,
    on_health_issue boolean DEFAULT true,
    on_health_restored boolean DEFAULT false,
    include_music boolean DEFAULT true,
    include_movies boolean DEFAULT true,
    include_tv boolean DEFAULT true,
    include_books boolean DEFAULT true,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.password_reset_tokens (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL,
    token_hash character varying(255) NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    used_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL
);
CREATE TABLE public.prowlarr_configs (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    base_url text NOT NULL,
    api_key text NOT NULL,
    sync_enabled boolean DEFAULT true NOT NULL,
    sync_categories integer[] DEFAULT '{}'::integer[],
    last_synced_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.quality_profile_custom_formats (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    quality_profile_id uuid NOT NULL,
    custom_format_id uuid NOT NULL,
    score integer DEFAULT 0 NOT NULL,
    created_at timestamp with time zone NOT NULL
);
CREATE TABLE public.quality_profiles (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    cutoff integer NOT NULL,
    items jsonb DEFAULT '[]'::jsonb NOT NULL,
    upgrade_allowed boolean DEFAULT true NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    media_type character varying(50),
    min_size_mb integer,
    max_size_mb integer,
    requirements jsonb
);
CREATE TABLE public.recommendation_feedback (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL,
    media_type text NOT NULL,
    external_id character varying(64) NOT NULL,
    action text NOT NULL,
    title character varying(255),
    genres text[] DEFAULT '{}'::text[] NOT NULL,
    created_at timestamp with time zone NOT NULL,
    poster_url character varying(512),
    year integer,
    CONSTRAINT recommendation_feedback_action_check CHECK ((action = ANY (ARRAY['requested'::text, 'skipped'::text, 'interested'::text]))),
    CONSTRAINT recommendation_feedback_media_type_check CHECK ((media_type = ANY (ARRAY['movie'::text, 'tv'::text, 'album'::text, 'book'::text])))
);
CREATE TABLE public.releases (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    album_id uuid NOT NULL,
    musicbrainz_id uuid,
    title character varying(500),
    country character varying(3),
    label character varying(500),
    catalog_number character varying(100),
    format character varying(100),
    track_count integer,
    disc_count integer DEFAULT 1,
    release_date date,
    monitored boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.root_folders (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    path text NOT NULL,
    media_type character varying(50),
    accessible boolean DEFAULT true NOT NULL,
    free_space_bytes bigint,
    total_space_bytes bigint,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    last_scanned_at timestamp with time zone,
    scan_status character varying(50) DEFAULT 'idle'::character varying
);
CREATE TABLE public.scheduled_tasks (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    type text NOT NULL,
    interval_minutes integer NOT NULL,
    last_run_at timestamp with time zone,
    next_run_at timestamp with time zone,
    last_duration_ms integer,
    enabled boolean DEFAULT true NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    last_status character varying(255),
    last_error text,
    CONSTRAINT scheduled_tasks_type_check CHECK ((type = ANY (ARRAY['rss_sync'::text, 'library_scan'::text, 'cleanup'::text, 'refresh_artist'::text, 'backup'::text, 'download_monitor'::text, 'requested_search'::text, 'completed_scanner'::text, 'refresh_metadata'::text, 'folder_scan'::text, 'stuck_import_recovery'::text, 'for_you_refresh'::text])))
);
CREATE TABLE public.seasons (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    tv_show_id uuid NOT NULL,
    tmdb_id character varying(255),
    season_number integer NOT NULL,
    title character varying(255),
    overview text,
    air_date date,
    poster_url character varying(255),
    episode_count integer DEFAULT 0,
    requested boolean DEFAULT false,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.tags (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.track_files (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    track_id uuid,
    album_id uuid NOT NULL,
    relative_path text NOT NULL,
    size_bytes bigint NOT NULL,
    quality character varying(50),
    media_info jsonb DEFAULT '{}'::jsonb,
    date_added timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.tracks (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    release_id uuid,
    album_id uuid NOT NULL,
    musicbrainz_id uuid,
    title character varying(500) NOT NULL,
    disc_number integer DEFAULT 1 NOT NULL,
    track_number integer NOT NULL,
    duration_ms integer,
    has_file boolean DEFAULT false NOT NULL,
    requested boolean DEFAULT false NOT NULL,
    track_file_id uuid,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.tv_shows (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    tmdb_id character varying(255),
    imdb_id character varying(255),
    tvdb_id character varying(255),
    title character varying(255) NOT NULL,
    original_title character varying(255),
    sort_title character varying(255),
    overview text,
    first_aired date,
    year integer,
    runtime integer,
    status character varying(255),
    network character varying(255),
    poster_url character varying(255),
    backdrop_url character varying(255),
    rating real,
    votes integer,
    genres json,
    season_count integer DEFAULT 0,
    episode_count integer DEFAULT 0,
    requested boolean DEFAULT false,
    quality_profile_id uuid,
    root_folder_id uuid,
    added_at timestamp with time zone,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    needs_review boolean DEFAULT false,
    monitored boolean DEFAULT false NOT NULL,
    alternate_titles json DEFAULT '[]'::json,
    series_type character varying(255) DEFAULT 'standard'::character varying,
    original_language character varying(10)
);
CREATE TABLE public.unmatched_files (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    root_folder_id uuid,
    relative_path text NOT NULL,
    file_name character varying(500) NOT NULL,
    media_type character varying(50) NOT NULL,
    file_size_bytes bigint,
    parsed_info json,
    status character varying(50) DEFAULT 'pending'::character varying,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
CREATE TABLE public.user_settings (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL,
    ui_theme text DEFAULT 'system'::text,
    default_quality_profile_id uuid,
    notification_settings jsonb DEFAULT '{}'::jsonb,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    for_you_types text[],
    for_you_mode character varying(20),
    CONSTRAINT user_settings_ui_theme_check CHECK ((ui_theme = ANY (ARRAY['light'::text, 'dark'::text, 'system'::text])))
);
CREATE TABLE public.users (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    full_name character varying(255),
    email character varying(254) NOT NULL,
    password character varying(255) NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    is_admin boolean DEFAULT false NOT NULL,
    preferences jsonb DEFAULT '{}'::jsonb
);
CREATE TABLE public.version_profiles (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(64) NOT NULL,
    label character varying(64) NOT NULL,
    max_height integer DEFAULT 1080 NOT NULL,
    quality character varying(16) DEFAULT 'balanced'::character varying NOT NULL,
    audio character varying(16) DEFAULT 'stereo'::character varying NOT NULL,
    subtitles boolean DEFAULT true NOT NULL,
    auto boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone,
    for_movies boolean DEFAULT true NOT NULL,
    for_tv boolean DEFAULT true NOT NULL
);
CREATE TABLE public.webhook_history (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    webhook_id uuid,
    event_type character varying(50) NOT NULL,
    payload jsonb NOT NULL,
    response_status integer,
    response_body text,
    success boolean DEFAULT false,
    error_message text,
    created_at timestamp with time zone NOT NULL
);
CREATE TABLE public.webhooks (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    name character varying(255) NOT NULL,
    url text NOT NULL,
    enabled boolean DEFAULT true,
    method character varying(10) DEFAULT 'POST'::character varying,
    events jsonb NOT NULL,
    headers jsonb,
    payload_template text,
    on_grab boolean DEFAULT true,
    on_download_complete boolean DEFAULT true,
    on_import_complete boolean DEFAULT true,
    on_import_failed boolean DEFAULT true,
    on_upgrade boolean DEFAULT true,
    on_rename boolean DEFAULT false,
    on_delete boolean DEFAULT false,
    on_health_issue boolean DEFAULT true,
    on_health_restored boolean DEFAULT false,
    created_at timestamp with time zone NOT NULL,
    updated_at timestamp with time zone
);
ALTER TABLE ONLY public.albums
    ADD CONSTRAINT albums_musicbrainz_id_unique UNIQUE (musicbrainz_id);
ALTER TABLE ONLY public.albums
    ADD CONSTRAINT albums_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.api_keys
    ADD CONSTRAINT api_keys_key_unique UNIQUE (key);
ALTER TABLE ONLY public.api_keys
    ADD CONSTRAINT api_keys_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.app_settings
    ADD CONSTRAINT app_settings_key_unique UNIQUE (key);
ALTER TABLE ONLY public.app_settings
    ADD CONSTRAINT app_settings_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.artists
    ADD CONSTRAINT artists_musicbrainz_id_unique UNIQUE (musicbrainz_id);
ALTER TABLE ONLY public.artists
    ADD CONSTRAINT artists_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.authors
    ADD CONSTRAINT authors_goodreads_id_unique UNIQUE (goodreads_id);
ALTER TABLE ONLY public.authors
    ADD CONSTRAINT authors_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.blacklisted_releases
    ADD CONSTRAINT blacklisted_releases_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.book_files
    ADD CONSTRAINT book_files_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.books
    ADD CONSTRAINT books_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.custom_formats
    ADD CONSTRAINT custom_formats_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.download_client_tags
    ADD CONSTRAINT download_client_tags_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.download_client_tags
    ADD CONSTRAINT download_client_tags_tag_id_download_client_id_unique UNIQUE (tag_id, download_client_id);
ALTER TABLE ONLY public.download_clients
    ADD CONSTRAINT download_clients_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.episode_files
    ADD CONSTRAINT episode_files_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.episodes
    ADD CONSTRAINT episodes_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.episodes
    ADD CONSTRAINT episodes_tv_show_id_season_number_episode_number_unique UNIQUE (tv_show_id, season_number, episode_number);
ALTER TABLE ONLY public.for_you_pools
    ADD CONSTRAINT for_you_pools_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.for_you_pools
    ADD CONSTRAINT for_you_pools_user_id_mode_media_type_unique UNIQUE (user_id, mode, media_type);
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.import_lists
    ADD CONSTRAINT import_lists_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.indexer_tags
    ADD CONSTRAINT indexer_tags_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.indexer_tags
    ADD CONSTRAINT indexer_tags_tag_id_indexer_id_unique UNIQUE (tag_id, indexer_id);
ALTER TABLE ONLY public.indexers
    ADD CONSTRAINT indexers_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.media_server_configs
    ADD CONSTRAINT media_server_configs_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.media_tags
    ADD CONSTRAINT media_tags_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.media_tags
    ADD CONSTRAINT media_tags_tag_id_media_type_media_id_unique UNIQUE (tag_id, media_type, media_id);
ALTER TABLE ONLY public.media_versions
    ADD CONSTRAINT media_versions_episode_id_label_unique UNIQUE (episode_id, label);
ALTER TABLE ONLY public.metadata_profiles
    ADD CONSTRAINT metadata_profiles_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.movie_files
    ADD CONSTRAINT movie_files_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.media_versions
    ADD CONSTRAINT movie_versions_movie_id_label_unique UNIQUE (movie_id, label);
ALTER TABLE ONLY public.media_versions
    ADD CONSTRAINT movie_versions_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.movies
    ADD CONSTRAINT movies_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.movies
    ADD CONSTRAINT movies_tmdb_id_unique UNIQUE (tmdb_id);
ALTER TABLE ONLY public.notification_history
    ADD CONSTRAINT notification_history_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.notification_providers
    ADD CONSTRAINT notification_providers_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT password_reset_tokens_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT password_reset_tokens_token_hash_unique UNIQUE (token_hash);
ALTER TABLE ONLY public.prowlarr_configs
    ADD CONSTRAINT prowlarr_configs_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.quality_profile_custom_formats
    ADD CONSTRAINT quality_profile_custom_formats_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.quality_profile_custom_formats
    ADD CONSTRAINT quality_profile_custom_formats_quality_profile_id_custom_format UNIQUE (quality_profile_id, custom_format_id);
ALTER TABLE ONLY public.quality_profiles
    ADD CONSTRAINT quality_profiles_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.recommendation_feedback
    ADD CONSTRAINT recommendation_feedback_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.recommendation_feedback
    ADD CONSTRAINT recommendation_feedback_user_id_media_type_external_id_unique UNIQUE (user_id, media_type, external_id);
ALTER TABLE ONLY public.releases
    ADD CONSTRAINT releases_musicbrainz_id_unique UNIQUE (musicbrainz_id);
ALTER TABLE ONLY public.releases
    ADD CONSTRAINT releases_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.root_folders
    ADD CONSTRAINT root_folders_path_unique UNIQUE (path);
ALTER TABLE ONLY public.root_folders
    ADD CONSTRAINT root_folders_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.scheduled_tasks
    ADD CONSTRAINT scheduled_tasks_name_unique UNIQUE (name);
ALTER TABLE ONLY public.scheduled_tasks
    ADD CONSTRAINT scheduled_tasks_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.seasons
    ADD CONSTRAINT seasons_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.seasons
    ADD CONSTRAINT seasons_tv_show_id_season_number_unique UNIQUE (tv_show_id, season_number);
ALTER TABLE ONLY public.tags
    ADD CONSTRAINT tags_name_unique UNIQUE (name);
ALTER TABLE ONLY public.tags
    ADD CONSTRAINT tags_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.track_files
    ADD CONSTRAINT track_files_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.tracks
    ADD CONSTRAINT tracks_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.tv_shows
    ADD CONSTRAINT tv_shows_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.tv_shows
    ADD CONSTRAINT tv_shows_tmdb_id_unique UNIQUE (tmdb_id);
ALTER TABLE ONLY public.unmatched_files
    ADD CONSTRAINT unmatched_files_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.user_settings
    ADD CONSTRAINT user_settings_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.user_settings
    ADD CONSTRAINT user_settings_user_id_unique UNIQUE (user_id);
ALTER TABLE ONLY public.users
    ADD CONSTRAINT users_email_unique UNIQUE (email);
ALTER TABLE ONLY public.users
    ADD CONSTRAINT users_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.version_profiles
    ADD CONSTRAINT version_profiles_label_unique UNIQUE (label);
ALTER TABLE ONLY public.version_profiles
    ADD CONSTRAINT version_profiles_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.webhook_history
    ADD CONSTRAINT webhook_history_pkey PRIMARY KEY (id);
ALTER TABLE ONLY public.webhooks
    ADD CONSTRAINT webhooks_pkey PRIMARY KEY (id);
CREATE INDEX albums_artist_id_index ON public.albums USING btree (artist_id);
CREATE INDEX albums_monitored_index ON public.albums USING btree (monitored);
CREATE INDEX albums_musicbrainz_id_index ON public.albums USING btree (musicbrainz_id);
CREATE INDEX albums_release_date_index ON public.albums USING btree (release_date);
CREATE INDEX albums_requested_index ON public.albums USING btree (requested);
CREATE INDEX albums_title_index ON public.albums USING btree (title);
CREATE INDEX api_keys_key_index ON public.api_keys USING btree (key);
CREATE INDEX api_keys_user_id_index ON public.api_keys USING btree (user_id);
CREATE INDEX artists_monitored_index ON public.artists USING btree (monitored);
CREATE INDEX artists_musicbrainz_id_index ON public.artists USING btree (musicbrainz_id);
CREATE INDEX artists_name_index ON public.artists USING btree (name);
CREATE UNIQUE INDEX authors_external_id_unique ON public.authors USING btree (external_id) WHERE (external_id IS NOT NULL);
CREATE INDEX blacklisted_releases_album_id_index ON public.blacklisted_releases USING btree (album_id);
CREATE INDEX blacklisted_releases_book_id_index ON public.blacklisted_releases USING btree (book_id);
CREATE INDEX blacklisted_releases_episode_id_index ON public.blacklisted_releases USING btree (episode_id);
CREATE INDEX blacklisted_releases_expires_at_index ON public.blacklisted_releases USING btree (expires_at);
CREATE INDEX blacklisted_releases_guid_indexer_index ON public.blacklisted_releases USING btree (guid, indexer);
CREATE INDEX blacklisted_releases_movie_id_index ON public.blacklisted_releases USING btree (movie_id);
CREATE INDEX book_files_book_id_index ON public.book_files USING btree (book_id);
CREATE INDEX books_author_id_index ON public.books USING btree (author_id);
CREATE UNIQUE INDEX books_author_issue_unique ON public.books USING btree (author_id, issue) WHERE (issue IS NOT NULL);
CREATE INDEX books_has_file_index ON public.books USING btree (has_file);
CREATE INDEX books_requested_has_file_index ON public.books USING btree (requested, has_file);
CREATE INDEX books_requested_index ON public.books USING btree (requested);
CREATE INDEX books_title_index ON public.books USING btree (title);
CREATE INDEX download_clients_type_index ON public.download_clients USING btree (type);
CREATE UNIQUE INDEX downloads_client_external_id_active_unique ON public.downloads USING btree (download_client_id, external_id) WHERE ((external_id IS NOT NULL) AND (status = ANY (ARRAY['queued'::text, 'downloading'::text, 'paused'::text, 'importing'::text])));
CREATE INDEX downloads_media_type_index ON public.downloads USING btree (media_type);
CREATE INDEX downloads_status_index ON public.downloads USING btree (status);
CREATE INDEX episode_files_episode_id_index ON public.episode_files USING btree (episode_id);
CREATE INDEX episodes_air_date_index ON public.episodes USING btree (air_date);
CREATE INDEX episodes_has_file_index ON public.episodes USING btree (has_file);
CREATE INDEX episodes_requested_has_file_index ON public.episodes USING btree (requested, has_file);
CREATE INDEX episodes_requested_index ON public.episodes USING btree (requested);
CREATE INDEX episodes_wanted_search_order_index ON public.episodes USING btree (requested, has_file, last_search_at);
CREATE INDEX history_album_id_index ON public.history USING btree (album_id);
CREATE INDEX history_artist_id_index ON public.history USING btree (artist_id);
CREATE INDEX history_book_id_index ON public.history USING btree (book_id);
CREATE INDEX history_created_at_index ON public.history USING btree (created_at);
CREATE INDEX history_episode_id_index ON public.history USING btree (episode_id);
CREATE INDEX history_event_type_index ON public.history USING btree (event_type);
CREATE INDEX history_movie_id_index ON public.history USING btree (movie_id);
CREATE INDEX history_tv_show_id_index ON public.history USING btree (tv_show_id);
CREATE INDEX media_server_configs_enabled_index ON public.media_server_configs USING btree (enabled);
CREATE INDEX media_tags_media_index ON public.media_tags USING btree (media_type, media_id);
CREATE INDEX media_tags_tag_id_index ON public.media_tags USING btree (tag_id);
CREATE INDEX media_versions_tv_show_id_index ON public.media_versions USING btree (tv_show_id);
CREATE INDEX movie_files_movie_id_index ON public.movie_files USING btree (movie_id);
CREATE INDEX movie_versions_status_index ON public.media_versions USING btree (status);
CREATE INDEX movies_has_file_index ON public.movies USING btree (has_file);
CREATE INDEX movies_monitored_index ON public.movies USING btree (monitored);
CREATE INDEX movies_release_date_index ON public.movies USING btree (release_date);
CREATE INDEX movies_requested_has_file_index ON public.movies USING btree (requested, has_file);
CREATE INDEX movies_requested_index ON public.movies USING btree (requested);
CREATE INDEX movies_title_index ON public.movies USING btree (title);
CREATE INDEX notification_history_created_at_index ON public.notification_history USING btree (created_at);
CREATE INDEX notification_history_provider_id_index ON public.notification_history USING btree (provider_id);
CREATE INDEX notification_providers_enabled_index ON public.notification_providers USING btree (enabled);
CREATE INDEX notification_providers_type_index ON public.notification_providers USING btree (type);
CREATE INDEX quality_profiles_media_type_index ON public.quality_profiles USING btree (media_type);
CREATE INDEX releases_album_id_index ON public.releases USING btree (album_id);
CREATE INDEX releases_musicbrainz_id_index ON public.releases USING btree (musicbrainz_id);
CREATE INDEX track_files_album_id_index ON public.track_files USING btree (album_id);
CREATE INDEX track_files_track_id_index ON public.track_files USING btree (track_id);
CREATE INDEX tracks_album_id_index ON public.tracks USING btree (album_id);
CREATE INDEX tracks_musicbrainz_id_index ON public.tracks USING btree (musicbrainz_id);
CREATE INDEX tracks_release_id_index ON public.tracks USING btree (release_id);
CREATE INDEX tv_shows_monitored_index ON public.tv_shows USING btree (monitored);
CREATE INDEX tv_shows_requested_index ON public.tv_shows USING btree (requested);
CREATE INDEX tv_shows_title_index ON public.tv_shows USING btree (title);
CREATE INDEX unmatched_files_root_folder_id_index ON public.unmatched_files USING btree (root_folder_id);
CREATE INDEX unmatched_files_status_media_type_index ON public.unmatched_files USING btree (status, media_type);
CREATE INDEX webhook_history_created_at_index ON public.webhook_history USING btree (created_at);
CREATE INDEX webhook_history_webhook_id_index ON public.webhook_history USING btree (webhook_id);
ALTER TABLE ONLY public.albums
    ADD CONSTRAINT albums_artist_id_foreign FOREIGN KEY (artist_id) REFERENCES public.artists(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.api_keys
    ADD CONSTRAINT api_keys_user_id_foreign FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.artists
    ADD CONSTRAINT artists_quality_profile_id_foreign FOREIGN KEY (quality_profile_id) REFERENCES public.quality_profiles(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.artists
    ADD CONSTRAINT artists_root_folder_id_foreign FOREIGN KEY (root_folder_id) REFERENCES public.root_folders(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.authors
    ADD CONSTRAINT authors_quality_profile_id_foreign FOREIGN KEY (quality_profile_id) REFERENCES public.quality_profiles(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.authors
    ADD CONSTRAINT authors_root_folder_id_foreign FOREIGN KEY (root_folder_id) REFERENCES public.root_folders(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.blacklisted_releases
    ADD CONSTRAINT blacklisted_releases_album_id_foreign FOREIGN KEY (album_id) REFERENCES public.albums(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.blacklisted_releases
    ADD CONSTRAINT blacklisted_releases_book_id_foreign FOREIGN KEY (book_id) REFERENCES public.books(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.blacklisted_releases
    ADD CONSTRAINT blacklisted_releases_episode_id_foreign FOREIGN KEY (episode_id) REFERENCES public.episodes(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.blacklisted_releases
    ADD CONSTRAINT blacklisted_releases_movie_id_foreign FOREIGN KEY (movie_id) REFERENCES public.movies(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.book_files
    ADD CONSTRAINT book_files_book_id_foreign FOREIGN KEY (book_id) REFERENCES public.books(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.books
    ADD CONSTRAINT books_author_id_foreign FOREIGN KEY (author_id) REFERENCES public.authors(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.download_client_tags
    ADD CONSTRAINT download_client_tags_download_client_id_foreign FOREIGN KEY (download_client_id) REFERENCES public.download_clients(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.download_client_tags
    ADD CONSTRAINT download_client_tags_tag_id_foreign FOREIGN KEY (tag_id) REFERENCES public.tags(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_album_id_foreign FOREIGN KEY (album_id) REFERENCES public.albums(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_book_id_foreign FOREIGN KEY (book_id) REFERENCES public.books(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_download_client_id_foreign FOREIGN KEY (download_client_id) REFERENCES public.download_clients(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_episode_id_foreign FOREIGN KEY (episode_id) REFERENCES public.episodes(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_indexer_id_foreign FOREIGN KEY (indexer_id) REFERENCES public.indexers(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_movie_id_foreign FOREIGN KEY (movie_id) REFERENCES public.movies(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_release_id_foreign FOREIGN KEY (release_id) REFERENCES public.releases(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.downloads
    ADD CONSTRAINT downloads_tv_show_id_foreign FOREIGN KEY (tv_show_id) REFERENCES public.tv_shows(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.episode_files
    ADD CONSTRAINT episode_files_episode_id_foreign FOREIGN KEY (episode_id) REFERENCES public.episodes(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.episode_files
    ADD CONSTRAINT episode_files_tv_show_id_foreign FOREIGN KEY (tv_show_id) REFERENCES public.tv_shows(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.episodes
    ADD CONSTRAINT episodes_season_id_foreign FOREIGN KEY (season_id) REFERENCES public.seasons(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.episodes
    ADD CONSTRAINT episodes_tv_show_id_foreign FOREIGN KEY (tv_show_id) REFERENCES public.tv_shows(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.for_you_pools
    ADD CONSTRAINT for_you_pools_user_id_foreign FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_album_id_foreign FOREIGN KEY (album_id) REFERENCES public.albums(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_artist_id_foreign FOREIGN KEY (artist_id) REFERENCES public.artists(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_book_file_id_foreign FOREIGN KEY (book_file_id) REFERENCES public.book_files(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_book_id_foreign FOREIGN KEY (book_id) REFERENCES public.books(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_download_id_foreign FOREIGN KEY (download_id) REFERENCES public.downloads(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_episode_file_id_foreign FOREIGN KEY (episode_file_id) REFERENCES public.episode_files(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_episode_id_foreign FOREIGN KEY (episode_id) REFERENCES public.episodes(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_movie_file_id_foreign FOREIGN KEY (movie_file_id) REFERENCES public.movie_files(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_movie_id_foreign FOREIGN KEY (movie_id) REFERENCES public.movies(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_track_file_id_foreign FOREIGN KEY (track_file_id) REFERENCES public.track_files(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.history
    ADD CONSTRAINT history_tv_show_id_foreign FOREIGN KEY (tv_show_id) REFERENCES public.tv_shows(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.import_lists
    ADD CONSTRAINT import_lists_quality_profile_id_foreign FOREIGN KEY (quality_profile_id) REFERENCES public.quality_profiles(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.import_lists
    ADD CONSTRAINT import_lists_root_folder_id_foreign FOREIGN KEY (root_folder_id) REFERENCES public.root_folders(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.indexer_tags
    ADD CONSTRAINT indexer_tags_indexer_id_foreign FOREIGN KEY (indexer_id) REFERENCES public.indexers(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.indexer_tags
    ADD CONSTRAINT indexer_tags_tag_id_foreign FOREIGN KEY (tag_id) REFERENCES public.tags(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.media_tags
    ADD CONSTRAINT media_tags_tag_id_foreign FOREIGN KEY (tag_id) REFERENCES public.tags(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.media_versions
    ADD CONSTRAINT media_versions_episode_id_foreign FOREIGN KEY (episode_id) REFERENCES public.episodes(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.media_versions
    ADD CONSTRAINT media_versions_tv_show_id_foreign FOREIGN KEY (tv_show_id) REFERENCES public.tv_shows(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.movie_files
    ADD CONSTRAINT movie_files_movie_id_foreign FOREIGN KEY (movie_id) REFERENCES public.movies(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.media_versions
    ADD CONSTRAINT movie_versions_movie_id_foreign FOREIGN KEY (movie_id) REFERENCES public.movies(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.media_versions
    ADD CONSTRAINT movie_versions_profile_id_foreign FOREIGN KEY (profile_id) REFERENCES public.version_profiles(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.movies
    ADD CONSTRAINT movies_quality_profile_id_foreign FOREIGN KEY (quality_profile_id) REFERENCES public.quality_profiles(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.movies
    ADD CONSTRAINT movies_root_folder_id_foreign FOREIGN KEY (root_folder_id) REFERENCES public.root_folders(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.notification_history
    ADD CONSTRAINT notification_history_provider_id_foreign FOREIGN KEY (provider_id) REFERENCES public.notification_providers(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.password_reset_tokens
    ADD CONSTRAINT password_reset_tokens_user_id_foreign FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.quality_profile_custom_formats
    ADD CONSTRAINT quality_profile_custom_formats_custom_format_id_foreign FOREIGN KEY (custom_format_id) REFERENCES public.custom_formats(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.quality_profile_custom_formats
    ADD CONSTRAINT quality_profile_custom_formats_quality_profile_id_foreign FOREIGN KEY (quality_profile_id) REFERENCES public.quality_profiles(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.recommendation_feedback
    ADD CONSTRAINT recommendation_feedback_user_id_foreign FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.releases
    ADD CONSTRAINT releases_album_id_foreign FOREIGN KEY (album_id) REFERENCES public.albums(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.seasons
    ADD CONSTRAINT seasons_tv_show_id_foreign FOREIGN KEY (tv_show_id) REFERENCES public.tv_shows(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.track_files
    ADD CONSTRAINT track_files_album_id_foreign FOREIGN KEY (album_id) REFERENCES public.albums(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.track_files
    ADD CONSTRAINT track_files_track_id_foreign FOREIGN KEY (track_id) REFERENCES public.tracks(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.tracks
    ADD CONSTRAINT tracks_album_id_foreign FOREIGN KEY (album_id) REFERENCES public.albums(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.tracks
    ADD CONSTRAINT tracks_release_id_foreign FOREIGN KEY (release_id) REFERENCES public.releases(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.tracks
    ADD CONSTRAINT tracks_track_file_id_foreign FOREIGN KEY (track_file_id) REFERENCES public.track_files(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.tv_shows
    ADD CONSTRAINT tv_shows_quality_profile_id_foreign FOREIGN KEY (quality_profile_id) REFERENCES public.quality_profiles(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.tv_shows
    ADD CONSTRAINT tv_shows_root_folder_id_foreign FOREIGN KEY (root_folder_id) REFERENCES public.root_folders(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.unmatched_files
    ADD CONSTRAINT unmatched_files_root_folder_id_foreign FOREIGN KEY (root_folder_id) REFERENCES public.root_folders(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.user_settings
    ADD CONSTRAINT user_settings_default_quality_profile_id_foreign FOREIGN KEY (default_quality_profile_id) REFERENCES public.quality_profiles(id) ON DELETE SET NULL;
ALTER TABLE ONLY public.user_settings
    ADD CONSTRAINT user_settings_user_id_foreign FOREIGN KEY (user_id) REFERENCES public.users(id) ON DELETE CASCADE;
ALTER TABLE ONLY public.webhook_history
    ADD CONSTRAINT webhook_history_webhook_id_foreign FOREIGN KEY (webhook_id) REFERENCES public.webhooks(id) ON DELETE CASCADE;
-- One row per user and finished title. watched_at is the last time it was
-- played to the end. The generated columns let foreign keys remove rows with
-- their movie or episode, and index the lookup from a title to its viewers.
CREATE TABLE public.user_watched (
    user_id uuid NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    kind text NOT NULL,
    item_id uuid NOT NULL,
    watched_at timestamp with time zone DEFAULT now() NOT NULL,
    movie_id uuid GENERATED ALWAYS AS (CASE WHEN kind = 'movie' THEN item_id END) STORED
        REFERENCES public.movies(id) ON DELETE CASCADE,
    episode_id uuid GENERATED ALWAYS AS (CASE WHEN kind = 'episode' THEN item_id END) STORED
        REFERENCES public.episodes(id) ON DELETE CASCADE,
    CONSTRAINT user_watched_pkey PRIMARY KEY (user_id, kind, item_id),
    CONSTRAINT user_watched_kind_check CHECK (kind IN ('movie', 'episode'))
);
CREATE INDEX user_watched_movie_id_index ON public.user_watched (movie_id) WHERE movie_id IS NOT NULL;
CREATE INDEX user_watched_episode_id_index ON public.user_watched (episode_id) WHERE episode_id IS NOT NULL;
-- One row per problem someone reports. Titles are copied so a report stays
-- readable after its title leaves the library. While a report is open, the same
-- person reporting the same thing again updates it instead of adding another.
CREATE TABLE public.problem_reports (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    section text NOT NULL,
    item_id uuid NOT NULL,
    part_id uuid,
    title text NOT NULL,
    part_title text,
    reason text NOT NULL,
    note text,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    resolved_at timestamp with time zone,
    resolved_by uuid REFERENCES public.users(id) ON DELETE SET NULL,
    reply text,
    CONSTRAINT problem_reports_pkey PRIMARY KEY (id),
    CONSTRAINT problem_reports_section_check CHECK (section IN ('movies', 'tvshows', 'albums', 'artists', 'books', 'authors'))
);
CREATE UNIQUE INDEX problem_reports_open_unique ON public.problem_reports (user_id, item_id, (coalesce(part_id, item_id)), reason) WHERE resolved_at IS NULL;
CREATE INDEX problem_reports_user_id_index ON public.problem_reports (user_id, created_at);
ALTER TABLE public.webhooks ADD COLUMN IF NOT EXISTS on_problem_reported boolean DEFAULT false;
ALTER TABLE public.notification_providers ADD COLUMN IF NOT EXISTS on_problem_reported boolean DEFAULT false;
-- One pass over a library folder that already holds media. A check keeps the open
-- review, and afterwards the record that undo works from. Nothing here points at the
-- library with a foreign key: an undo looks at every title again instead.
CREATE TABLE public.folder_checks (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    root_folder_id uuid REFERENCES public.root_folders(id) ON DELETE SET NULL,
    root_name text NOT NULL,
    root_path text NOT NULL,
    media text,
    created_by uuid REFERENCES public.users(id) ON DELETE SET NULL,
    phase text DEFAULT 'scanning' NOT NULL,
    position text,
    registered integer DEFAULT 0 NOT NULL,
    skipped integer DEFAULT 0 NOT NULL,
    partial boolean DEFAULT false NOT NULL,
    error text,
    offline boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    added_at timestamp with time zone,
    undone_at timestamp with time zone,
    confirmed jsonb,
    CONSTRAINT folder_checks_pkey PRIMARY KEY (id),
    CONSTRAINT folder_checks_phase_check CHECK (phase IN ('scanning', 'matching', 'review', 'adding', 'added', 'undoing'))
);
-- One row per movie file, or per show with all its files.
CREATE TABLE public.folder_check_titles (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    check_id uuid NOT NULL REFERENCES public.folder_checks(id) ON DELETE CASCADE,
    section text NOT NULL,
    name text NOT NULL,
    year integer,
    tmdb_id text,
    looked_up boolean DEFAULT false NOT NULL,
    error text,
    clear boolean DEFAULT false NOT NULL,
    options jsonb DEFAULT '[]'::jsonb NOT NULL,
    choice jsonb,
    chosen boolean DEFAULT false NOT NULL,
    left_out boolean DEFAULT false NOT NULL,
    guide jsonb,
    library_id uuid,
    created boolean DEFAULT false NOT NULL,
    snapshot jsonb,
    CONSTRAINT folder_check_titles_pkey PRIMARY KEY (id),
    CONSTRAINT folder_check_titles_section_check CHECK (section IN ('movies', 'tvshows'))
);
CREATE INDEX folder_check_titles_check_id_index ON public.folder_check_titles (check_id);
CREATE TABLE public.folder_check_files (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    check_id uuid NOT NULL REFERENCES public.folder_checks(id) ON DELETE CASCADE,
    title_id uuid REFERENCES public.folder_check_titles(id) ON DELETE CASCADE,
    relative_path text NOT NULL,
    size_bytes bigint NOT NULL,
    modified_at timestamp with time zone,
    stamp text NOT NULL,
    inode text NOT NULL,
    problem text,
    detail text,
    season integer,
    episodes integer[] DEFAULT '{}'::integer[] NOT NULL,
    guessed boolean DEFAULT false NOT NULL,
    fixed boolean DEFAULT false NOT NULL,
    selected boolean,
    accepted text,
    state text DEFAULT 'found' NOT NULL,
    error text,
    item_id uuid,
    file_id uuid,
    was_requested boolean DEFAULT false NOT NULL,
    review_ids uuid[] DEFAULT '{}'::uuid[] NOT NULL,
    CONSTRAINT folder_check_files_pkey PRIMARY KEY (id),
    CONSTRAINT folder_check_files_path_unique UNIQUE (check_id, relative_path),
    CONSTRAINT folder_check_files_state_check CHECK (state IN ('found', 'queued', 'added', 'failed', 'undone'))
);
CREATE INDEX folder_check_files_title_id_index ON public.folder_check_files (title_id);
