#!/usr/bin/env bash
# Download the pinned linuxdeploy (builds the AppImage) to <dest> and verify its checksum.
# Used by scripts/package.sh and Dockerfile.ci (gui stage).
set -euo pipefail
dest=${1:?usage: install-linuxdeploy.sh <dest>}
tag=1-alpha-20251107-1
arch=$(uname -m)
case "$arch" in
x86_64) sha=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d ;;
aarch64) sha=620095110d693282b8ebeb244a95b5e911cf8f65f76c88b4b47d16ae6346fcff ;;
*) echo "no linuxdeploy for $arch" >&2; exit 1 ;;
esac
curl -fsSL -o "$dest" "https://github.com/linuxdeploy/linuxdeploy/releases/download/$tag/linuxdeploy-$arch.AppImage"
echo "$sha  $dest" | sha256sum -c -
chmod +x "$dest"
