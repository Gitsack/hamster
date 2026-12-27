#!/usr/bin/env bash
# Print only the aliases that this stable release may advance.
set -euo pipefail
stable='^([2-9]|[1-9][0-9]+)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
version=${1#hamster-v}
[[ $version =~ $stable ]] || exit 1
minor=${version%.*}
major=${minor%.*}
versions=("$version")
while read -r _ ref; do
  tag=${ref#refs/tags/}
  tag=${tag#hamster-v}
  tag=${tag#v}
  if [[ $tag =~ $stable ]]; then versions+=("$tag"); fi
done
printf '%s\n' "$version"
newest=$(printf '%s\n' "${versions[@]}" | sort -Vr)
if [[ $(grep -m1 "^$major\.${minor#*.}\." <<<"$newest") == "$version" ]]; then echo "$minor"; fi
if [[ $(grep -m1 "^$major\." <<<"$newest") == "$version" ]]; then echo "$major"; fi
if [[ ${newest%%$'\n'*} == "$version" ]]; then echo latest; fi
