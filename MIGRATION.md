# Switch an existing Hamster installation

Use the original Hamster 1.46.0 Compose directory, project name, PostgreSQL 16 volume and .env. Keep a separate backup of your database, configuration and media. Use a recent Docker Compose v2 with support for `!reset` and `--wait`. The scripts assume the repository's service names and paths. Review [behavior differences](COMPATIBILITY.md) and [feature limitations](README.md#scope-and-compatibility) before switching. Test custom integrations on an isolated copy.

## Existing installations

**Review local access before upgrading.** An enabled 1.x `localAccess` setting resumes password-free access on the LAN, including the oldest administrator if no member was selected. Check that any proxy forwards the actual client IP. Choose **Require sign-in** under **Settings → Users & access → Local network access** to disable it.

Writable servers now need the `hamster_sessions`, `user_watched`, `problem_reports`, `request_answers` and `push_devices` tables, and the new columns `final_episode` and `guide_checked_at` on `seasons`. Startup checks each request notice table and column by itself and names what is missing. The migration adds only that and keeps existing rows. Both Compose configurations apply these additive migrations by default. If automatic migrations are off, back up first and run `hamster-server --migrate` with `HAMSTER_WRITABLE=true` before starting the new writer. Previous in-memory sessions cannot be imported. After the first sign-in, sessions survive rebuilds against the same database until expiry or revocation. Requests that were already answered before the upgrade are treated as known, so nobody is greeted by old notices. Dismissed requests that a browser remembered are no longer used.

Keep the same PostgreSQL volume and project name. Set `DB_PASSWORD` explicitly to the current password in `.env`. Do not generate a new one for an existing volume. Back up the database before enabling writes. Rust reads the existing accounts, password hashes and migration history. New installations use a native schema version and require a current image.

The root Compose file uses `ghcr.io/gitsack/hamster:latest`. Set `HAMSTER_RUST_IMAGE` to pin an exact release. Installations created with the separate PostgreSQL 17 stack should continue using `rust/compose.yml` from its existing directory with its existing environment and data. Its source build now uses the repository root.

For an earlier schema, run `docker compose run --rm -T hamster --migrate` with writes enabled after stopping the previous writer and making a backup. This changes your database. Try it on a copy first. A preview needs a current schema.

## Try it first

From the repository root on the Docker host with the original service running, run

```bash
bash scripts/switch.sh preview
```

Open [the preview](http://127.0.0.1:3334) on that host or use an SSH tunnel. Sign in with an existing account and check the library and playback. Rust sessions are separate. There is no library reimport. The preview mounts the four media directories and downloads read-only, omits backups and disables writes, migrations, monitoring, imports and notifications. It uses the original database credentials with read-only PostgreSQL sessions. Use a separate SELECT-only role or isolated copy for stronger isolation.

The default image is `ghcr.io/gitsack/hamster:latest` for linux/amd64. Use `HAMSTER_RUST_IMAGE` to specify a published version tag. If the registry is unavailable, build from the checkout instead with `HAMSTER_LOCAL_BUILD=1 bash scripts/switch.sh preview`. To finish without switching, run `bash scripts/switch.sh stop-preview`.

## Docker Desktop, docker run or another Compose project

If Hamster is running but Compose cannot find the service, select the container by name or ID. Use the same Docker context that shows the running application.

```bash
docker ps --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}'
bash scripts/switch.sh preview hamster
# When finished
bash scripts/switch.sh stop-preview hamster
```

Replace `hamster` with the application container name. This preview uses the original container's DB_* settings and network. It shares only /media and /downloads mounts and their subdirectories, read-only. For multiple networks set HAMSTER_PREVIEW_NETWORK to the one hosting PostgreSQL. Host networking and custom media paths require a custom setup. If you use a remote Docker context, port 3334 is on the Docker host's loopback interface.

This preview stays separate from the automated switch. For a different stack, update the image in the original deployment after backup and review. For the standard stack started with a custom project name, run the ordinary preview and switch with the same COMPOSE_PROJECT_NAME and original .env.

## Preview from a phone

The default preview is accessible only on the Docker host. For another device on a trusted LAN, use the Docker host's private IPv4 address. With an explicit container name, stop the previous preview first if it is running.

```bash
bash scripts/switch.sh stop-preview hamster
HAMSTER_PREVIEW_HOST=192.168.20.18 bash scripts/switch.sh preview hamster
```

Open http://192.168.20.18:3334/ using the actual host address. For the standard Compose preview omit the trailing container name on both commands. This exposes HTTP to devices that can reach that interface. Keep port 3334 off the public internet and use HTTPS or a tunnel on untrusted networks.

## Switch and roll back

Pause external automation and wait for active transfers and jobs to finish. Leave the verified preview running. Allow disk space for a full database dump.

```bash
bash scripts/switch.sh switch
```

The script pins both running images locally, checks the database, removes the preview and stops only the original app. It streams a private PostgreSQL archive to `.hamster-switch/database.dump` and reads it through pg_restore before starting the tested image on the original port. This checks readability. Practice a full restore on a separate database. A failed backup or unhealthy replacement triggers an attempt to restart the saved image. Protect the switch directory and keep both local tags until rollback is no longer needed.

For subsequent Compose operations include the overrides to keep using the pinned Rust image. A plain base-file recreation uses the configured default image.

```bash
docker compose -f docker-compose.yml -f docker-compose.rust.yml -f .hamster-switch/pin.yml up -d --no-build --pull never --no-deps hamster
```

To return to the previous image, run

```bash
bash scripts/switch.sh rollback
```

This archives the switch directory with a timestamp. It retains all database and file changes. Review any writes separately. Never remove the PostgreSQL volume or run both apps as writers.

## Custom Compose installations

For a pull-only service on the current schema, back up first and change the hamster image to `ghcr.io/gitsack/hamster:latest`. Preserve the existing ports, mounts, network and environment, then run `docker compose pull hamster` and `docker compose up -d --no-deps --no-build --wait hamster`. Preserve the previous tag or digest for reversal. Adapt the preview override if you use different paths or networks.

- The image listens on HOST and PORT (0.0.0.0 and 3333). It includes curl for the existing /health probe. PUID and PGID default to 1000. An explicit non-root Docker user takes priority. The entrypoint can adjust the /backups directory owner. It never changes ownership of media or downloads.
- DB_HOST, DB_PORT, DB_USER, DB_PASSWORD and DB_DATABASE work for both the app and backups. With DB_HOST and no DATABASE_URL, the image defaults to writes, supported migrations and download monitoring. DATABASE_URL takes precedence and requires explicit write and worker settings. Set HAMSTER_WRITABLE=false for preview. Keep the previous Compose configuration and secrets separately for a 1.x rollback. Existing browser sessions require a fresh sign-in.
- HAMSTER_AUTO_IMPORT and HAMSTER_NOTIFICATIONS default to false. Enable them only after reviewing their scope. Set SECURE_COOKIES=true behind HTTPS. Check TMDB_API_KEY and any custom mounts outside /media and /downloads.
- Run the image with `--check` for a read-only schema check. The server can apply the five supported upgrades after migration 61 transactionally. A 1.46.0 database at migration 65 still needs the media formats migration. Use the original 1.46.0 image first for earlier databases. Duplicate active transfers stop the upgrade for review. Unknown or incomplete histories are rejected. Never use `--init` on an existing library.
