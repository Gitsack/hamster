#!/usr/bin/env bash
# For the repository's original docker-compose.yml and service names.
set -euo pipefail
umask 077
cd "$(dirname "$0")/../.."
state=.hamster-switch
base() { docker compose -f docker-compose.yml "$@"; }
preview() { docker compose -f docker-compose.yml -f docker-compose.rust-preview.yml "$@"; }
replacement() { docker compose -f docker-compose.yml -f docker-compose.rust.yml "$@"; }
previous() { docker compose -f docker-compose.yml -f "$state/previous.yml" "$@"; }
restore_app() {
  echo "Starting the saved application image. Database and files stay in place." >&2
  previous up --no-build --pull never --no-deps -d --wait --wait-timeout 120 hamster
}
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
test -n "$running" || { echo "Start the original Hamster service first" >&2; exit 1; }
replacement config -q
if [[ $1 == preview ]]; then
  if [[ ${HAMSTER_LOCAL_BUILD:-0} == 1 ]]; then
    export HAMSTER_RUST_IMAGE=hamster-local:rust-preview
    docker build -t "$HAMSTER_RUST_IMAGE" rust
  else
    preview pull hamster-rust-preview
  fi
  preview up -d --pull never --no-deps --wait --wait-timeout 120 hamster-rust-preview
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
