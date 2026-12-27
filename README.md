# Hamster

> **Docker upgrade notice** · Stable 2.0.0 switches `ghcr.io/gitsack/hamster:latest` to Rust. To stay on the original app, pin a tested 1.x version such as `ghcr.io/gitsack/hamster:1.46.0` before updating. See the [Compose migration guide](rust/MIGRATION.md), [behavior changes](rust/COMPATIBILITY.md) and [Rust setup](rust/README.md). The Docker quick start below covers the original application.

A self-hosted media management application for organizing and streaming your personal media library.

## Develop Rust Hamster

With PostgreSQL and your other services already running in Docker, run this from the checkout root on Linux.

```sh
make dev
```

Open [localhost:3333](http://localhost:3333) or your configured port. The command installs the web dependencies, builds the server and starts Vite with hot reload. It leaves the Docker services alone. Use Node 24, npm and Make. If Cargo and a C compiler are unavailable, Docker runs the Rust build.

The server uses your root `.env` and **enables writes** by default. Set `HAMSTER_WRITABLE=false` for a read-only preview. See [local development](rust/README.md#local-development-with-existing-services) for directories, ports and overrides.

## Features

- Manage music, movies, TV shows, and books
- Anime, audiobooks, comics, manga, magazines and music videos (Rust 2.x)
- Modern web interface built with React
- PostgreSQL database for reliable data storage
- Docker support for easy deployment

## Quick Start

### Using Docker Compose

1. Clone the repository:

   ```bash
   git clone https://github.com/Gitsack/hamster.git
   cd hamster
   ```

2. Create a `.env` file:

   ```bash
   # Required - generate with: openssl rand -hex 32
   APP_KEY=your-32-character-secret-key

   # User/Group IDs - run `id` to find yours (avoids permission issues)
   PUID=1000
   PGID=1000

   # Database (optional, defaults shown)
   DB_USER=hamster
   DB_PASSWORD=changeme
   DB_DATABASE=hamster

   # Media paths (optional, defaults to ./media/*)
   MUSIC_PATH=/path/to/your/music
   MOVIES_PATH=/path/to/your/movies
   TV_PATH=/path/to/your/tv
   BOOKS_PATH=/path/to/your/books
   DOWNLOADS_PATH=/path/to/your/downloads
   BACKUPS_PATH=/path/to/your/backups

   # Timezone (optional)
   TZ=UTC
   ```

3. Start the application:

   ```bash
   docker compose up -d
   ```

4. Access Hamster at `http://localhost:3333`

### Using Pre-built Image

```bash
docker pull ghcr.io/gitsack/hamster:latest
```

### Volume Mounts

The container expects media to be mounted at these paths:

| Container Path  | Description            | Environment Variable |
| --------------- | ---------------------- | -------------------- |
| `/media/music`  | Music library          | `MUSIC_PATH`         |
| `/media/movies` | Movies library         | `MOVIES_PATH`        |
| `/media/tv`     | TV Shows library       | `TV_PATH`            |
| `/media/books`  | Books library          | `BOOKS_PATH`         |
| `/downloads`    | Download client output | `DOWNLOADS_PATH`     |
| `/backups`      | Database backups       | `BACKUPS_PATH`       |

Backups (Settings → System) are written to `BACKUP_PATH` inside the container, which the bundled compose file sets to `/backups`. Without it they go to `/app/tmp/backups` on the `app_data` volume.

After starting, configure your root folders in the Hamster UI using the container paths (e.g., `/media/music`).

### Docker Commands

```bash
# Start services
docker compose up -d

# View logs
docker compose logs -f hamster

# Stop services
docker compose down

# Rebuild after code changes
docker compose up -d --build

# Run database migrations manually
docker compose exec hamster node ace migration:run

# Access container shell
docker compose exec hamster sh
```

## Original Node application development

### Prerequisites

- Node.js 22+
- PostgreSQL 16+

### Setup

```bash
# Install dependencies
npm install

# Run database migrations
node ace migration:run

# Start development server
npm run dev
```

### Available Scripts

| Command             | Description                       |
| ------------------- | --------------------------------- |
| `npm run dev`       | Start development server with HMR |
| `npm run build`     | Build for production              |
| `npm start`         | Start production server           |
| `npm run lint`      | Run ESLint                        |
| `npm run format`    | Format code with Prettier         |
| `npm run typecheck` | Run TypeScript type checking      |

## Configuration

### Environment Variables

| Variable         | Description                                  | Default       |
| ---------------- | -------------------------------------------- | ------------- |
| `APP_KEY`        | Application secret key (required)            | -             |
| `PUID`           | User ID for file permissions (Docker)        | `1000`        |
| `PGID`           | Group ID for file permissions (Docker)       | `1000`        |
| `PORT`           | Application port                             | `3333`        |
| `HOST`           | Application host                             | `0.0.0.0`     |
| `NODE_ENV`       | Environment mode                             | `development` |
| `DB_HOST`        | Database host                                | `localhost`   |
| `DB_PORT`        | Database port                                | `5432`        |
| `DB_USER`        | Database user                                | `hamster`     |
| `DB_PASSWORD`    | Database password                            | `changeme`    |
| `DB_DATABASE`    | Database name                                | `hamster`     |
| `LOG_LEVEL`      | Logging level                                | `info`        |
| `TZ`             | Timezone                                     | `UTC`         |
| `SECURE_COOKIES` | Enable secure cookies (set `true` for HTTPS) | `false`       |

## Troubleshooting

**Container won't start:**

- Check logs: `docker compose logs hamster`
- Ensure `APP_KEY` is set in `.env`
- Verify PostgreSQL is healthy: `docker compose ps`

**Media not accessible:**

- Verify volume paths exist on host
- Ensure `PUID` and `PGID` in `.env` match your host user (run `id` to check)
- Ensure paths are correctly set in `.env`

**Permission issues:**

```bash
# Check your user/group IDs
id
# Output: uid=1000(user) gid=1000(user) ...

# Set matching values in .env
PUID=1000
PGID=1000
```

## License

This project is licensed under the GNU General Public License v3.0 - see the [LICENSE](LICENSE) file for details.
