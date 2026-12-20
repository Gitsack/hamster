# Hamster for Rust · alpha

A standalone Rust server, PostgreSQL and a React client. The server serves the compiled client and API together. The original Adonis application remains in the parent directory for comparison and migration tests. Start with a new database or an isolated copy of a Hamster 1.46.0 database.

## Start a new library with Docker Compose

Run these commands in `rust/` with Bash and Docker Compose. Create a private environment file once, then keep it with your deployment. The example uses a dedicated PostgreSQL volume and local folders. It enables writes on that database. The web port binds to localhost only.

```bash
umask 077
mkdir -p local/media/{movies,tv,music,books} local/downloads local/backups
( set -C; printf 'DB_SECRET=%s\nAPP_UID=%s\nAPP_GID=%s\n' "$(openssl rand -hex 32)" "$(id -u)" "$(id -g)" > .env ) || exit 1
docker compose build app
docker compose up -d --wait db
read -rsp 'Administrator password (12+ characters) ' password
printf '\n'
printf '%s\n' "$password" | docker compose run --rm -T app --init admin@example.org
unset password
docker compose up -d app
```

Replace the example email with yours. Use an unprivileged user with access to the three local folders. Initialization refuses a populated public schema. After initialization, use `docker compose up -d` to restart. Keep the same database secret.

1. Open [Hamster](http://127.0.0.1:3334) and sign in. Use **Library tools → Settings** to add a movie folder at `/media/movies`.
2. Use **Discover** to add a title manually. Provider search is optional. Movie and TV lookups use `TMDB_API_KEY`.
3. Place a finished file in `local/downloads`. In **Imports**, select the title and preview the copy. Confirm the destination, then open the movie to play it. For existing library files choose **Link in place**.
4. Use **Overview** for cross-library search, **Watchlist** for saves and requests, and **Activity** to follow downloads. Administrators can configure release sources and clients, assign quality profiles and tags, test format scoring, create movie versions and manage integrations.

## Native setup and migration checks

Use stable Rust with edition 2024 support, Node 24 for the frontend build, PostgreSQL and FFmpeg with ffprobe. Use Linux for media features. Run from this directory. The binary reads exported environment variables. The Compose environment file is separate.

```bash
npm --prefix web ci
npm --prefix web run build
cargo build --locked -p hamster-server
export DATABASE_URL='postgres://user:password@127.0.0.1:5432/hamster'
./target/debug/hamster-server
```

The native server starts **read-only**. Use an existing migrated database with a SELECT-only role and mount media read-only at the same absolute paths. For a new empty database, pipe a password to `./target/debug/hamster-server --init admin@example.org` before starting. Export the write and directory settings below to manage it. Normal startup never runs migrations. Test restores on a separate host before switching over. Keep the original media and database available for rollback. Never point two workers at one queue.

| Setting | Default | Effect |
| --- | --- | --- |
| BIND_ADDR, WEB_DIR | 127.0.0.1:3334, web/dist | HTTP address and compiled assets |
| HAMSTER_WRITABLE | false | Enable changes and manual jobs. Read-only mode also sets PostgreSQL sessions to read-only. |
| HAMSTER_MEDIA_ROOT | unset | Absolute parent of trusted library directories |
| HAMSTER_DOWNLOAD_ROOT | unset | Separate absolute path for finished downloads. Read-only access is sufficient. |
| HAMSTER_JOBS | false | Poll enabled clients for tracked transfers when writable |
| HAMSTER_AUTO_IMPORT | false | With jobs and writes enabled, import eligible existing and future single-file transfers |
| HAMSTER_NOTIFICATIONS | false | Set to true to send configured grab, download and import events. Explicit tests can contact configured services in write mode. |
| BACKUP_PATH | unset | Private directory for pg_dump archives outside web and media roots |
| TMDB_API_KEY | unset | Enable TMDB lookups |
| SECURE_COOKIES | false | Set to true behind HTTPS |

Sessions expire after eight hours or on restart. A single server holds sessions and short-lived preview tickets. Place network deployments behind HTTPS and a rate-limiting reverse proxy. Restrict admin access to trusted operators. Administrators configure outbound HTTP destinations and integrations. Protect database copies, secrets and backups. New API keys are displayed once and accept `X-Api-Key` for catalog reads only. Legacy keys may still have broader permissions when used against Adonis.

## Scope and compatibility

The Rust client uses new endpoints where workflows changed. A raw API replacement for third-party clients is still in progress. The original route audit runs against a disposable server as a guest. A protected response confirms routing only. It cannot certify matching payloads or behavior.

- Playback supports direct byte ranges and FFmpeg fallback. Progress and the music queue are browser-local. HLS, hardware configuration and subtitle management from the original application are outstanding.
- Release search and client handoff require explicit selection. Format scoring is a preview. Legacy automatic searches, upgrade rules, scheduled maintenance and full rename workflows are outstanding.
- The monitor covers SABnzbd, NZBGet, Transmission, Deluge and qBittorrent. NZBGet cancellation is disabled. See [import safeguards](crates/imports/README.md) for directory, album and ambiguous downloads. The importer keeps original files.
- Notifications use supported HTTP providers. SMTP delivery, full account linking and every legacy list source are outstanding. Test connections with disposable services first.
- See [backup and recovery](crates/system/README.md) for the offline restore procedure. Web restore and destructive media cleanup are unavailable.

## Development and checks

Run `npm --prefix web run dev` with the server running for Vite hot reload. Client changes don't invoke Cargo. The workspace separates domains into small crates. Debug builds use line tables and incremental compilation, with optimized scrypt and Salsa20. Run `bash scripts/bench.sh stable` with a warm registry to measure isolated clean builds and real incremental edits. Optional nightly and Cranelift comparisons use `bash scripts/bench.sh stable nightly cranelift` after installing the corresponding toolchains and backend.

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
npm --prefix web test
npm --prefix web run build
```

For PostgreSQL tests use only a disposable local database named `hamster_smoke`. Follow [the workflow](../.github/workflows/rust-preview.yml) to install the parent application's test dependencies, apply migrations, export DATABASE_URL and TEST_DATABASE_URL and build the server. The fresh test creates and drops a separate random database and needs CREATEDB. Use `SHOW_ROUTE_GAPS=1 node tests/fresh.mjs` to print missing method/path pairs. The schema snapshot comes from `scripts/schema.py`, run with pg_dump configured for an empty, freshly migrated test installation.
