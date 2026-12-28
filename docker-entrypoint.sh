#!/bin/sh
set -eu

host=${HOST:-0.0.0.0}
case "$host" in
  localhost) host=127.0.0.1 ;;
  \[*\]) ;;
  *:*) host="[$host]" ;;
esac
export BIND_ADDR="${BIND_ADDR:-$host:${PORT:-3333}}"
export HAMSTER_MEDIA_ROOT="${HAMSTER_MEDIA_ROOT:-/media}"
export HAMSTER_DOWNLOAD_ROOT="${HAMSTER_DOWNLOAD_ROOT:-/downloads}"

# Individual DB_* settings opt into the Compose defaults.
if [ -z "${DATABASE_URL:-}" ] && [ -n "${DB_HOST:-}" ]; then
  export HAMSTER_WRITABLE="${HAMSTER_WRITABLE:-true}"
  export HAMSTER_MIGRATE="${HAMSTER_MIGRATE:-true}"
  export HAMSTER_JOBS="${HAMSTER_JOBS:-true}"
fi

if [ "$(id -u)" = 0 ]; then
  uid=${PUID:-1000}
  gid=${PGID:-1000}
  for value in "$uid" "$gid"; do
    case "$value" in ''|*[!0-9]*|0*) echo "Use positive numeric PUID and PGID" >&2; exit 1 ;; esac
    [ "$value" -le 2147483647 ] || exit 1
  done
  if [ "${HAMSTER_WRITABLE:-false}" = true ] && [ "$#" = 0 ] && [ "${BACKUP_PATH:-}" = /backups ] && [ -d /backups ] && [ ! -L /backups ]; then
    if ! gosu "$uid:$gid" test -w /backups; then
      chown "$uid:$gid" /backups || echo "Check /backups permissions" >&2
    fi
  fi
  # Docker creates named volumes as root.
  if [ "${ARTWORK_CACHE_PATH:-}" = /var/cache/hamster ] && [ -d /var/cache/hamster ] && [ ! -L /var/cache/hamster ]; then
    if ! gosu "$uid:$gid" test -w /var/cache/hamster; then
      chown "$uid:$gid" /var/cache/hamster || echo "Check /var/cache/hamster permissions" >&2
    fi
  fi
  exec gosu "$uid:$gid" hamster-server "$@"
fi
exec hamster-server "$@"
