# Build with rust/ as the Docker context.
FROM node:24-bookworm-slim AS ui
WORKDIR /ui
COPY web/package*.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-bookworm AS backend
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --locked --release -p hamster-server && cp target/release/hamster-server /server

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ffmpeg postgresql-client ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=ui /ui/dist/ web/dist/
COPY --from=backend /server /usr/local/bin/hamster-server
ENV BIND_ADDR=0.0.0.0:3334
USER 65532:65532
EXPOSE 3334
ENTRYPOINT ["hamster-server"]
