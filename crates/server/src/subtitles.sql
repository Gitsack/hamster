-- Subtitles added from a provider, already checked and rewritten as WebVTT.
-- They live here instead of beside the video: media folders can be read-only,
-- originals and sidecars stay untouched, renames cannot separate them, and
-- database backups include them. The generated columns let foreign keys remove
-- rows with their file. Each row belongs to the member who added it, and only
-- they can see it.
CREATE TABLE public.downloaded_subtitles (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    kind text NOT NULL,
    file_id uuid NOT NULL,
    movie_file_id uuid GENERATED ALWAYS AS (CASE WHEN kind = 'movie' THEN file_id END) STORED
        REFERENCES public.movie_files(id) ON DELETE CASCADE,
    episode_file_id uuid GENERATED ALWAYS AS (CASE WHEN kind = 'episode' THEN file_id END) STORED
        REFERENCES public.episode_files(id) ON DELETE CASCADE,
    provider text NOT NULL,
    external_id text NOT NULL,
    language text NOT NULL,
    release text NOT NULL,
    hearing_impaired boolean NOT NULL,
    forced boolean NOT NULL,
    content text NOT NULL,
    added_by uuid NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT downloaded_subtitles_pkey PRIMARY KEY (id),
    CONSTRAINT downloaded_subtitles_file_unique UNIQUE (file_id, provider, external_id, added_by),
    CONSTRAINT downloaded_subtitles_kind_check CHECK (kind IN ('movie', 'episode'))
);
CREATE INDEX downloaded_subtitles_movie_file_id_index ON public.downloaded_subtitles (movie_file_id) WHERE movie_file_id IS NOT NULL;
CREATE INDEX downloaded_subtitles_episode_file_id_index ON public.downloaded_subtitles (episode_file_id) WHERE episode_file_id IS NOT NULL;
-- How far each user moved a track. Positive values show it later.
CREATE TABLE public.subtitle_timings (
    user_id uuid NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    kind text NOT NULL,
    file_id uuid NOT NULL,
    track text NOT NULL,
    offset_ms integer NOT NULL,
    movie_file_id uuid GENERATED ALWAYS AS (CASE WHEN kind = 'movie' THEN file_id END) STORED
        REFERENCES public.movie_files(id) ON DELETE CASCADE,
    episode_file_id uuid GENERATED ALWAYS AS (CASE WHEN kind = 'episode' THEN file_id END) STORED
        REFERENCES public.episode_files(id) ON DELETE CASCADE,
    CONSTRAINT subtitle_timings_pkey PRIMARY KEY (user_id, file_id, track),
    CONSTRAINT subtitle_timings_kind_check CHECK (kind IN ('movie', 'episode'))
);
CREATE INDEX subtitle_timings_movie_file_id_index ON public.subtitle_timings (movie_file_id) WHERE movie_file_id IS NOT NULL;
CREATE INDEX subtitle_timings_episode_file_id_index ON public.subtitle_timings (episode_file_id) WHERE episode_file_id IS NOT NULL;
