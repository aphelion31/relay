#!/usr/bin/env bash
# Purpose: Cut a work branch from the latest origin/develop.
# Caller: Developers and agents starting new work.
# Dependencies: bash, git, scripts/check-branch.sh.
# Main functions: Pick the next RLY number, validate the name, switch to the new branch.
# Side effects: Fetches origin and creates a local branch.
#   scripts/new-branch.sh feat-qris-refund            -> RLY-<next>/feat-qris-refund
#   scripts/new-branch.sh RLY-002/fix-retry-backoff   -> as given
set -euo pipefail
arg=${1:?usage: scripts/new-branch.sh <type>-<description> | RLY-NNN/<type>-<description>}
if [[ -n "$(git status --porcelain)" ]]; then
  echo "✖ Working tree is not clean. Commit or stash first." >&2
  exit 1
fi
git fetch --prune origin
if [[ "$arg" == RLY-* ]]; then
  name=$arg
else
  last=$({ git branch -a; git log -n 200 --format=%s origin/develop 2>/dev/null || true; } | grep -oE 'RLY-[0-9]+' | sed 's/RLY-//' | sort -n | tail -1 || true)
  next=$(printf '%03d' $(( 10#${last:-0} + 1 )))
  name="RLY-$next/$arg"
fi
"$(dirname "$0")/check-branch.sh" "$name"
git switch -c "$name" origin/develop
echo "✔ On $name (from origin/develop)"
