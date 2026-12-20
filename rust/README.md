# Hamster Rust preview

Run the read-only media library alongside Hamster 1.46.0. The regular app stays on its existing port and owns migrations, background tasks and writes. The preview serves a separate React app and API on port 3334. Use a disposable database copy or a dedicated read-only role with SELECT on users, movies, movie_files, tv_shows, seasons, episodes, episode_files, downloads, artists, albums, tracks, track_files, authors, books, book_files, root_folders and quality_profiles. SQLx also sets default_transaction_read_only on each connection.

## Run locally

Use stable Rust and Node 24. From this directory, set DATABASE_URL to a migrated PostgreSQL database with an existing user. No .env file is loaded.

```sh
npm --prefix web ci
npm --prefix web run build
cargo run --locked -p hamster-server
```

Open [the preview](http://127.0.0.1:3334) and sign in with an existing Hamster email and password. For frontend development run `npm --prefix web run dev` in another terminal. Vite proxies /api to the local Rust server. UI edits need no Rust rebuild. BIND_ADDR and WEB_DIR override the server defaults of 127.0.0.1:3334 and web/dist.

For Docker, set DATABASE_URL to an address reachable from the container and use the exact same absolute movie path as the database. The example uses /media/movies. The container runs as UID 65532, so grant read access without changing media ownership.

```sh
docker build -t hamster-preview .
docker run --rm -p 127.0.0.1:3334:3334 -e DATABASE_URL \
  -v /media/movies:/media/movies:ro hamster-preview
```

## Scope

- Login validates the existing Adonis scrypt format. The server keeps bearer sessions in memory for up to eight hours. Reloading the tab loses the client token. Logout revokes it. Account removal, password changes and administrator demotion are checked on requests. Registration, password reset and shared Adonis sessions are outside this preview. Keep the port local. External deployment needs TLS and request throttling.
- Browse stored movie data, filter by availability and genre, sort, search with /, switch between posters and a list, and open details with local file metadata. The browser loads remote artwork from stored URLs. No new FFprobe inspection, cast lookup, trailer lookup, streaming offers or quality evaluation. The legacy download URL field is retained for comparison, but this server does not serve the file.
- TV shows include seasons, specials and episode availability. A season endpoint adds stored file metadata. The music section links artists, albums and tracks. Books links library titles to authors and their full cached bibliographies. Album and TV filters distinguish partial collections. Use the browser Back button to return to a filtered view. Hash links such as `#/books/<uuid>` survive a reload and require sign-in again.
- The API uses the existing /api/v1 route names. All media routes require a bearer token. A title can be accessible from its creator even if it is absent from the requested/owned library view. Data comes from PostgreSQL without fetching missing discographies or writing metadata. Artwork requiring the legacy playback server falls back to a title placeholder.
- Administrators can preview a registered movie folder. The scan stops at 100 video files, 4096 entries, 12 levels or its time budget. Results can be partial. Paths must be mounted as stored. SERVICE_PATH_MAP is not used. If TMDB_API_KEY is set and matching is explicitly selected, up to four parsed titles and years go to TMDB. No files are moved or imported.
- Playback, download clients, indexers, scheduler, settings and write operations still run in the original app. Stop the preview to return to the original app. No database rollback is necessary.

## Verification

Run `npm --prefix web test` with Node 24, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --locked --workspace`. The PostgreSQL test is skipped by default. For the full suite use an isolated local database named hamster_smoke. Set the original app's DB_* variables to that database, install the root npm dependencies, run the original Adonis migrations, then set DATABASE_URL to the same database. From rust/ run:

```sh
cargo build --locked
TEST_DATABASE_URL="$DATABASE_URL" cargo test --locked --workspace -- --include-ignored
node tests/smoke.mjs
```

The smoke test writes temporary accounts and fixtures across all four media types, starts an isolated server, checks access control and removes its fixtures. See the Rust preview workflow for a complete environment.

## Build measurements

Run `bash scripts/bench.sh stable nightly cranelift` after installing the stable and nightly toolchains and `rustup component add rustc-codegen-cranelift-preview --toolchain nightly`. The script benchmarks a temporary copy with a separate empty target directory per mode and dependencies already downloaded. It does not change checkout files.

| Linux x86-64, nine available CPUs | Clean debug | Server edit | Movie edit | Incremental movie check |
| --- | ---: | ---: | ---: | ---: |
| Stable 1.100.1 | 33.64 s | 0.93 s | 1.13 s | 0.37 s |
| Nightly 2026-12-20 | 34.29 s | 1.05 s | 1.07 s | 0.43 s |
| Same nightly with Cranelift | 30.94 s | 1.13 s | 1.18 s | 0.41 s |

Edits are medians of three small string changes. Other measurements are single runs on a shared host with varying background load. These numbers characterize this preview only. Use stable by default and repeat on developer hardware as more modules land.

After adding TV, music and books, a second stable run took 31.85 s for a clean debug build, 1.21 s for a server edit, 1.34 s for a movie edit and 0.66 s for an incremental movie check. Host load varied between runs. The difference does not establish a speedup or regression.

## Remaining migration work

1. Compare library JSON and permission behavior against Adonis on the same fixtures, including multiple versions and metadata edge cases. Keep the frontend independent of the legacy page rendering layer.
2. Compare TV, music and book responses on production-sized fixtures, including remote enrichment, cover art and stale file flags. Measure query plans, memory and incremental builds before adding writes.
3. Add range requests and playback with real media probes. Compare direct play, seeking, transcoder cancellation and cleanup with the existing server.
4. Port imports, downloads and jobs with explicit ownership per queue. Enable writes for one implementation at a time after dry-run comparisons and restore tests. Keep Adonis available for rollback until parity is established.
