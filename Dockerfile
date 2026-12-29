# Build from the repository root.
FROM node:24-bookworm-slim AS ui
WORKDIR /ui
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-bookworm AS backend
WORKDIR /src
COPY Cargo.toml Cargo.lock version.txt ./
COPY crates/ crates/
# Hamster's own OpenSubtitles.com application key. Without it, finding subtitles
# online is not part of the build. It identifies the program and is no secret.
ARG HAMSTER_OPENSUBTITLES_KEY=
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p hamster-server && cp target/release/hamster-server /server

FROM debian:trixie-slim
COPY install-postgres-client.sh /tmp/
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg gosu libarchive-tools poppler-utils tini tzdata && sh /tmp/install-postgres-client.sh && rm -rf /var/lib/apt/lists/*
RUN mkdir -m 700 /var/cache/hamster
ENV ARTWORK_CACHE_PATH=/var/cache/hamster
WORKDIR /app
COPY --from=ui /ui/dist/ web/dist/
COPY --from=backend /server /usr/local/bin/hamster-server
COPY --chmod=755 docker-entrypoint.sh /usr/local/bin/
EXPOSE 3333
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s CMD curl -fsS "http://127.0.0.1:${PORT:-3333}/health" || exit 1
ENTRYPOINT ["/usr/bin/tini","--","/usr/local/bin/docker-entrypoint.sh"]
