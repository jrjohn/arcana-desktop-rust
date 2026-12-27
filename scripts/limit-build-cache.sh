#!/usr/bin/env bash
# Empties this workspace's target/ when it is larger than MAX_GB or its disk has less than
# MIN_FREE_GB free. Cargo never removes old artifacts, so on a CI agent the folder only grows.
# Windows has the same limit for its shared cache: scripts/limit-build-cache.ps1.
set -euo pipefail
max_kb=$(( ${MAX_GB:-40} * 1024 * 1024 ))
min_free_kb=$(( ${MIN_FREE_GB:-40} * 1024 * 1024 ))
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target="${root:?}/target"
[ -f "$root/Cargo.toml" ] || { echo "build cache: $root is not the workspace, nothing deleted" >&2; exit 1; }
[ ! -L "$target" ] || { echo "build cache: $target is a link, left alone"; exit 0; }
[ -d "$target" ] || { echo "build cache: no target/ yet"; exit 0; }

size_kb() { { du -sk "$target" 2>/dev/null || true; } | awk 'END { print $1 + 0 }'; }
free_kb() { df -Pk "$root" | awk 'NR == 2 { print $4 }'; }
gb() { awk -v kb="$1" 'BEGIN { printf "%.1f GB", kb / 1048576 }'; }

size=$(size_kb); free=$(free_kb)
echo "build cache: $target is $(gb "$size"), disk has $(gb "$free") free (limits: ${MAX_GB:-40} GB used, ${MIN_FREE_GB:-40} GB free)"
if [ "$size" -gt "$max_kb" ] || [ "$free" -lt "$min_free_kb" ]; then
  rm -rf "${root:?}/target" || echo "build cache: some files could not be deleted, going on"
  free=$(free_kb)
  echo "build cache: now $(gb "$(size_kb)"), disk has $(gb "$free") free"
  [ "$free" -ge "$min_free_kb" ] || echo "build cache: WARNING the disk is still low on space; something else is filling it"
fi
