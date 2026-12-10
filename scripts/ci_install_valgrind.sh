#!/usr/bin/env bash
# CI can reuse cached packages. KPI jobs refresh the package index so the planner and all measuring runners
# select dependencies from the same current archive during an image rollout.
set -euo pipefail
sudo rm -f /var/lib/man-db/auto-update # (no man-db index rebuild after the install)
packages=(valgrind)
if [[ ${1:-} == --refresh ]]; then
  # libc6-dbg depends on the matching libc6 version even if Valgrind is already installed.
  packages+=(libc6-dbg)
else
  shopt -s nullglob
  debs=(~/apt-debs/*.deb)
  if [ ${#debs[@]} -gt 0 ] && sudo apt-get install -y --no-install-recommends "${debs[@]}"; then
    exit 0
  fi
fi
sudo apt-get update
sudo apt-get install -y --no-install-recommends "${packages[@]}"
if [[ ${1:-} == --refresh ]]; then
  exit 0
fi
mkdir -p ~/apt-debs
cp /var/cache/apt/archives/*.deb ~/apt-debs/ || true
