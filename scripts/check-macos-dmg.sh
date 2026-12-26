#!/usr/bin/env bash
# Check a built .dmg without launching the app: it mounts, holds one .app with a valid
# (ad-hoc) signature, the expected version and icon, and an /Applications link to drag it to.
set -euo pipefail
dmg=${1:?usage: check-macos-dmg.sh <file.dmg> <version>}
version=${2:?usage: check-macos-dmg.sh <file.dmg> <version>}
mnt=$(mktemp -d)
hdiutil attach "$dmg" -nobrowse -readonly -noautoopen -mountpoint "$mnt" >/dev/null
trap 'hdiutil detach "$mnt" >/dev/null 2>&1 || true; rmdir "$mnt" 2>/dev/null || true' EXIT
app=$(echo "$mnt"/*.app)
plist="$app/Contents/Info.plist"
plutil -lint "$plist"
got=$(plutil -extract CFBundleShortVersionString raw "$plist")
[ "$got" = "$version" ] || { echo "dmg version $got, expected $version"; exit 1; }
[ -x "$app/Contents/MacOS/$(plutil -extract CFBundleExecutable raw "$plist")" ]
[ -s "$app/Contents/Resources/$(plutil -extract CFBundleIconFile raw "$plist").icns" ]
[ "$(readlink "$mnt/Applications")" = /Applications ]
codesign --verify --deep --strict "$app"
echo "check-macos-dmg: OK ($dmg)"
