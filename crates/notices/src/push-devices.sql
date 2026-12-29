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
