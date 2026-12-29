#!/usr/bin/env bash
# Benchmark isolated clean builds and real edits without modifying the checkout.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fetch --locked
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cp -R Cargo.toml Cargo.lock version.txt crates "$tmp/"
cd "$tmp"
unset RUSTFLAGS CARGO_ENCODED_RUSTFLAGS CARGO_TARGET_DIR
export CARGO_INCREMENTAL=1
for mode in "${@:-stable}"; do
  case "$mode" in
    stable) build=(cargo +stable) ;;
    nightly) build=(cargo +nightly) ;;
    cranelift) build=(cargo +nightly -Zcodegen-backend --config 'profile.dev.codegen-backend="cranelift"') ;;
    *) echo "Use stable, nightly or cranelift" >&2; exit 1 ;;
  esac
  export CARGO_TARGET_DIR="$tmp/target-$mode"
  echo "=== $mode ==="
  "${build[@]}" -V
  run() {
    echo "$1"
    shift
    TIMEFORMAT='%3R seconds'
    time "${build[@]}" "$@" --offline --locked --quiet
  }
  run cold build
  for i in 1 2 3; do
    sed -i.bak "s/Hamster listening/Hamster listening $i/" crates/server/src/main.rs
    run "server $i" build
  done
  for i in 1 2 3; do
    sed -i.bak "s/Failed to load movies/Failed to load movies $i/" crates/movies/src/lib.rs
    run "movie $i" build
  done
  run 'initial check' check
  sed -i.bak "s/Failed to load movies/Failed to load movies again/" crates/movies/src/lib.rs
  run 'movie check' check
  rm -rf "$CARGO_TARGET_DIR"
done
