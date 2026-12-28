#!/usr/bin/env bash
# Run the test suites. `npm test` runs the fast subset, `npm test -- --full` runs what CI runs.
#
#   scripts/test.sh                 web + rust (unit and PostgreSQL tests)
#   scripts/test.sh --full          lint + web + rust + smoke (with browser) + fresh
#   scripts/test.sh smoke fresh     only the named suites: lint web rust smoke fresh
#
# Hosts without the tools (cargo, FFmpeg, bsdtar, pdftoppm, Playwright, Chromium) run inside
# tests/toolchain.Dockerfile. --native or --container forces either. A disposable PostgreSQL
# container is started unless DATABASE_URL already names a local hamster_smoke database.
set -euo pipefail
cd "$(dirname "$0")/.."
root=$PWD

full=0 mode=auto suites=()
for arg in "$@"; do
  case $arg in
    --full) full=1 ;;
    --native) mode=native ;;
    --container) mode=container ;;
    lint | web | rust | smoke | fresh) suites+=("$arg") ;;
    -h | --help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown argument: $arg" >&2; exit 2 ;;
  esac
done
if ((${#suites[@]} == 0)); then
  if ((full)); then suites=(lint web rust smoke fresh); else suites=(web rust); fi
fi
has() { [[ " ${suites[*]} " == *" $1 "* ]]; }
needs_db() { has rust || has smoke || has fresh; }
needs_server() { needs_db; }

log() { printf '\n\033[1m== %s\033[0m\n' "$*"; }
timed() {
  local name=$1 start=$SECONDS
  shift
  log "$name"
  "$@"
  timings+=("$(printf '%-7s %4ss' "$name" $((SECONDS - start)))")
}
timings=()

# ---------------------------------------------------------------- host side
if [[ -z ${HAMSTER_TEST_INSIDE:-} ]]; then
  missing=()
  tools=(node npm)
  needs_db && tools+=(cargo cc ffmpeg ffprobe bsdtar pdftoppm openssl)
  has lint && tools+=(cargo)
  has smoke && tools+=(python3)
  for tool in "${tools[@]}"; do command -v "$tool" >/dev/null || missing+=("$tool"); done
  if has smoke && [[ ${#missing[@]} == 0 ]]; then
    python3 -c 'import playwright' 2>/dev/null || missing+=(playwright)
  fi
  if [[ $mode == native && ${#missing[@]} -gt 0 ]]; then
    echo "Missing for --native: ${missing[*]}" >&2
    exit 1
  fi

  pg=""
  cleanup() { [[ -n $pg ]] && docker rm -f "$pg" >/dev/null 2>&1 || true; }
  trap cleanup EXIT
  start_pg() {
    # tmpfs and no fsync: the database lives for one run.
    pg=hamster-test-pg-$$-$RANDOM
    docker run -d --rm --name "$pg" "$@" --tmpfs /var/lib/postgresql/data \
      -e POSTGRES_PASSWORD=localtest -e POSTGRES_DB=hamster_smoke postgres:16 \
      -c fsync=off -c synchronous_commit=off -c full_page_writes=off >/dev/null
    for _ in $(seq 100); do
      docker exec "$pg" pg_isready -q -U postgres -d hamster_smoke -h 127.0.0.1 2>/dev/null && return
      sleep 0.2
    done
    echo "PostgreSQL did not start" >&2
    exit 1
  }

  if [[ $mode == native || ($mode == auto && ${#missing[@]} == 0) ]]; then
    # Never let a stray DATABASE_URL (such as a live library) reach the tests.
    if [[ -n ${DATABASE_URL:-} && ! $DATABASE_URL =~ ^postgres(ql)?://[^/]*@(127\.0\.0\.1|localhost)(:[0-9]+)?/hamster_smoke$ ]]; then
      echo "Ignoring DATABASE_URL: not a local hamster_smoke database" >&2
      unset DATABASE_URL
    fi
    if needs_db && [[ -z ${DATABASE_URL:-} ]]; then
      start_pg -p 127.0.0.1::5432
      port=$(docker port "$pg" 5432/tcp | head -1 | sed 's/.*://')
      export DATABASE_URL=postgres://postgres:localtest@127.0.0.1:$port/hamster_smoke
      export HAMSTER_TEST_FRESH_DB=1
    fi
    HAMSTER_TEST_INSIDE=native "$0" "${suites[@]}"
    exit
  fi

  command -v docker >/dev/null || { echo "Install ${missing[*]} or Docker" >&2; exit 1; }
  [[ $mode == auto ]] && echo "Missing ${missing[*]}: running in tests/toolchain.Dockerfile"
  tag=hamster-test:$(cat tests/toolchain.Dockerfile install-postgres-client.sh | sha256sum | cut -c1-12)
  if ! docker image inspect "$tag" >/dev/null 2>&1; then
    log "Building $tag (once per toolchain change)"
    docker build -q -f tests/toolchain.Dockerfile -t "$tag" . >/dev/null
  fi
  # Share the PostgreSQL container's loopback, which the harnesses require.
  if needs_db; then start_pg; net=(--network "container:$pg"); else net=(); fi
  mkdir -p target/toolchain
  tty=(); [[ -t 1 ]] && tty=(-t)
  # Use a separate target dir: trixie build scripts must not leak into host or bookworm builds.
  docker run --rm -i "${tty[@]}" "${net[@]}" --shm-size 1g \
    --user "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/cargo \
    -e HAMSTER_TEST_INSIDE=container -e HAMSTER_TEST_FRESH_DB=1 \
    -e DATABASE_URL=postgres://postgres:localtest@127.0.0.1:5432/hamster_smoke \
    -v hamster-test-cargo:/cargo -v "$root:$root" -v "$root/target/toolchain:$root/target" \
    -w "$root" "$tag" "$0" "${suites[@]}"
  exit
fi

# ---------------------------------------------------------------- test side
export CARGO_TERM_COLOR=${CARGO_TERM_COLOR:-always}

npm_install() { # npm ci only when the lockfile changed
  local dir=$1 marker=$1/node_modules/.hamster-installed
  if [[ ! -f $marker || $dir/package-lock.json -nt $marker ]]; then
    npm --prefix "$dir" ci --include=dev --no-audit --no-fund
    touch "$marker"
  fi
}

lint() {
  cargo fmt --all --check
  cargo clippy --workspace --locked --all-targets -- -D warnings
}
web() {
  npm_install web
  npm --prefix web test
  if has smoke; then npm --prefix web run build && built=1; fi
}
built=0
server() {
  cargo build --locked -p hamster-server
  if [[ -n ${HAMSTER_TEST_FRESH_DB:-} ]]; then
    openssl rand -hex 32 | target/debug/hamster-server --init ci@example.org
  fi
}
rust() { TEST_DATABASE_URL=$DATABASE_URL cargo test --workspace --locked -- --include-ignored; }
smoke() {
  npm_install tests
  ((built)) || { npm_install web && npm --prefix web run build; }
  HAMSTER_BROWSER_TEST=${HAMSTER_BROWSER_TEST:-1} node tests/smoke.mjs
}
fresh() {
  npm_install tests
  node tests/fresh.mjs
}

has lint && timed lint lint
has web && timed web web
needs_server && timed server server
has rust && timed rust rust
has smoke && timed smoke smoke
has fresh && timed fresh fresh
log "Passed: ${suites[*]}"
printf '  %s\n' "${timings[@]}"
