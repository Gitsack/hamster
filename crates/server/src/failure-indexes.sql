-- Activity counts classify every failed download by looking up its library files.
CREATE INDEX IF NOT EXISTS book_files_book_id_index ON public.book_files USING btree (book_id);
CREATE INDEX IF NOT EXISTS episode_files_episode_id_index ON public.episode_files USING btree (episode_id);
CREATE INDEX IF NOT EXISTS track_files_track_id_index ON public.track_files USING btree (track_id);
