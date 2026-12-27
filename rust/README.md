# Hamster for Rust · alpha

A standalone Rust server, PostgreSQL and a React client. The server serves the compiled client and API together. The original Adonis application remains in the parent directory for comparison and migration tests. Start with a new database or an isolated copy of a Hamster 1.46.0 database.

Already running Hamster? Follow the [Compose migration guide](MIGRATION.md) for a read-only preview, switch and rollback. The image recognizes the original Compose environment. The defaults below describe native execution.

## Local development with existing services

Run `make dev` from the repository root with Node 24, npm and Make on Linux. Use a recent stable Rust compiler and a C linker, or Docker for the compiler. Docker builds cache dependencies under `rust/target`. The resulting executable runs on the host. Media conversion needs FFmpeg and ffprobe on the host.

- Keep your database and download services running separately. The command expects an initialized Hamster schema. It does not initialize PostgreSQL or start Compose. Point `DB_HOST` and `DB_PORT` at the published PostgreSQL port and use the existing `DB_USER`, `DB_PASSWORD` and `DB_DATABASE`. A configured `DATABASE_URL` takes precedence.
- Settings load from the root `.env`, then the ignored `.env.local`, then exported variables. Vite listens on `HOST` and `PORT` (defaults `127.0.0.1:3333`) and proxies the API to loopback on `HAMSTER_API_PORT` (normally 3334). Set `HOST=127.0.0.1` for local access only.
- Development enables writes by default. Use `HAMSTER_WRITABLE=false make dev` to preview. Migrations, background jobs, automatic imports and notifications stay off unless explicitly enabled. Avoid concurrent workers on the same queue.
- Use `SERVICE_HOST_MAP=gluetun:localhost,jellyfin:localhost` to reach published ports without editing saved service URLs. For imports, `SERVICE_PATH_MAP=/downloads:/mnt/nas/download` translates the client path when opening files. Set `HAMSTER_DOWNLOAD_ROOT` to the client prefix (default `/downloads`) and `HAMSTER_MEDIA_ROOT` to the parent of the configured library folders (default `/media`). Use separate download and destination directories.
- Vite refreshes frontend edits. Stop both processes with Ctrl+C and run `make dev` again after changing Rust or environment settings. Server restarts expire sessions.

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

1. Open [Hamster](http://127.0.0.1:3334) and sign in. Use **Settings → Media** to add a movie folder at `/media/movies`.
2. Use **Search** to add a title manually. Leave Search empty to browse movie and TV suggestions, or use Music → Tracks for online song lookup. Library → Music → Tracks searches local files. Movie and TV lookups use `TMDB_API_KEY` or the key stored in Settings → Media → Libraries.
3. Place a finished file in `local/downloads`. In **Imports**, select the title and preview the copy. Confirm the destination, then open the movie to play it. For existing library files choose **Link in place**.
4. Use **Dashboard** to resume playback or filter on-disk movies by mood and length. **Customize** arranges the rows on this device. Use **Watchlist** for private saves and shared requests, and **Activity** to follow transfers or review a folder import. Press ⌘K or Ctrl+K to jump to a title, download or setting. Administrators can configure release sources and clients, assign quality profiles and tags, test format scoring, create movie versions and manage integrations.

## Native setup and migration checks

Use stable Rust with edition 2024 support, Node 24 for the frontend build, PostgreSQL and FFmpeg 7+ with ffprobe. Covers from comic, EPUB and PDF files also need `bsdtar` (libarchive-tools) and `pdftoppm` (poppler-utils). Use Linux for media features. Run from this directory. The binary reads exported environment variables. The Compose environment file is separate.

```bash
npm --prefix web ci
npm --prefix web run build
cargo build --locked -p hamster-server
export DATABASE_URL='postgres://user:password@127.0.0.1:5432/hamster'
./target/debug/hamster-server
```

The native server starts **read-only**. Use an existing migrated database with a SELECT-only role and mount media read-only at the same absolute paths. For a new empty database, pipe a password to `./target/debug/hamster-server --init admin@example.org` before starting. Export the write and directory settings below to manage it. Startup checks the schema. Set both `HAMSTER_MIGRATE=true` and `HAMSTER_WRITABLE=true` to apply supported upgrades. Test restores on a separate host before switching over. Keep the original media and database available for rollback. Never point two workers at one queue.

| Setting | Default | Effect |
| --- | --- | --- |
| BIND_ADDR, WEB_DIR | 127.0.0.1:3334, web/dist | HTTP address and compiled assets |
| HAMSTER_WRITABLE | false | Enable changes and manual jobs. Read-only mode also sets PostgreSQL sessions to read-only. |
| HAMSTER_MEDIA_ROOT | unset | Absolute parent of trusted library directories |
| HAMSTER_DOWNLOAD_ROOT | unset | Separate absolute path for finished downloads. Read-only access is sufficient. |
| HAMSTER_JOBS | false | Poll enabled clients when writable. Also run explicitly enabled search rules and TV follows |
| HAMSTER_AUTO_IMPORT | false | With jobs and writes enabled, import eligible existing and future single-file transfers |
| HAMSTER_NOTIFICATIONS | false | Set to true to send configured grab, download and import events. Explicit tests can contact configured services in write mode. |
| HAMSTER_RESTORE_URL | unset | Optional separate, empty PostgreSQL database for a restore drill. The database name must start with hamster_recovery_. |
| BACKUP_PATH | unset | Private directory for pg_dump archives outside web and media roots |
| TMDB_API_KEY | saved key | Override the TMDB key stored in Settings → Media → Libraries |
| COMICVINE_API_KEY | saved key | Override the ComicVine key stored in Settings → Media → Libraries. Needed only to search comics online |
| SECURE_COOKIES | false | Set to true behind HTTPS |

Standard sessions expire after eight hours or on restart. In Account, an administrator can enable household enrollment for one non-administrator. That member can sign in and enroll a trusted browser for up to 30 days. Changing the policy, signing out or restarting invalidates enrollment. No IP-based automatic sign-in is enabled. A single server holds sessions and short-lived preview tickets. Place network deployments behind HTTPS and a rate-limiting reverse proxy. Restrict admin access to trusted operators. Administrators configure outbound HTTP destinations and integrations. Protect database copies, secrets and backups. New API keys are displayed once and accept `X-Api-Key` for catalog reads only. Legacy keys may still have broader permissions when used against Adonis.

## Library on a NAS

Hamster stays usable while a network share is away. Each folder is checked separately, and a call that does not return within 15 seconds marks the folder as not responding. Playback then stops with a message and further requests fail at once until the stalled call returns. The limit leaves time for sleeping disks to spin up. Imports into the folder are refused and automatic imports retry, so finished downloads stay in the download folder. **System → Health** and the dashboard show the affected folders.

An empty folder counts as not mounted when Hamster has files registered in it. This keeps imports from filling the local disk behind a missing mount. If you emptied a folder on purpose, remove the old file links in Hamster or put any visible file in the folder. A new library folder without registered files is accepted while empty, so check its mount before the first import.

Hamster cannot cancel a system call that is stuck in the kernel. An NFS mount with the default `hard` option blocks until the NAS returns and can also hold up a shutdown of the host. For a library, consider a soft mount that is attached on first access. Example lines for `/etc/fstab`, one per folder:

```
nas:/volume1/movies /mnt/nas/movies nfs soft,timeo=100,retrans=3,_netdev,nofail,noauto,x-systemd.automount,x-systemd.mount-timeout=10,x-systemd.idle-timeout=300 0 0
```

Mount the local parent folder into the container instead of the individual shares, in place of the separate `/media/...` volumes. With `rslave`, shares that are mounted later also appear in the running container:

```yaml
volumes:
  - /mnt/nas:/media:rslave
```

Name the folders `movies`, `tv`, `music` and `books` to keep the existing library paths. With `soft`, a write can fail when the NAS disappears. The importer copies to a hidden `.part` file and only publishes it after a complete copy.

## Scope and compatibility

The Rust client uses new endpoints where workflows changed. Existing integrations should test their requests against a disposable copy. The original create routes accept supported catalog inputs. Search-on-add flags do not dispatch a release. Existing and new library requests can qualify for background searches when an administrator enables automation. Album creation does not dispatch individual songs. Removing a file keeps it on disk unless an administrator explicitly confirms permanent deletion. See [the API differences](COMPATIBILITY.md) before migrating. A raw API replacement for third-party clients is still in progress. The original route audit runs against a disposable server as a guest. A protected response confirms routing only. It cannot certify matching payloads or behavior.

- [Anime, audiobooks, comics, manga, magazines and music videos](crates/editions/README.md) share the TV, book and movie libraries.
- Direct playback supports byte ranges. FFmpeg provides CPU transcoding, HLS on supported browsers and an MP4 fallback. The music queue stays on this device. A writable server also remembers up to 50 playback positions per account, displaying the last 30 days. Use the × on a Continue playing card to remove that position. Embedded text subtitles are converted on demand to WebVTT. Track settings filter the player menu. Original tracks are left intact. GPU encoding, bitmap captions and automatic subtitle sidecar management remain outside this build.
- [Release selection](crates/search/README.md) scores against profiles and custom formats. Manual selection requires confirmation. Settings → Automation can check approved requests in the background and optionally look for better copies of monitored videos. Each library starts in Manual. Legacy RSS searches and the full Adonis scheduler remain outstanding. The Rust task controls manage the download monitor. Other scheduled tasks are visible for reference.
- The monitor covers SABnzbd, NZBGet, Transmission, Deluge and qBittorrent. NZBGet cancellation is disabled. See [import safeguards](crates/imports/README.md) for directory, album and ambiguous downloads. **File links** disconnects records without erasing media. Recoverable download cleanup requires a writable download mount. The Compose default mounts downloads read-only.
- **Files** in an item sheet groups file paths, downloads and alternate video copies. The three-dot menu includes metadata refresh, tags and rename actions. Naming changes stay inside the current directory and leave sidecars untouched. Movie and TV copies use explicit jobs. Profile batches process at most ten originals. Promotion swaps database references. Verify available space and keep backups.
- Lists support manual IMDb export or CSV and a Simkl snapshot for movie and TV imports. Simkl account links use device authorization. Optional JustWatch links use an unofficial API and may fall back to TMDB. External providers depend on their credentials, service behavior and availability. HTTP notifications cover grabs, completed transfers and imports. SMTP delivery and the complete legacy provider set are outstanding.
- See [backup and recovery](crates/system/README.md). Restore copy targets a separate empty database. It leaves the running library in place.

## Development and checks

Run `npm --prefix web run dev` with the server running for Vite hot reload. Client changes don't invoke Cargo. The workspace separates domains into small crates. Debug builds use line tables and incremental compilation, with optimized scrypt and Salsa20. Run `bash scripts/bench.sh stable` with a warm registry to measure isolated clean builds and real incremental edits. Optional nightly and Cranelift comparisons use `bash scripts/bench.sh stable nightly cranelift` after installing the corresponding toolchains and backend.

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
npm --prefix web test
npm --prefix web run build
```

For PostgreSQL tests use only a disposable local database named `hamster_smoke`. Follow [the workflow](../.github/workflows/rust-preview.yml) to install the parent application's test dependencies, apply migrations, export DATABASE_URL and TEST_DATABASE_URL and build the server. The fresh test creates and drops a separate random database and needs CREATEDB. The fresh test checks all 314 original API declarations and fails on unmatched methods or paths. It also checks a backup and isolated restore, so provide matching pg_dump and pg_restore binaries. For Chromium coverage, install Playwright for Python with Chromium and run `HAMSTER_BROWSER_TEST=1 node tests/smoke.mjs` after building the client. CHROMIUM_PATH can point to an existing Chromium executable. The schema snapshot comes from `scripts/schema.py`, run with pg_dump configured for an empty, freshly migrated test installation.

## Build measurements

One Linux run on a shared nine-vCPU workspace used Cargo 1.100.1, a warm registry, a fresh target directory and the debug profile. The clean server build took 55.85 seconds. Server edits took 4.19, 1.98 and 1.56 seconds. A change to the movie crate took 1.56, 1.91 and 1.82 seconds. An initial check took 18.82 seconds and an incremental check took 0.50 seconds. Other work ran concurrently. These numbers exclude downloads, the web build, release optimization and Docker image creation.
