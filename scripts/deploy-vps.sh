#!/bin/sh
# Purpose: Build the Relay binary on the VPS with Kiri Forge and swap it into the running stack.
# Caller: Operators on a workstation, `bun run deploy:vps` or `sh scripts/deploy-vps.sh [git-ref]`.
# Dependencies: git, ssh access to the VPS, Docker, Kiri Forge (kfg) and bun on the VPS.
# Main functions: Ship a source archive, guard on free memory, build, keep the previous binary, restart, health check.
# Side effects: Replaces /data/relay/relay on the VPS (previous copy at relay.prev) and restarts the relay container.
set -eu

ref=${1:-HEAD}
host=${RELAY_VPS_HOST:-vps-circleit}
jobs=${CARGO_BUILD_JOBS:-4}
min_free_mb=${RELAY_BUILD_MIN_FREE_MB:-3000}
stack=${RELAY_VPS_STACK:-/home/circleit/developments/config-docker/orchestrator/relay}

case "$jobs$min_free_mb" in *[!0-9]*) echo 'CARGO_BUILD_JOBS and RELAY_BUILD_MIN_FREE_MB must be numbers' >&2; exit 2 ;; esac
case "$stack" in /*) ;; *) echo 'RELAY_VPS_STACK must be an absolute path' >&2; exit 2 ;; esac
case "$stack" in *[!A-Za-z0-9/._-]*) echo 'RELAY_VPS_STACK has unsupported characters' >&2; exit 2 ;; esac

cd "$(git rev-parse --show-toplevel)"
rev=$(git rev-parse --short "$ref")
run() { ssh -o ControlMaster=no -o ControlPath=none -o BatchMode=yes "$host" "$@"; }

echo "shipping $rev to $host"
git archive --format=tar.gz "$ref" | run 'rm -rf "$HOME/.cache/relay-build/src" && mkdir -p "$HOME/.cache/relay-build/src" && tar -xzf - -C "$HOME/.cache/relay-build/src"'

run sh -s -- "$jobs" "$min_free_mb" "$stack" <<'REMOTE'
set -eu
jobs=$1 min_free_mb=$2 stack=$3
export PATH="$HOME/.local/bin:$HOME/.bun/bin:/usr/local/bin:$PATH"
build=$HOME/.cache/relay-build

free_mb=$(awk '/^MemAvailable:/ {print int($2 / 1024)}' /proc/meminfo)
if [ "$free_mb" -lt "$min_free_mb" ]; then
  echo "only ${free_mb} MB of memory available, need ${min_free_mb} MB. Nothing was changed." >&2
  exit 3
fi
echo "building with $jobs jobs (${free_mb} MB available)"

cd "$build/src"
rm -rf "$build/out"
nice -n 10 kfg build --standalone --quiet --file docker/Dockerfile --target binary \
  --build-arg "CARGO_BUILD_JOBS=$jobs" --output "type=local,dest=$build/out" . >/dev/null
test -s "$build/out/relay"

install -m 755 "$build/out/relay" /data/relay/relay.new
[ -f /data/relay/relay ] && cp -p /data/relay/relay /data/relay/relay.prev
mv /data/relay/relay.new /data/relay/relay

cd "$stack"
bun run restart >/dev/null 2>&1
state=starting
i=0
while [ "$i" -lt 30 ]; do
  state=$(docker inspect relay --format '{{.State.Health.Status}}' 2>/dev/null || echo missing)
  [ "$state" = healthy ] && break
  i=$((i + 1))
  sleep 2
done
echo "sha256 $(sha256sum /data/relay/relay | cut -c1-64)"
echo "health $state"
if [ "$state" != healthy ]; then
  echo 'Relay did not become healthy. Restore with: cp -p /data/relay/relay.prev /data/relay/relay && bun run restart' >&2
  exit 4
fi
REMOTE
