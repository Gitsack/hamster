# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What is Hamster?

Hamster is a self-hosted media management application for organizing and streaming music, movies, TV shows and books. Anime, audiobooks, comics, manga, magazines and music videos live inside those libraries. Sports, games and software are out of scope.

**The Rust app in `rust/` is the current product.** It has been the default since 2.0.0 and is what `ghcr.io/gitsack/hamster:latest` runs. Build features and fixes there.

The AdonisJS app in the repository root (`app/`, `inertia/`, `start/`, `config/`) is the legacy 1.x version. Leave it alone unless asked. Its `database/migrations/` still define the shared schema (see Database).

## Common Commands

```bash
make dev                              # Rust server + Vite with HMR, uses the root .env

# Web client
npm --prefix rust/web test
npm --prefix rust/web run build       # rust/web/dist, served by the server
npx prettier --check rust/web/src rust/tests

# Server (run in rust/)
cargo fmt --all --check
cargo clippy --workspace --locked --all-targets -- -D warnings
TEST_DATABASE_URL="$DATABASE_URL" cargo test --workspace -- --include-ignored

# End to end. Needs a debug build, FFmpeg, bsdtar and pdftoppm
node rust/tests/smoke.mjs
node rust/tests/fresh.mjs
```

Database tests need `DATABASE_URL` to point at a dedicated local database named `hamster_smoke`, migrated with `node ace migration:run`.

## Architecture

### Server (`rust/crates/`)

Rust edition 2024 with axum and sqlx. Each crate exposes a `router()` that `server/src/main.rs` mounts under `/api/v1`.

- `server`: startup, schema upgrades, dashboard, calendar, resume positions
- `auth`, `admin`, `system`: sessions, settings, backups
- `music`, `movies`, `tv`, `books`, `catalog`: library reads. Larger queries live in `.sql` files next to the code
- `discovery`: adding titles and metadata from TMDB, MusicBrainz and Open Library
- `editions`: comics, manga, magazines, audiobooks and music videos ([README](rust/crates/editions/README.md))
- `titles`: matches release names against catalog entries. `formats`: quality scoring
- `search`: indexer search, grabbing and automation. `jobs`: download monitoring
- `imports`, `naming`, `versions`: files on disk
- `playback`, `transcode`: streaming, covers, FFmpeg

### Web client (`rust/web/src/`)

React 19 with Vite and react-query. Hash routes such as `#/books/{id}` and `#/tools/discover`. `catalog.ts` maps API rows to the shared item shape and `kinds.ts` holds the media kinds. Plain CSS files sit beside components.

Every screen must work in dark mode and on phones. Do not load assets from external CDNs.

## Database

PostgreSQL. A schema change needs all of these:

1. A migration in `database/migrations/`
2. The same change as SQL in `rust/crates/server/src/`, registered in `upgrade.rs`
3. An updated snapshot in `rust/crates/server/src/schema.sql`
4. The rollback and migration count in `rust/tests/fresh.mjs`

## Further reading

`PRODUCT.md`, `rust/README.md`, `rust/COMPATIBILITY.md` and `rust/MIGRATION.md`.
