#!/usr/bin/env bash
# kwnt must never be the container's PID 1 without a reaper. Bot tool runs leave orphans behind
# (esbuild, git, a CLI killed mid-turn); the kernel hands each one to PID 1, and a PID 1 that never
# calls wait() keeps them as zombies. Zombies still count against pids_limit: on Dec 6 2026, 485
# of them filled kwant.jumpin.games' 512 and random API calls answered 500.
#
#   scripts/test_kwnt_init.sh composes      every shipped compose gives kwnt's service `init: true`
#   scripts/test_kwnt_init.sh image <tag>   starts <tag> as plain `docker run` does (no --init), leaves
#                                           orphans behind and fails if any of them stays a zombie
#
# Run it from the repo root.
set -euo pipefail

# The compose files kwant ships, and the name of the kwnt service in each
COMPOSES=(
  "docker-compose.yml:kwnt"
  "deploy/casaos/Kwnt/docker-compose.yml:kwnt"
  "deploy/umbrel/kwant/docker-compose.yml:web"
  "deploy/coolify/kwnt.yaml:kwnt"
)

composes() {
  local bad=0 pair file svc
  for pair in "${COMPOSES[@]}"; do
    file=${pair%%:*} svc=${pair#*:}
    [ -f "$file" ] || { echo "composes: $file is missing" >&2; bad=1; continue; }
    # The service block: from "  <svc>:" to the next line indented two spaces or less
    if awk -v svc="$svc" '
      $0 ~ "^  " svc ":[[:space:]]*$" { inside = 1; next }
      inside && /^ {0,2}[^ #]/ { inside = 0 }
      inside && /^    init:[[:space:]]*true[[:space:]]*$/ { found = 1 }
      END { exit found ? 0 : 1 }' "$file"; then
      echo "ok: $file ($svc) has init: true"
    else
      echo "FAIL: $file: service $svc has no \`init: true\`" >&2; bad=1
    fi
  done
  return "$bad"
}

image() {
  local tag=${1:?usage: scripts/test_kwnt_init.sh image <tag>} up="" zombies="" start
  # Global, so the EXIT trap still sees it after this function returns
  name="kwnt-init-test-$$"
  trap 'docker rm -f -v "$name" > /dev/null 2>&1 || true' EXIT
  # Exactly how a plain `docker run`, Railway or a compose without init starts it: no --init
  docker run -d --name "$name" --network none "$tag" > /dev/null
  for _ in $(seq 60); do
    if docker exec "$name" bash -c 'exec 3<>/dev/tcp/127.0.0.1/8799' 2> /dev/null; then up=1; break; fi
    sleep 1
  done
  [ -n "$up" ] || { docker logs --tail 40 "$name"; echo "image: kwnt serve didn't start" >&2; exit 1; }
  echo "PID 1: $(docker exec "$name" sh -c 'tr "\0" " " < /proc/1/cmdline')"
  # Five orphans: their shell exits at once, so the kernel hands them to PID 1, and they end a
  # second later. Whoever is PID 1 has to reap them.
  docker exec "$name" sh -c 'for i in 1 2 3 4 5; do sleep 1 & done; exit 0'
  zombie_list() {
    docker exec "$name" sh -c 'for s in /proc/[0-9]*/status; do
      if grep -q "^State:[[:space:]]*Z" "$s" 2> /dev/null; then
        echo "$(sed -n "s/^Name:[[:space:]]*//p" "$s") (pid ${s#/proc/}, parent $(sed -n "s/^PPid:[[:space:]]*//p" "$s"))"
      fi
    done' | sed 's|/status||'
  }
  for _ in $(seq 10); do
    sleep 1
    zombies=$(zombie_list)
    [ -n "$zombies" ] || break
  done
  if [ -n "$zombies" ]; then
    echo "FAIL: zombies left 10 s after their parent exited:" >&2
    echo "$zombies" >&2
    exit 1
  fi
  echo "ok: no zombies"
  # The reaper must still pass `docker stop` on to kwnt, which stops on SIGTERM
  start=$(date +%s)
  docker stop -t 30 "$name" > /dev/null
  [ $(( $(date +%s) - start )) -lt 15 ] || { echo "FAIL: docker stop took $(( $(date +%s) - start )) s" >&2; exit 1; }
  echo "ok: docker stop took $(( $(date +%s) - start )) s"
}

case "${1:-}" in
  composes) composes ;;
  image) image "${2:-}" ;;
  *) sed -n '2,11p' "$0" >&2; exit 2 ;;
esac
