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
