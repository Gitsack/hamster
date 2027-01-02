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
