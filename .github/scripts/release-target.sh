#!/usr/bin/env bash
# First argument is the tag created by release-please. Read remote tags from stdin.
set -euo pipefail
normalize() {
  local tag=${1#hamster-v}
  if [[ $tag == "$1" ]]; then tag=${1#v}; fi
  printf '%s' "$tag"
}
version=$(normalize "$1")
stable='^[1-9][0-9]*\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
if [[ ! $version =~ $stable ]]; then
  echo 'runtime=skip'
  exit 0
fi
if [[ ${version%%.*} == 1 ]]; then
  echo 'runtime=legacy'
else
  echo 'runtime=rust'
fi
echo "version=$version"
# A maintenance release or rerun of an older version must not roll back latest.
newest=$(
  {
    echo "$version"
    while read -r sha ref; do
      tag=${ref#refs/tags/}
      tag=$(normalize "$tag")
      if [[ $tag =~ $stable ]]; then echo "$tag"; fi
    done
  } | sort -V | tail -1
)
if [[ $version == "$newest" ]]; then echo 'latest=true'; else echo 'latest=false'; fi
