-- The last episode of a season, set only while the provider's guide proves that the
-- season is over. guide_checked_at is when that guide was read.
ALTER TABLE public.seasons ADD COLUMN IF NOT EXISTS final_episode integer;
ALTER TABLE public.seasons ADD COLUMN IF NOT EXISTS guide_checked_at timestamp with time zone;
