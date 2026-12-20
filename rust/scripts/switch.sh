#!/usr/bin/env bash
# For the repository's original docker-compose.yml and service names.
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
state=.hamster-switch
if [[ ${1:-} == preview ]]; then
  export HAMSTER_PREVIEW_HOST=${HAMSTER_PREVIEW_HOST:-127.0.0.1}
  if [[ ! $HAMSTER_PREVIEW_HOST =~ ^(127|10|192\.168|172\.(1[6-9]|2[0-9]|3[01]))\. ]] ||
     [[ ! $HAMSTER_PREVIEW_HOST =~ ^([0-9]{1,3}\.){3}[0-9]{1,3}$ ]]; then
    echo "Set HAMSTER_PREVIEW_HOST to a private IPv4 address on the Docker host." >&2
    exit 1
  fi
fi
base() { docker compose -f docker-compose.yml "$@"; }
preview() { docker compose -f docker-compose.yml -f docker-compose.rust-preview.yml "$@"; }
replacement() { docker compose -f docker-compose.yml -f docker-compose.rust.yml "$@"; }
previous() { docker compose -f docker-compose.yml -f "$state/previous.yml" "$@"; }
restore_app() {
  echo "Starting the saved application image. Database and files stay in place." >&2
  previous up --no-build --pull never --no-deps -d --wait --wait-timeout 120 hamster
}
# Explicit preview for Docker Desktop, docker run or another Compose project.
# Read settings from the source without printing secrets or copying unrelated mounts.
container_preview() (
  local source_id target image networks mounts entry key kind path dest i
  source_id=$(docker container inspect --format '{{.Id}}' -- "$2")
  target="hamster-rust-preview-${source_id:0:12}"
  if [[ $1 == stop-preview ]]; then
    [[ $(docker container inspect --format '{{index .Config.Labels "hamster.preview.source"}}' "$target") == "$source_id" ]] || exit 1
    docker stop "$target"
    exit
  fi
  [[ $(docker container inspect --format '{{.State.Running}}' "$source_id") == true ]] || {
    echo "The selected container is stopped. Check docker ps -a." >&2; exit 1
  }
  networks=$(docker container inspect --format '{{range $name, $_ := .NetworkSettings.Networks}}{{println $name}}{{end}}' "$source_id")
  if [[ -n ${HAMSTER_PREVIEW_NETWORK:-} ]]; then
    grep -Fxq -- "$HAMSTER_PREVIEW_NETWORK" <<<"$networks" || { echo "Choose a network attached to the original container." >&2; exit 1; }
    networks=$HAMSTER_PREVIEW_NETWORK
  fi
  case "$networks" in
    ''|host|none) echo "Container preview needs a bridge network with database access." >&2; exit 1 ;;
    *$'\n'*) printf 'Set HAMSTER_PREVIEW_NETWORK to the database network from this list\n%s\n' "$networks" >&2; exit 1 ;;
  esac
  local -a args=(--network "$networks" --publish "${HAMSTER_PREVIEW_HOST}:${HAMSTER_PREVIEW_PORT:-3334}:3333")
  for key in DB_HOST DB_PORT DB_USER DB_PASSWORD DB_DATABASE PUID PGID TZ; do
    entry=$(docker container inspect --format "{{range .Config.Env}}{{if eq (index (split . \"=\") 0) \"$key\"}}{{.}}{{end}}{{end}}" "$source_id")
    if [[ $entry == "$key="* ]]; then
      export "$entry"
      args+=(--env "$key")
    elif [[ $key == DB_HOST || $key == DB_USER || $key == DB_DATABASE ]]; then
      echo "Missing $key in the original container. Check the selected name and database settings." >&2; exit 1
    fi
  done
  mounts=$(docker container inspect --format '{{range .Mounts}}{{printf "%s\t" .Type}}{{if eq .Type "volume"}}{{.Name}}{{else}}{{.Source}}{{end}}{{printf "\t%s\n" .Destination}}{{end}}' "$source_id")
  while IFS=$'\t' read -r kind path dest; do
    case "$dest" in /media|/media/*|/downloads|/downloads/*) ;; *) continue ;; esac
    case "$kind" in bind|volume) ;; *) continue ;; esac
    if [[ $path$dest == *','* || $path$dest == *'"'* ]]; then
      echo "Use a custom Compose mount for paths containing commas or quotes." >&2; exit 1
    fi
    args+=(--mount "type=$kind,src=$path,dst=$dest,readonly")
  done <<<"$mounts"
  image=${HAMSTER_RUST_IMAGE:-ghcr.io/gitsack/hamster:rust-alpha}
  if [[ ${HAMSTER_LOCAL_BUILD:-0} == 1 ]]; then
    image=hamster-local:rust-preview
    docker build -t "$image" rust
  elif [[ ${HAMSTER_PREVIEW_PULL:-always} != never ]]; then
    docker pull "$image"
  fi
  docker run --detach --rm --name "$target" --label "hamster.preview.source=$source_id" \
    "${args[@]}" --env HAMSTER_WRITABLE=false --env HAMSTER_MIGRATE=false \
    --env HAMSTER_JOBS=false --env HAMSTER_AUTO_IMPORT=false --env HAMSTER_NOTIFICATIONS=false "$image"
  for ((i=0;i<60;i++)); do
    if docker exec "$target" curl -fsS http://127.0.0.1:3333/health >/dev/null 2>&1; then
      echo "Read-only preview ready at http://${HAMSTER_PREVIEW_HOST}:${HAMSTER_PREVIEW_PORT:-3334}"
      exit 0
    fi
    docker container inspect "$target" >/dev/null 2>&1 || { echo "Preview exited. Check the database network, credentials and schema." >&2; exit 1; }
    sleep 1
  done
  echo "Preview did not become healthy. Check docker logs $target" >&2
  exit 1
)
if [[ $# == 2 && ( $1 == preview || $1 == stop-preview ) ]]; then
  container_preview "$@"
  exit
fi
if [[ $# != 1 ]]; then
  echo "Usage: $0 preview [CONTAINER] | stop-preview [CONTAINER] | switch | rollback" >&2; exit 2
fi
case ${1:-} in
  stop-preview) preview rm -sf hamster-rust-preview; exit ;;
  rollback) test -s "$state/previous.yml" || { echo "No previous image recorded" >&2; exit 1; }
    restore_app
    mv "$state" "$state-$(date -u +%Y%m%dT%H%M%SZ)"
    exit ;;
  preview|switch) ;;
  *) echo "Usage: $0 preview|stop-preview|switch|rollback" >&2; exit 2 ;;
esac
test ! -e "$state" || { echo "Existing switch record in $state. Preserve it for rollback." >&2; exit 1; }
running=$(base ps -q hamster)
if [[ -z $running ]]; then
  echo "No running hamster service in this Compose project. Docker context: $(docker context show)" >&2
  docker ps -a --format 'table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Label "com.docker.compose.project"}}\t{{.Label "com.docker.compose.service"}}' >&2
  echo "For a read-only preview run bash rust/scripts/switch.sh preview CONTAINER_NAME" >&2
  echo "Switch requires the original Compose directory, .env, project and service names." >&2
  exit 1
fi
replacement config -q
if [[ $1 == preview ]]; then
  if [[ ${HAMSTER_LOCAL_BUILD:-0} == 1 ]]; then
    export HAMSTER_RUST_IMAGE=hamster-local:rust-preview
    docker build -t "$HAMSTER_RUST_IMAGE" rust
  else
    preview pull hamster-rust-preview
  fi
  preview up -d --pull never --no-deps --wait --wait-timeout 120 hamster-rust-preview
  echo "Read-only preview ready at http://${HAMSTER_PREVIEW_HOST}:${HAMSTER_PREVIEW_PORT:-3334}"
  exit
fi
candidate=$(preview ps -q hamster-rust-preview)
if [[ -z $candidate || $(docker inspect --format '{{.State.Health.Status}}' "$candidate") != healthy ]]; then
  echo "Run preview and verify your library first" >&2
  exit 1
fi
# Pin the exact tested image even when a newer alpha has since been published.
stamp=$(date -u +%Y%m%dT%H%M%SZ)
export HAMSTER_RUST_IMAGE="hamster-local:rust-$stamp"
old="hamster-local:before-$stamp"
docker tag "$(docker inspect --format '{{.Image}}' "$candidate")" "$HAMSTER_RUST_IMAGE"
docker tag "$(docker inspect --format '{{.Image}}' "$running")" "$old"
replacement run --rm --no-deps -T hamster --check
preview rm -sf hamster-rust-preview
mkdir "$state"
printf 'services:\n  hamster:\n    build: !reset null\n    image: %s\n' "$old" > "$state/previous.yml"
printf 'services:\n  hamster:\n    image: %s\n' "$HAMSTER_RUST_IMAGE" > "$state/pin.yml"
previous config -q
recover() {
  local result=$?
  trap - EXIT
  if (( result != 0 )); then
    echo "Switch failed. Check $state and the container logs." >&2
    restore_app || echo "Automatic restart failed. Run $0 rollback after resolving the error." >&2
  fi
  exit "$result"
}
trap recover EXIT
trap 'exit 130' INT TERM
base stop hamster
base exec -T postgres sh -ec 'pg_dump -Fc -U "$POSTGRES_USER" -d "$POSTGRES_DB"' > "$state/database.partial"
base exec -T postgres pg_restore --file=/dev/null < "$state/database.partial"
mv "$state/database.partial" "$state/database.dump"
replacement up -d --no-deps --no-build --pull never --wait --wait-timeout 120 hamster
trap - EXIT INT TERM
echo "Rust is healthy. Backup saved in $state/database.dump. Use $0 rollback to restart the saved image."
