#!/usr/bin/env bash
# Run only on an ephemeral GitHub-hosted runner. The base file uses global volume names.
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted ]]
: "${HAMSTER_RUST_IMAGE:?Build the candidate first}"
export DB_PASSWORD='test@:/#%40?' PUID=12345 PGID=12346
preview() { docker compose -f docker-compose.yml -f docker-compose.rust-preview.yml "$@"; }
replace() { docker compose -f docker-compose.yml -f docker-compose.rust.yml "$@"; }
trap 'docker logs hamster || true; preview logs hamster-rust-preview || true' ERR
docker compose config --format json | jq -e --arg image "$HAMSTER_RUST_IMAGE" '.services.hamster | .image == $image and .environment.HAMSTER_WRITABLE == "true"'
replace config --format json | jq -e '.services.hamster.build == null'
replace up -d --wait postgres
printf '%s\n' 'test-login-password' | replace run --no-deps --rm -T hamster --init test@example.org
replace run --no-deps --rm -T hamster --check
verify() {
  local api="http://127.0.0.1:$1/api/v1" token
  curl -fsS "http://127.0.0.1:$1/health" | jq -e '.status == "ok"'
  curl -fsS "http://127.0.0.1:$1/" > /dev/null
  token=$(curl -fsS -H 'Content-Type: application/json' -d '{"email":"test@example.org","password":"test-login-password"}' "$api/login" | jq -er .token)
  curl -fsS -H "Authorization: Bearer $token" "$api/capabilities" | jq -e --argjson enabled "$2" '.writable == $enabled and .jobs == $enabled'
  if [[ $2 == true ]]; then
    curl -fsS -H "Authorization: Bearer $token" -H 'Content-Type: application/json' -d '{}' "$api/system/backup" | jq -e '.backup.size > 0'
  fi
}
preview up -d --no-deps --wait --wait-timeout 90 hamster-rust-preview
verify 3334 false
docker inspect "$(preview ps -q hamster-rust-preview)" | jq -e '[.[0].Mounts[] | select(.RW == false)] | length == 5'
# Run the actual switch and rollback with the candidate standing in for the prior service.
docker compose up -d --no-deps --no-build --pull never --wait --wait-timeout 90 hamster
# Both images in this drill use the new server. A replacement must retain the session.
session=$(curl -fsS -H 'Content-Type: application/json' -d '{"email":"test@example.org","password":"test-login-password"}' http://127.0.0.1:3333/api/v1/login | jq -er .token)
bash scripts/switch.sh switch
test -s .hamster-switch/database.dump
curl -fsS -H "Authorization: Bearer $session" http://127.0.0.1:3333/api/v1/me | jq -e '.email == "test@example.org"'
unset session
verify 3333 true
docker top hamster -eo pid,uid,gid,comm | awk '$2 == 12345 && $3 == 12346 && $4 == "hamster-server" { found=1 } END { exit !found }'
bash scripts/switch.sh rollback
verify 3333 true
# Preview a running container from outside its Compose project.
# A host-specific binding must leave the default loopback-only unless requested.
HAMSTER_PREVIEW_HOST=192.168.20.18 preview config --format json | jq -e '.services["hamster-rust-preview"].ports[0].host_ip == "192.168.20.18"'
COMPOSE_PROJECT_NAME=unrelated HAMSTER_PREVIEW_PULL=never bash scripts/switch.sh preview hamster
curl -fsSL http://127.0.0.1:3334/library >/dev/null
verify 3334 false
source_id=$(docker container inspect --format '{{.Id}}' hamster)
docker inspect "hamster-rust-preview-${source_id:0:12}" | jq -e '.[0].Mounts | length == 5 and all(.[]; .RW == false)'
bash scripts/switch.sh stop-preview hamster
curl -fsS http://127.0.0.1:3333/health
replace stop hamster
