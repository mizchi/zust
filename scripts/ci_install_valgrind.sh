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
# The Ubuntu runner has extra package repositories. Valgrind and libc6-dbg
# both come from the Ubuntu archive and can use its indexes independently.
apt_options=()
if [[ -r /etc/apt/sources.list.d/ubuntu.sources ]]; then
  apt_options=(-o Dir::Etc::sourcelist=/etc/apt/sources.list.d/ubuntu.sources -o Dir::Etc::sourceparts=-)
fi
sudo apt-get "${apt_options[@]}" -o APT::Get::List-Cleanup=false update
sudo apt-get "${apt_options[@]}" install -y --no-install-recommends "${packages[@]}"
if [[ ${1:-} == --refresh ]]; then
  exit 0
fi
mkdir -p ~/apt-debs
cp /var/cache/apt/archives/*.deb ~/apt-debs/ || true
