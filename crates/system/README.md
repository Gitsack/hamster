# System administration

The public health endpoint checks PostgreSQL with a three-second timeout. The System panel also checks that the server can open configured media directories. It never writes to those directories. Its storage check has a four-second deadline.

The Rust download monitor runs when both `HAMSTER_WRITABLE=1` and `HAMSTER_JOBS=1` are set. Only enable one monitor for a database. Stop legacy polling before taking over a queue. The monitor polls enabled clients with tracked transfers every 30 seconds after each run. Administrators may pause polling until the process restarts, resume it or run a manual refresh. The 1.x task list is for reference only. Completed transfers enter the importing queue for review.

## Database archives

1. Set `BACKUP_PATH` to an existing absolute directory outside the web, media and download roots. Give only the service user and backup operators access. Keep the directory on persistent storage.
2. Install a compatible PostgreSQL client on the server. Match both `pg_dump` and `pg_restore` to the server major version. The Docker image includes PostgreSQL 16 and 17 clients. The database role must be able to read all application tables. Use the Compose `DB_*` settings or provide an explicit host, user and database in `DATABASE_URL`. Passwords with reserved characters should be URL-encoded.
3. In writable mode open **Server → System → Create backup**. Only one backup can run at a time per process. Downloads serve only the Rust server's custom-format archives. Media files and environment configuration are separate. Manual archives remain until an operator removes them.
4. Protect the archives as credentials. Store an encrypted copy separately. Test restores before relying on a backup.

## Cleared reading positions

Clearing the place in an EPUB deletes the place. The account keeps the ID of the file and the time of the clearing, so that a save delayed on another device does not restore it. No other member or administrator sees this in Hamster. It is removed:

- by the next saved playback or reading position of that account after 30 days, or after the file left the library. An account that is no longer used keeps it until then.
- with the account.

Database archives contain these entries like the rest of the account, and keep them until the archive is deleted. Whoever can open an archive can match the ID to a title. Delete archives you no longer need. Restoring an archive also restores the reading positions of its time, and forgets later clearings.

## Offline restore drill

Use a trusted archive on an isolated PostgreSQL instance disconnected from the running app. The example uses a fresh database and the operator's configured PostgreSQL connection. Verify the destination host first and use a database name that does not exist. Stop on any error.

```sh
set -eu
archive=./hamster-REPLACE-WITH-UUID.dump
pg_restore --list "$archive"
createdb --template=template0 hamster_restore_test
pg_restore --exit-on-error --single-transaction --no-owner --no-acl \
  --dbname=hamster_restore_test "$archive"
psql --dbname=hamster_restore_test --command='SELECT count(*) FROM users'
```

Check table counts and application behavior with a separate read-only server. Do not start background jobs or connect external services during verification. The Rust API deliberately provides no restore, arbitrary path or deletion endpoint.

## Restore a copy from the web app

Set HAMSTER_RESTORE_URL to a **separate, empty** PostgreSQL database named with the prefix `hamster_recovery_`. Use a restricted database role with privileges for that database only. Install pg_restore compatible with the archive. Keep the backup path private and use only trusted archives created by your server. Restoring SQL archives runs code with the recovery role's database privileges.

Open **System → Database backups → Restore copy** and confirm the archive. Hamster checks for an empty public schema and invokes pg_restore in a single transaction. A successful restore leaves the server connected to its original database. Inspect the recovery copy before any manual switchover. **Delete archive** permanently removes the selected dump after confirmation.
