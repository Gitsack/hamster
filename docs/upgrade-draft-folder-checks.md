# Upgrade a test database from a draft of "Add a folder"

Only for databases that ran a test build of [PR 212](https://github.com/Gitsack/hamster/pull/212) from before commit `4b64f9fd`. Released versions never had these tables and do not need this.

Nothing is dropped. Checks and undo history stay. Without the upgrade, a newer build says that the database needs it and neither adds nor undoes anything. The build of `4b64f9fd` itself does not check this yet: there, **Continue** on an old interrupted undo can take back titles that were to stay. Do not use that build on such a database.

## Steps

Run these in the Compose directory of the test installation, with [`upgrade-draft-folder-checks.sql`](../scripts/upgrade-draft-folder-checks.sql) beside it. Replace `hamster` after `-U` and `-d` if you set `DB_USER` or `DB_DATABASE`.

1. Stop Hamster. The database keeps running.

   ```bash
   docker compose stop hamster
   ```

2. Make a backup and check that it is not empty.

   ```bash
   docker compose exec -T postgres pg_dump -U hamster -d hamster -Fc > before-upgrade.dump
   ls -l before-upgrade.dump
   ```

3. Upgrade.

   ```bash
   docker compose exec -T postgres psql -U hamster -d hamster < upgrade-draft-folder-checks.sql
   ```

   It prints `Ready. Interrupted undos that need a new confirmation: N` and ends with `COMMIT`. Notices that a column "already exists, skipping" are normal. If it reports an error, nothing was changed. If something is still connected, close it and run the step again.

4. Start the newer build as usual.

## Interrupted undo

Older drafts did not save which titles an undo was confirmed for, so nobody guesses.

- What was already undone stays undone.
- Everything else stays in the library, and the check shows as added again.
- To finish, open it under **Activity → Import → Library folders → Add a folder → Earlier checks**, select **Undo…**, read the new summary and confirm it. A title that was in use then, but is not now, is listed for removal this time.

An undo that was confirmed on a newer build is saved with its titles. The script leaves it alone, and **Continue** finishes it.

## Good to know

- Running the script again is safe and changes nothing more.
- Run it again after restoring a backup from an older draft.
- Do not go back to an older draft afterwards. Restore the backup instead.
- If **Continue** already took back too much, the media files are still there. Check the folder again to add them.
