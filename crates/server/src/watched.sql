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
