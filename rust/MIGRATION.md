# Switch an existing Hamster installation

Use the original Hamster 1.46.0 Compose directory, project name, PostgreSQL 16 volume and .env. Keep a separate backup of your database, configuration and media. Use a recent Docker Compose v2 with support for `!reset` and `--wait`. The scripts assume the repository's service names and paths. Review [behavior differences](COMPATIBILITY.md) and [feature limitations](README.md#scope-and-compatibility) before switching. Test custom integrations on an isolated copy.

## Try it first

From the repository root on the Docker host with the original service running, check out the rust-rewrite branch and run

```bash
bash rust/scripts/switch.sh preview
```

Open [the preview](http://127.0.0.1:3334) on that host or use an SSH tunnel. Sign in with an existing account and check the library and playback. Rust sessions are separate. There is no library reimport. The preview mounts the four media directories and downloads read-only, omits backups and disables writes, migrations, monitoring, imports and notifications. It uses the original database credentials with read-only PostgreSQL sessions. Use a separate SELECT-only role or isolated copy for stronger isolation.

The default image is `ghcr.io/gitsack/hamster:rust-alpha` for linux/amd64. Use `HAMSTER_RUST_IMAGE` to specify a published commit tag. If the registry is unavailable, build from the checkout instead with `HAMSTER_LOCAL_BUILD=1 bash rust/scripts/switch.sh preview`. To finish without switching, run `bash rust/scripts/switch.sh stop-preview`.

## Switch and roll back

Pause external automation and wait for active transfers and jobs to finish. Leave the verified preview running. Allow disk space for a full database dump.

```bash
bash rust/scripts/switch.sh switch
```

The script pins both running images locally, checks the database, removes the preview and stops only the original app. It streams a private PostgreSQL archive to `.hamster-switch/database.dump` and reads it through pg_restore before starting the tested image on the original port. This checks readability. Practice a full restore on a separate database. A failed backup or unhealthy replacement triggers an attempt to restart the saved image. Protect the switch directory and keep both local tags until rollback is no longer needed.

For subsequent Compose operations include the overrides to keep using the pinned Rust image. A plain base-file recreation would return to the original build.

```bash
docker compose -f docker-compose.yml -f docker-compose.rust.yml -f .hamster-switch/pin.yml up -d --no-build --pull never --no-deps hamster
```

To return to the previous image, run

```bash
bash rust/scripts/switch.sh rollback
```

This archives the switch directory with a timestamp. It retains all database and file changes. Review any writes separately. Never remove the PostgreSQL volume or run both apps as writers.

## Custom Compose installations

For a pull-only service on the current schema, back up first and change the hamster image to `ghcr.io/gitsack/hamster:rust-alpha`. Preserve the existing ports, mounts, network and environment, then run `docker compose pull hamster` and `docker compose up -d --no-deps --no-build --wait hamster`. Preserve the previous tag or digest for reversal. Adapt the preview override if you use different paths or networks.

- The image listens on HOST and PORT (0.0.0.0 and 3333). It includes curl for the existing /health probe. PUID and PGID default to 1000. An explicit non-root Docker user takes priority. The entrypoint can adjust the /backups directory owner. It never changes ownership of media or downloads.
- DB_HOST, DB_PORT, DB_USER, DB_PASSWORD and DB_DATABASE work for both the app and backups. With DB_HOST and no DATABASE_URL, the image defaults to writes, supported migrations and download monitoring. DATABASE_URL takes precedence and requires explicit write and worker settings. Set HAMSTER_WRITABLE=false for preview. Keep APP_KEY for rollback. Existing browser sessions require a fresh sign-in.
- HAMSTER_AUTO_IMPORT and HAMSTER_NOTIFICATIONS default to false. Enable them only after reviewing their scope. Set SECURE_COOKIES=true behind HTTPS. Check TMDB_API_KEY and any custom mounts outside /media and /downloads.
- Run the image with `--check` for a read-only schema check. All 65 Hamster 1.46.0 migrations require no changes. The final four can be applied transactionally on writable startup or explicitly via `--migrate` with HAMSTER_WRITABLE=true. The preview and switch script require the fully migrated schema. Upgrade older installations with the original 1.46.0 image first. Duplicate active transfers cause the upgrade to stop for review. Unknown or incomplete histories are rejected. Never use `--init` on an existing library.
