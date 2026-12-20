#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"
check() {
  local result
  result=$(printf 'sha refs/tags/%s\n' "${@:4}" | bash release-target.sh "$1")
  grep -qx "runtime=$2" <<< "$result"
  if [[ $2 == skip ]]; then
    [[ $result == runtime=skip ]]
  else
    local expected=${1#hamster-}
    grep -qx "version=${expected#v}" <<< "$result"
    grep -qx "latest=$3" <<< "$result"
  fi
}
check v1.46.1 legacy true v1.46.0 v2.0.0-rc.1
check v2.0.0-rc.1 skip false v1.46.0
check v2.0.0 rust true v1.46.0 v2.0.0
check 1.47.0 legacy false v2.0.0
check v2.1.0 rust false v2.10.0
check 2.10.1 rust true v2.10.0
check v3.0.0 rust true v2.10.1
check unexpected skip false v1.46.0
check hamster-v2.0.0 rust true hamster-v1.46.0 hamster-v2.0.0
check hamster-v1.46.0 legacy true hamster-v2.0.0-rc.1
check hamster-v1.46.1 legacy false hamster-v2.0.0
check hamster-v2.0.0 rust false hamster-v2.1.0
check hamster-v2.0.0-rc.1 skip false hamster-v1.46.0
check other-v2.0.0 skip false hamster-v2.0.0
