-- What a person knows about the answer to their request. The answer itself is worked
-- out from the library. asked_at ties a row to one request: asking again starts over.
-- had: files per season when they asked. read and sent: announced answers with the
-- number of files each one covered, so a reimport repeats nothing.
CREATE TABLE public.request_answers (
    request_id uuid NOT NULL REFERENCES public.recommendation_feedback(id) ON DELETE CASCADE,
    asked_at timestamp with time zone NOT NULL,
    had jsonb DEFAULT '{}'::jsonb NOT NULL,
    reason text,
    read jsonb DEFAULT '{}'::jsonb NOT NULL,
    sent jsonb DEFAULT '{}'::jsonb NOT NULL,
    CONSTRAINT request_answers_pkey PRIMARY KEY (request_id),
    CONSTRAINT request_answers_reason_check CHECK (length(reason) <= 500)
);
-- Browsers that asked for Web Push. The fingerprint works like the one of a session:
-- changing the password ends delivery to every device.
CREATE TABLE public.push_devices (
    id uuid DEFAULT gen_random_uuid() NOT NULL,
    user_id uuid NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    endpoint text NOT NULL,
    p256dh text NOT NULL,
    auth text NOT NULL,
    password_fingerprint bytea NOT NULL,
    show_titles boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT push_devices_pkey PRIMARY KEY (id),
    CONSTRAINT push_devices_endpoint_unique UNIQUE (endpoint)
);
CREATE INDEX push_devices_user_id_index ON public.push_devices (user_id);
-- The last episode of a season, set only while the provider's guide proves that the
-- season is over. guide_checked_at is when that guide was read.
ALTER TABLE public.seasons ADD COLUMN IF NOT EXISTS final_episode integer;
ALTER TABLE public.seasons ADD COLUMN IF NOT EXISTS guide_checked_at timestamp with time zone;
