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
