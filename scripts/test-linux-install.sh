#!/usr/bin/env bash
# Verify Linux packaging (.tar.gz, .deb, .rpm) and site/install.sh end-to-end.
set -euo pipefail

binary=$(realpath "$1")
version=$("$binary" --version)
arch=$(uname -m)
case "$arch" in
  x86_64) deb_arch=amd64 ;;
  aarch64) deb_arch=arm64 ;;
  *) echo "Unsupported arch: $arch" >&2; exit 1 ;;
esac

work=$(mktemp -d)
engine_pid=
cleanup() {
  if [[ -n "$engine_pid" ]]; then
    kill "$engine_pid" 2>/dev/null || true
    wait "$engine_pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM

scripts/linux-package.sh "$binary" "$version" "$arch" "$work/dist"

tarball="$work/dist/piron-linux-${arch}.tar.gz"
deb="$work/dist/piron-linux-${deb_arch}.deb"
rpm="$work/dist/piron-linux-${arch}.rpm"

test -s "$tarball"
test -s "$deb"
test -s "$rpm"
# Verify RPM lead magic (0xedabeedb).
test "$(od -An -tx1 -N4 "$rpm" | tr -d ' \n')" = "edabeedb"

# Verify .deb metadata and payload.
dpkg-deb -I "$deb" | grep -q "Package: piron"
dpkg-deb -I "$deb" | grep -q "Version: $version"
dpkg-deb -I "$deb" | grep -q "libasound2t64 | libasound2"
dpkg-deb -I "$deb" | grep -q "libxkbcommon0"
deb_files=$(dpkg-deb -c "$deb")
grep -Fq "./usr/bin/piron" <<<"$deb_files"
grep -Fq "./usr/share/applications/dev.iyazerski.piron.desktop" <<<"$deb_files"
grep -Fq "./usr/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg" <<<"$deb_files"
grep -Fq "./usr/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png" <<<"$deb_files"
grep -Fq "./usr/share/piron/pi/" <<<"$deb_files"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate assets/linux/dev.iyazerski.piron.desktop
fi

# Verify fresh install with site/install.sh (including spaces in prefix).
prefix="$work/home/my prefix"
mkdir -p "$work/home/.pi/agent"
printf '{"keep":true}\n' >"$work/home/.pi/agent/settings.json"
HOME="$work/home" PIRON_PREFIX="$prefix" PIRON_ARCHIVE="$tarball" sh site/install.sh

test -x "$prefix/bin/piron"
test "$("$prefix/bin/piron" --version)" = "$version"
test -f "$prefix/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg"
test -f "$prefix/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png"
grep -Fq "Exec=\"$prefix/bin/piron\"" "$prefix/share/applications/dev.iyazerski.piron.desktop"

# Start engine, then verify upgrade stops it cleanly and keeps pi settings.
ln -s /bin/false "$prefix/bin/pi"
HOME="$work/home" PATH="$prefix/bin:$PATH" PIRON_DIR="$work/state" PI_CODING_AGENT_DIR="$work/home/.pi/agent" \
  "$prefix/bin/piron" engine >"$work/engine.log" 2>&1 &
engine_pid=$!
for attempt in $(seq 1 100); do
  [ -S "$work/state/engine.sock" ] && break
  if [ "$attempt" -eq 100 ]; then cat "$work/engine.log"; exit 1; fi
  sleep 0.1
done
# Wait for startup and signal handling to finish before checking upgrade stop.
printf '{"id":"ready","call":"get_settings","args":{}}\n' | \
  HOME="$work/home" PIRON_DIR="$work/state" timeout 30 \
  "$prefix/bin/piron" connect >"$work/ready.json"
jq -e '.id == "ready" and has("ok")' "$work/ready.json" >/dev/null
# Verify engine.lock records PID and version.
test "$(sed -n '1p' "$work/state/engine.lock")" = "$engine_pid"
test "$(sed -n '2p' "$work/state/engine.lock")" = "$version"

# Re-install over running engine.
HOME="$work/home" PIRON_PREFIX="$prefix" PIRON_ARCHIVE="$tarball" sh site/install.sh
wait "$engine_pid"
engine_pid=

# Verify uninstall removes Piron files and preserves state + pi settings.
HOME="$work/home" PIRON_PREFIX="$prefix" sh site/install.sh --uninstall
test ! -e "$prefix/bin/piron"
test ! -e "$prefix/share/piron"
test ! -e "$prefix/share/applications/dev.iyazerski.piron.desktop"
test ! -e "$prefix/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg"
test ! -e "$prefix/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png"
test "$(cat "$work/home/.pi/agent/settings.json")" = '{"keep":true}'
