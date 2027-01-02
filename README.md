# Hamster

Hamster is a self-hosted library for movies, TV, music and books. A Rust server serves the React client and API together. PostgreSQL stores the library.

## Start a new library with Docker Compose

Already running Hamster? Keep your existing credentials, volumes and mounts. Back up first and read the [upgrade guide](MIGRATION.md). Only run `--init` on a new, empty database.

For a new installation, run these commands from the repository root in Bash. Adapt the media paths in `.env` and use a non-root account that can access those folders.

```bash
umask 077
( set -C; printf 'DB_PASSWORD=%s\nPUID=%s\nPGID=%s\n' "$(openssl rand -hex 32)" "$(id -u)" "$(id -g)" > .env ) || exit 1
mkdir -p media/{movies,tv,music,books} downloads backups
docker compose pull hamster
docker compose up -d --wait postgres
read -rsp 'Administrator password (12+ characters) ' password
printf '\n'
printf '%s\n' "$password" | docker compose run --rm -T hamster --init admin@example.org
unset password
docker compose up -d --wait hamster
```

Replace the example email with yours. The default image is `ghcr.io/gitsack/hamster:latest`. For a local build set `HAMSTER_RUST_IMAGE=hamster:local` in `.env` and use `docker compose build hamster` in place of the pull command. The default port is 3333. Use `PORT=127.0.0.1:3333` in the Compose environment for local access only.

For account recovery, run `bash scripts/reset-password.sh EMAIL` with the writable container running. Resetting a password invalidates that account’s existing sessions.

1. Open [Hamster](http://127.0.0.1:3333) and sign in. Use **Settings → Media** to add a movie folder at `/media/movies`.
2. Use **Search** to add a title manually. A new installation starts with two quality profiles per media type, such as HD-1080p and Ultra-HD for movies. New titles get the first one unless you pick another. API requests without `qualityProfileId` get the same default. Leave Search empty to browse movie and TV suggestions, or use Music → Tracks for online song lookup. Library → Music → Tracks searches local files. Movie and TV lookups use `TMDB_API_KEY` or the key stored in Settings → Media → Libraries.
3. Place a finished file in `downloads/`. In **Activity → Import**, select the title and preview the copy. Confirm the destination, then open the movie to play it. For existing library files choose **Link in place**.
4. Use **Dashboard** to resume playback or reading, start the next episode of a show, or filter unwatched on-disk movies by mood and length. **Customize** arranges the rows on this device. Members can use **Search** or the header search to look up movies, TV shows, albums and books that are not in the library, and request them for an administrator to approve. When a request is answered, the dashboard says so under **Your requests** with a button to play, read or download it. Use **Watchlist** for private saves and shared requests, and **Activity** to follow transfers or review a folder import. If something is wrong with a title, choose **Report a problem** on its details, in the player or in the reader. Administrators answer under **Activity → Reports**, and members see their own reports there. Press ⌘K or Ctrl+K to jump to a title, download or setting. Administrators can configure release sources and clients, assign quality profiles and tags, test format scoring, create movie versions and manage integrations.

## Local development with existing services

Run `make dev` from the repository root with Node 24, npm and Make on Linux. Use a recent stable Rust compiler and a C linker, or Docker for the compiler. Docker builds cache dependencies under `target`. The resulting executable runs on the host. Media conversion needs FFmpeg and ffprobe on the host.

- Keep your database and download services running separately. The command expects an initialized Hamster schema. It does not initialize PostgreSQL or start Compose. Point `DB_HOST` and `DB_PORT` at the published PostgreSQL port and use the existing `DB_USER`, `DB_PASSWORD` and `DB_DATABASE`. A configured `DATABASE_URL` takes precedence.
- Settings load from the root `.env`, then the ignored `.env.local`, then exported variables. Vite listens on `HOST` and `PORT` (defaults `127.0.0.1:3333`) and proxies the API to loopback on `HAMSTER_API_PORT` (normally 3334). Set `HOST=127.0.0.1` for local access only.
- Development enables writes by default. Use `HAMSTER_WRITABLE=false make dev` to preview. Migrations, background jobs, automatic imports and notifications stay off unless explicitly enabled. Avoid concurrent workers on the same queue.
- Use `SERVICE_HOST_MAP=gluetun:localhost,jellyfin:localhost` to reach published ports without editing saved service URLs. For imports, `SERVICE_PATH_MAP=/downloads:/mnt/nas/download` translates the client path when opening files. Set `HAMSTER_DOWNLOAD_ROOT` to the client prefix (default `/downloads`) and `HAMSTER_MEDIA_ROOT` to the parent of the configured library folders (default `/media`). Use separate download and destination directories.
- Vite refreshes frontend edits. Stop both processes with Ctrl+C and run `make dev` again after changing Rust or environment settings.

## Native setup and migration checks

Use stable Rust with edition 2024 support, Node 24 for the frontend build, PostgreSQL and FFmpeg 7+ with ffprobe. The book reader and covers from comic, EPUB and PDF files also need `bsdtar` (libarchive-tools) and `pdftoppm` (poppler-utils). Use Linux for media features. Run from this directory. The binary reads exported environment variables. The Compose environment file is separate.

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
| HAMSTER_NOTIFICATIONS | false | Set to true to send configured grab, download, import and problem report events. Explicit tests can contact configured services in write mode. Push messages about a person's own requests have [their own switch](#answers-to-requests-and-push-notifications). |
| HAMSTER_RESTORE_URL | unset | Optional separate, empty PostgreSQL database for a restore drill. The database name must start with hamster_recovery_. |
| BACKUP_PATH | unset | Private directory for pg_dump archives outside web and media roots |
| ARTWORK_CACHE_PATH | $XDG_CACHE_HOME/hamster-artwork, ~/.cache/hamster-artwork or the temp directory | Posters and covers fetched once from the artwork providers. Safe to delete |
| ARTWORK_CACHE_MAX_BYTES | 1073741824 | Size limit of the artwork cache. The least recently shown images go first |
| TMDB_API_KEY | saved key | Override the TMDB key stored in Settings → Media → Libraries |
| COMICVINE_API_KEY | saved key | Override the ComicVine key stored in Settings → Media → Libraries. Needed only to search comics online |
| SECURE_COOKIES | false | Set to true behind HTTPS |

## Sign-in and local access

Writable servers keep sessions in PostgreSQL across restarts and image rebuilds. Regular browser and bearer sessions last eight hours from sign-in. Under **Account → Household access**, an administrator can let one member enroll a trusted browser for up to 30 days. Changing this policy revokes enrolled browsers. Signing out, resetting a password or deleting the account still ends access. Read-only previews keep separate, temporary sessions.

Tabs and windows of one browser share its sign-in. If someone else signs in there, a page that was left open cannot change the next person's account: Hamster saves nothing and shows who is signed in now.

Under **Settings → Users & access → Local network access**, choose a member to let local devices use Hamster without signing in. New libraries require sign-in by default. Existing 1.x local access settings apply again, including the oldest administrator when that was the saved choice. Choose **Require sign-in** to turn this off. A password session takes priority. Use the sign-in icon in the sidebar to switch accounts or manage users, access policies and API keys. When you sign out on the LAN, Hamster returns to the local account.

Only enable this on a trusted network. Hamster checks the connecting address and every forwarded client address. Loopback, private and link-local addresses qualify. **If a reverse proxy or tunnel hides the original IP, remote traffic can appear local.** Configure it to pass the real client address in `X-Forwarded-For`, `X-Real-IP` or `Forwarded`, or leave local access off.

Browsers never load artwork from TMDB, the Cover Art Archive, Open Library or the other artwork providers (Simkl, JustWatch, ComicVine, Amazon). The server fetches each image once over HTTPS, keeps it in `ARTWORK_CACHE_PATH` and serves it from there, also without internet access. Other hosts are refused, and a neutral placeholder stands in for images that cannot be fetched.

Place network deployments behind HTTPS and a rate-limiting reverse proxy. Restrict admin access to trusted operators. Administrators configure outbound HTTP destinations and integrations. Protect database copies, secrets and backups. New API keys are displayed once and accept `X-Api-Key` for catalog reads only. Legacy keys may still have broader permissions when used against 1.x servers.

## Answers to requests and push notifications

Everyone sees the answers to their own requests on the dashboard and under **My requests**: a title that is ready, a season that has its first episodes or is complete, or a decline with the administrator's reason if one was given. Reading an answer clears it on all devices of that account. A replaced or reimported file is no news. Problems with downloads stay with the administrators under **Activity**.

- An import counts as finished ten minutes after its last file, or an hour after its first. A season that arrives in one go is one answer.
- A season is only called complete when every listed episode is on disk and TMDB shows that no more will follow: the last episode is marked as the finale, the show has ended, or a later season has aired. For this, Hamster reads the guide of requested seasons that look full, about twice a day. It needs a TMDB key and `HAMSTER_JOBS=true`. Otherwise you only hear about the first episodes.

Push messages are optional and reach a phone or computer while Hamster is closed. They are off until both of these are done:

1. An administrator turns on **Settings → Integrations → Notifications → Allow push notifications** and enters a contact address, which the push services require. The server needs `HAMSTER_JOBS=true` and outgoing HTTPS to `fcm.googleapis.com`, `*.push.services.mozilla.com`, `*.push.apple.com` or `*.notify.windows.com`, depending on the browsers in use. `HAMSTER_NOTIFICATIONS` does not affect them.
2. Each person opens **Profile → Notifications on this device** and chooses **Turn on for this device**. The browser then asks for permission. **Send a test** checks the whole path.

Browsers only allow this over HTTPS with a certificate they trust, or on `localhost`. Behind a reverse proxy, pass `/sw.js` and `/manifest.webmanifest` through without a login page of its own. On iPhone and iPad (16.4 or later), first add Hamster to the Home Screen and open it from there. Without HTTPS, support or permission, everything stays visible in Hamster itself. When push fails on a device, its profile page says so, offers **Retry** and links to the answers.

Messages are encrypted for the browser that receives them. They name the title only where the person chose **Show titles**, and never contain the reason of a decline. The push service sees the server's address, the contact address and the time. A browser belongs to one account at a time: signing out, turning notifications off, changing the password or opening Hamster with another account ends its messages. A message that arrives after that only says that there is news in Hamster, and an earlier notification does not open its title for another account. A tab that was left open for the previous account cannot sign out the next one or change its notifications. It switches to the new account the next time it asks the server. If a session merely expires, messages continue until someone signs in there or the owner changes the password. Shared local access has no push. A message that a push service does not accept after three tries is dropped, and the answer waits in Hamster.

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
- Direct playback supports byte ranges. FFmpeg provides CPU transcoding, HLS on supported browsers and an MP4 fallback. The music queue stays on this device. Audiobooks and videos each remember their playback speed, and audio has a sleep timer. Chapters stored in an audiobook or video file appear in the player as a list and as marks on the seek bar. Ten seconds before an episode ends, a card offers the next one with a file and starts it unless you turn Autoplay off in this browser. While something plays, Space pauses, J and L skip ten seconds, P and N move between chapters, M mutes and F shows a video full screen. The arrow keys skip five seconds when the player has the focus or a video is open. A writable server also remembers up to 50 playback positions per account, displaying the last 30 days. After you finish an episode, Continue playing offers the next unwatched one with a file, across seasons. Each show has one card, and an unfinished episode comes first. Specials are never suggested and do not move your place in a show. When you rewatch an episode, the card still leads to the first one after it that you have not seen. A show’s details resume the same episode at the same position, and say when nothing is left to watch. **Play all** is in the three-dot menu. Use the × on a card to remove it. A show then stays away from the dashboard for that account until you watch it again. Its details still know where you were. Embedded text subtitles are converted on demand to WebVTT. Track settings filter the player menu. Original tracks are left intact. GPU encoding, bitmap captions and automatic subtitle sidecar management remain outside this build.
- [Release selection](crates/search/README.md) scores against profiles and custom formats. Manual selection requires confirmation. Settings → Automation can check approved requests in the background and optionally look for better copies of monitored videos. Each library starts in Manual. RSS search is still pending. The Rust task controls manage the download monitor. Other scheduled tasks are visible for reference.
- The monitor covers SABnzbd, NZBGet, Transmission, Deluge and qBittorrent. NZBGet cancellation is disabled. See [import safeguards](crates/imports/README.md) for directory, album and ambiguous downloads. **File links** disconnects records without erasing media. Recoverable download cleanup requires a writable download mount. The Compose default mounts downloads read-only.
- **Files** in an item sheet groups file paths, downloads and alternate video copies. The three-dot menu includes metadata refresh, tags and rename actions. Naming changes stay inside the current directory and leave sidecars untouched. Movie and TV copies use explicit jobs. Profile batches process at most ten originals. Promotion swaps database references. Verify available space and keep backups.
- Lists support manual IMDb export or CSV and a Simkl snapshot for movie and TV imports. Simkl account links use device authorization. Optional JustWatch links use an unofficial API and may fall back to TMDB. External providers depend on their credentials, service behavior and availability. HTTP notifications cover grabs, completed transfers, imports and problem reports. SMTP delivery and the complete legacy provider set are outstanding.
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

For the full suite, use a **disposable empty** database named `hamster_smoke` on loopback. The role needs CREATEDB. Set `DATABASE_URL` to that database. Install the media tools listed above and matching PostgreSQL clients for the backup and isolated restore checks.

```bash
npm --prefix tests ci
cargo build --locked -p hamster-server
openssl rand -hex 32 | target/debug/hamster-server --init ci@example.org
TEST_DATABASE_URL="$DATABASE_URL" cargo test --locked --workspace -- --include-ignored
node tests/smoke.mjs
node tests/fresh.mjs
```

[CI](.github/workflows/ci.yml) also runs the browser tests. Install Python Playwright and Chromium, then run `HAMSTER_BROWSER_TEST=1 node tests/smoke.mjs`. Set `CHROMIUM_PATH` for a system browser. The browser pass serves a slow TMDB mock on a free port; debug builds read its address from `HAMSTER_TMDB_URL` (also `HAMSTER_MUSICBRAINZ_URL`, `HAMSTER_OPENLIBRARY_URL`, `HAMSTER_MANGADEX_URL`, `HAMSTER_COMICVINE_URL`). `HAMSTER_PUSH_URL` allows one local push service, which `tests/notices.mjs` uses to decrypt the messages. Release builds ignore these. Each file in `tests/browser_checks/` is one independent check, described in `tests/browser.py`. The fresh installation test checks every API route in `tests/api-v1.txt`, password recovery, upgrades and backup restoration.
