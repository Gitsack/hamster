-- For test databases of earlier drafts of "Add a folder" (PR 212). Stop Hamster and make a
-- backup first. Drops nothing and can be run again. See docs/upgrade-draft-folder-checks.md.
\set ON_ERROR_STOP on
BEGIN;
SET LOCAL lock_timeout = '5s';
DO $$
DECLARE stopped integer;
BEGIN
    IF to_regclass('public.folder_checks') IS NULL THEN
        RAISE NOTICE 'No folder checks in this database. Nothing to do.';
        RETURN;
    END IF;
    -- A running Hamster could go on with an undo while this decides about it.
    IF EXISTS (SELECT FROM pg_stat_activity WHERE datname = current_database()
               AND pid <> pg_backend_pid() AND backend_type = 'client backend') THEN
        RAISE EXCEPTION 'Something is still connected to this database. Stop Hamster first. Nothing was changed.';
    END IF;
    ALTER TABLE public.folder_checks
        ADD COLUMN IF NOT EXISTS offline boolean DEFAULT false NOT NULL,
        ADD COLUMN IF NOT EXISTS confirmed jsonb;
    -- Nobody saved which titles these undos were confirmed for. What they undid stays undone,
    -- the rest stays added until someone looks at a new summary and confirms it.
    UPDATE public.folder_checks SET phase = 'added', error = NULL, offline = false
        WHERE phase = 'undoing' AND confirmed->'titles' IS NULL;
    GET DIAGNOSTICS stopped = ROW_COUNT;
    RAISE NOTICE 'Ready. Interrupted undos that need a new confirmation: %', stopped;
END $$;
COMMIT;
