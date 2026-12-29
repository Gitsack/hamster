# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What is Hamster?

Hamster is a self-hosted media management application for organizing and streaming music, movies, TV shows and books. Anime, audiobooks, comics, manga, magazines and music videos live inside those libraries. Sports, games and software are out of scope.

## Common Commands

```bash
make dev                              # Rust server + Vite with HMR, uses the root .env

# Web client
npm --prefix web test
npm --prefix web run build       # web/dist, served by the server
npm --prefix tests ci

# Server
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
TEST_DATABASE_URL="$DATABASE_URL" cargo test --workspace -- --include-ignored

# End to end. Needs a debug build, FFmpeg, bsdtar and pdftoppm
node tests/smoke.mjs
node tests/fresh.mjs
```

### Running tests locally

Use `npm test` from the repository root. It needs only Docker:

```bash
npm test                      # web unit tests + cargo tests incl. PostgreSQL ones (~12 s warm)
npm test -- --full            # what CI runs: + fmt, clippy, smoke with browser, fresh (~75 s warm)
npm test -- smoke fresh       # named suites: lint web rust smoke fresh
```

When `cargo`, `cc`, FFmpeg, `bsdtar`, `pdftoppm`, `openssl` and (for smoke) Python Playwright are all on the host, it runs natively. Otherwise it runs inside `tests/toolchain.Dockerfile`, a Debian trixie image with all of them, built once per change to that file. Don't build your own toolchain container or install Playwright into `/tmp`. Inside the container, Cargo uses `target/toolchain/` so its build scripts never mix with host or `scripts/cargo.sh` builds, and the registry lives in the shared `hamster-test-cargo` volume. The first run compiles everything (~5 min); later runs are incremental.

Each run starts a disposable PostgreSQL 16 on tmpfs and initializes it, so no setup is needed. If `DATABASE_URL` is set and the tools are native, the script uses that database instead; it must already be initialized as described above. Force a mode with `--native` or `--container`.

Add a browser check as a new file `tests/browser_checks/NAME.py` that defines `check_NAME(page)`. `tests/browser.py` finds it by itself and gives it a fresh signed-in page, so there is no list to update.

Database tests need `DATABASE_URL` to point at a dedicated local database named `hamster_smoke`, initialized using the [development checks](README.md#development-and-checks).

## Architecture

### Server (`crates/`)

Rust edition 2024 with axum and sqlx. Each crate exposes a `router()` that `server/src/main.rs` mounts under `/api/v1`.

- `server`: startup, schema upgrades, dashboard, calendar, resume positions
- `auth`, `admin`, `system`: sessions, settings, backups
- `music`, `movies`, `tv`, `books`, `catalog`: library reads. Larger queries live in `.sql` files next to the code
- `discovery`: adding titles and metadata from TMDB, MusicBrainz and Open Library
- `editions`: comics, manga, magazines, audiobooks and music videos ([README](crates/editions/README.md))
- `notices`: answers to a person's own requests, and Web Push. Not for things an administrator has to solve
- `titles`: matches release names against catalog entries. `formats`: quality scoring
- `search`: indexer search, grabbing and automation. `jobs`: download monitoring
- `imports`, `naming`, `versions`: files on disk
- `playback`, `transcode`: streaming, covers, FFmpeg

### Web client (`web/src/`)

React 19 with Vite and react-query. Hash routes such as `#/books/{id}` and `#/tools/discover`. `catalog.ts` maps API rows to the shared item shape and `kinds.ts` holds the media kinds. Plain CSS files sit beside components.

Every screen must work in dark mode and on phones. Do not load assets from external CDNs.

## Database

PostgreSQL. Keep `crates/server/src/schema.sql`, the transactional upgrades in `upgrade.rs` and `tests/fresh.mjs` in sync. The historical ledger in `previous-migrations.txt` describes existing installations only.

## Further reading

`PRODUCT.md`, `README.md`, `COMPATIBILITY.md` and `MIGRATION.md`.
