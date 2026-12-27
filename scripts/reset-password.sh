#!/usr/bin/env bash
# Reset one account through the running Hamster container. No image rebuild required.
set +x
set -euo pipefail
if [[ $# != 1 && $# != 2 ]]; then
  echo "Usage: bash scripts/reset-password.sh EMAIL [CONTAINER]" >&2
  exit 2
fi
container=${2:-hamster}
email=$1
[[ $container != -* && -n $container && $email == *@* ]] || exit 2

printf 'Reset password for %s in %s\n' "$email" "$container"
unset first second
trap 'unset first second' EXIT
IFS= read -r -s -p 'New password (12+ characters): ' first </dev/tty
printf '\n'
IFS= read -r -s -p 'Confirm new password: ' second </dev/tty
printf '\n'
[[ -n $first && $first == "$second" ]] || { echo "Passwords empty or different. No changes made." >&2; exit 1; }
printf '%s\n' "$first" | docker exec -i "$container" hamster-server --reset-password "$email"
