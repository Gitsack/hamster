CREATE TABLE public.hamster_sessions (
    token_hash bytea PRIMARY KEY,
    user_id uuid NOT NULL REFERENCES public.users(id) ON DELETE CASCADE,
    password_fingerprint bytea NOT NULL,
    household_revision uuid,
    expires_at timestamptz NOT NULL
);
CREATE INDEX hamster_sessions_expiry ON public.hamster_sessions (expires_at);
