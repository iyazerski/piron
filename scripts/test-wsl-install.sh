#!/usr/bin/env sh
set -eu
binary=$(realpath "$1")
version=$("$binary" --version)
work=$(mktemp -d)
engine_pid=
cleanup() {
  if [ -n "$engine_pid" ]; then
    kill "$engine_pid" 2>/dev/null || true
    wait "$engine_pid" 2>/dev/null || true
  fi
  rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
mkdir -p "$work/payload/piron/bin" "$work/payload/piron/share/piron/pi" "$work/home/.pi/agent"
cp "$binary" "$work/payload/piron/bin/piron"
strip "$work/payload/piron/bin/piron"
cp target/sten target/sten-notices.txt "$work/payload/piron/share/piron/"
printf 'bundled extension\n' > "$work/payload/piron/share/piron/pi/extension.js"
printf '{"keep":"my pi settings"}\n' > "$work/home/.pi/agent/settings.json"
tar -czf "$work/engine.tar.gz" -C "$work/payload" piron

HOME="$work/home" sh -c "$(cat scripts/wsl-install.sh)" sh "$version" < "$work/engine.tar.gz"
share="$work/home/.local/share/piron"
test -s "$share/sten-notices.txt"
STEN_MODEL_DIR="$work/empty-models" "$share/sten" status | grep -Fx '{"installed":false}'
# An idle engine never calls pi. Stand in for that external executable at discovery only.
ln -s /bin/false "$work/home/.local/bin/pi"
HOME="$work/home" PIRON_DIR="$work/state" PI_CODING_AGENT_DIR="$work/home/.pi/agent" \
  "$work/home/.local/bin/piron" engine >"$work/engine.log" 2>&1 &
engine_pid=$!
for attempt in $(seq 1 100); do
  [ -S "$work/state/engine.sock" ] && break
  if [ "$attempt" -eq 100 ]; then cat "$work/engine.log"; exit 1; fi
  sleep 0.1
done
# The socket exists before startup and signal handling finish. Wait for an API response.
printf '{"id":"ready","call":"get_settings","args":{}}\n' | \
  HOME="$work/home" PIRON_DIR="$work/state" timeout 30 \
  "$work/home/.local/bin/piron" connect >"$work/ready.json"
jq -e '.id == "ready" and has("ok")' "$work/ready.json" >/dev/null
HOME="$work/home" sh -c "$(cat scripts/wsl-install.sh)" sh "$version" < "$work/engine.tar.gz"
wait "$engine_pid"
engine_pid=
test "$("$work/home/.local/bin/piron" --version)" = "$version"
cmp "$work/payload/piron/share/piron/pi/extension.js" "$work/home/.local/share/piron/pi/extension.js"
test "$(cat "$work/home/.pi/agent/settings.json")" = '{"keep":"my pi settings"}'
if HOME="$work/home" sh -c "$(cat scripts/wsl-install.sh)" sh 999.0.0 < "$work/engine.tar.gz"; then
  echo "Setup accepted a mismatched engine." >&2
  exit 1
fi
test "$("$work/home/.local/bin/piron" --version)" = "$version"
