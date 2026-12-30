-- Paths inside nested library folders can be longer than 255 characters. PostgreSQL
-- changes only the column type here: no table is rewritten and stored paths stay as they are.
ALTER TABLE public.movie_files ALTER COLUMN relative_path TYPE text;
ALTER TABLE public.episode_files ALTER COLUMN relative_path TYPE text;
ALTER TABLE public.book_files ALTER COLUMN relative_path TYPE text;
ALTER TABLE public.media_versions ALTER COLUMN relative_path TYPE text;
