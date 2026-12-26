#!/usr/bin/env bash
# Installer + GUI smoke test (Linux, run inside the Dockerfile.ci `gui` stage): build the .deb
# and the AppImage, install the .deb with dpkg (which also checks its dependencies), start the
# installed app on X11 (Xvfb) and on Wayland (weston headless) and the AppImage on X11, let it
# present frames, grab the framebuffer
# (ARCANA_SMOKE_SCREENSHOT, see crates/arcana-app/src/smoke.rs), assert it is not blank and
# that the app exits cleanly. Screenshots land in smoke-out/.
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf dist
bash scripts/package.sh linux
sudo dpkg -i dist/*.deb
INSTALLED=/usr/bin/arcana-app
for f in packaging/*.desktop; do desktop-file-validate "/usr/share/applications/${f##*/}"; done
for f in packaging/*.png; do [ -s "/usr/share/icons/hicolor/256x256/apps/${f##*/}" ]; done
APPIMAGE=$(echo "$PWD"/dist/*.AppImage)
OUT="$PWD/smoke-out"; mkdir -p "$OUT"
export LIBGL_ALWAYS_SOFTWARE=1
check_log() { # name, home: the first start must log and must not log an error
  local logs; logs=$(find "$2" -path '*/logs/app.*' -type f)
  [ -n "$logs" ] || { echo "$1: no log file"; return 1; }
  # winit warns about the virtual displays (no XSETTINGS daemon, a 0 mm screen); nothing else may.
  # shellcheck disable=SC2086 # one path per word, all under mktemp
  if grep -hE ' (ERROR|WARN) ' $logs | grep -v ' WARN winit::platform_impl::linux::'; then echo "$1: errors in the log above"; return 1; fi
}
run_app() { # name, binary, then env assignments
  local name=$1 bin=$2; shift 2
  local home; home=$(mktemp -d)
  echo "== $name"
  set +e
  env HOME="$home" ARCANA_SMOKE_SCREENSHOT="$OUT/$name.ppm" "$@" timeout 180 "$bin" 2>"$OUT/$name.stderr"
  local rc=$?
  set -e
  cat "$OUT/$name.stderr"
  echo "$name exit code: $rc"
  [ "$rc" -eq 0 ] || return "$rc"
  convert "$OUT/$name.ppm" "$OUT/$name.png"
  local colours; colours=$(identify -format '%k' "$OUT/$name.png")
  echo "$name: $(identify -format '%wx%h' "$OUT/$name.png"), $colours colours"
  [ "$colours" -ge 16 ] || { echo "$name: blank frame"; return 1; }
  # Written before (or outside) the log file: a panic, or an error of a library.
  if grep -iE "^error|panicked" "$OUT/$name.stderr"; then echo "$name: errors on stderr"; return 1; fi
  check_log "$name" "$home"
}

# X11
Xvfb :99 -screen 0 1440x900x24 -nolisten tcp &
XPID=$!
for _ in $(seq 50); do [ -e /tmp/.X11-unix/X99 ] && break; sleep 0.1; done
run_app x11 "$INSTALLED" DISPLAY=:99 WAYLAND_DISPLAY= XDG_SESSION_TYPE=x11
# No FUSE in a container: the AppImage runtime unpacks itself instead of mounting.
run_app appimage "$APPIMAGE" APPIMAGE_EXTRACT_AND_RUN=1 DISPLAY=:99 WAYLAND_DISPLAY= XDG_SESSION_TYPE=x11
kill "$XPID" || true

# Wayland
export XDG_RUNTIME_DIR; XDG_RUNTIME_DIR=$(mktemp -d); chmod 700 "$XDG_RUNTIME_DIR"
weston --backend=headless-backend.so --use-pixman --width=1440 --height=900 --socket=wayland-smoke --idle-time=0 &
WPID=$!
for _ in $(seq 100); do [ -S "$XDG_RUNTIME_DIR/wayland-smoke" ] && break; sleep 0.1; done
run_app wayland "$INSTALLED" WAYLAND_DISPLAY=wayland-smoke DISPLAY= XDG_SESSION_TYPE=wayland WINIT_UNIX_BACKEND=wayland
kill "$WPID" || true
echo "gui-smoke: OK"
