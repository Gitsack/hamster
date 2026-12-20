#!/bin/sh
# Use the release builder as a compiler on Linux hosts without a Rust toolchain.
set -eu
cd "$(dirname "$0")/../rust"
if command -v cargo >/dev/null && command -v cc >/dev/null; then
  exec cargo "$@"
fi
mkdir -p target/cargo-home
exec docker run --rm --user "$(id -u):$(id -g)" \
  --volume "$PWD:/src" --workdir /src --env CARGO_HOME=/src/target/cargo-home \
  rust:1-bookworm cargo "$@"
