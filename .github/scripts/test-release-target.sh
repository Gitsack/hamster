#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
check() {
  local result
  result=$(printf 'sha refs/tags/%s\n' "${@:3}" | bash release-target.sh "$1" | paste -sd ' ')
  [[ $result == "$2" ]] || { echo "Unexpected aliases for $1: $result"; exit 1; }
}
check hamster-v2.2.0 '2.2.0 2.2 2 latest' hamster-v2.1.0 hamster-v2.2.0 hamster-v3.0.0-rc.1
check hamster-v2.2.0 '2.2.0' hamster-v2.2.1
check hamster-v2.2.0 '2.2.0 2.2' hamster-v2.10.0 hamster-v12.2.0
check hamster-v2.2.0 '2.2.0 2.2 2' v3.0.0
check hamster-v10.0.1 '10.0.1 10.0 10 latest' hamster-v9.99.99
for tag in hamster-v1.46.0 hamster-v2.3.0-rc.1 other-v2.3.0 v2.2.0 invalid; do
  if bash release-target.sh "$tag" </dev/null; then exit 1; fi
done
