#!/usr/bin/env sh
set -eu

repo="iyazerski/piron"
asset="Piron.zip"
id="dev.iyazerski.piron"
# The checksum detects damage; this certificate authenticates releases. Keep it in sync with the updater.
leaf="38ce964ae937f26e1d64f7e4fa64cf417958d4ab"
team="78AKVJ55P3"
signer="=identifier \"$id\" and (certificate leaf = H\"$leaf\" or (anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] and certificate leaf[field.1.2.840.113635.100.6.1.13] and certificate leaf[subject.OU] = \"$team\"))"

case "$(uname -s)-$(uname -m)" in
  Darwin-arm64) os=macos ;;
  Linux-x86_64) os=linux asset="piron-linux-x86_64.tar.gz" ;;
  Linux-aarch64) os=linux asset="piron-linux-aarch64.tar.gz" ;;
  *)
    echo "Piron supports macOS on Apple silicon, and Linux on x86_64 or ARM64." >&2
    exit 1
    ;;
esac
has_pi() {
  command -v pi >/dev/null 2>&1 \
    || [ -x "${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}/bin/pi" ] \
    || [ -x "$HOME/.pi/agent/bin/pi" ] \
    || [ -x "$HOME/.local/bin/pi" ] \
    || [ -x "$HOME/.bun/bin/pi" ] \
    || [ -x "$HOME/.npm-global/bin/pi" ] \
    || [ -x "/opt/homebrew/bin/pi" ] \
    || [ -x "/usr/local/bin/pi" ]
}

ensure_pi() {
  if has_pi; then
    return 0
  fi
  if ( : <>/dev/tty ) 2>/dev/null; then
    printf "Piron needs pi to run agents, and pi isn't installed. Install pi now? [Y/n] " >/dev/tty
    IFS= read -r answer </dev/tty || answer=n
    case "$answer" in
      ""|y|Y|yes|YES)
        # Non-tty stdout skips pi's "Start pi now?" prompt so Piron finishes opening.
        pi_fifo="$install_tmp/pi.out"
        mkfifo "$pi_fifo"
        cat "$pi_fifo" &
        cat_pid=$!
        pi_status=0
        curl -fsSL https://pi.dev/install.sh | sh >"$pi_fifo" 2>&1 || pi_status=$?
        wait "$cat_pid"
        if [ "$pi_status" -ne 0 ]; then
          echo "You can also install pi from Piron after opening it." >&2
        fi
        return 0
        ;;
    esac
  fi
  echo "pi isn't installed yet. Open Piron to install it, or get it from https://pi.dev." >&2
}

if [ -n "${PIRON_VERSION:-}" ]; then
  download_url="https://github.com/$repo/releases/download/$PIRON_VERSION/$asset"
else
  download_url="https://github.com/$repo/releases/latest/download/$asset"
fi
install_tmp="$(mktemp -d)"
trap 'rm -rf "$install_tmp"' EXIT HUP INT TERM

echo "Downloading $asset..."
curl -fsSL "$download_url" -o "$install_tmp/$asset"

if [ "$os" = linux ]; then
  prefix="$HOME/.local"
  tar -xzf "$install_tmp/$asset" -C "$install_tmp"
  mkdir -p "$prefix/bin" "$prefix/share"
  # The running engine is the old version: stop it, and the next `piron` starts the new one.
  pkill -f "$prefix/bin/piron engine" 2>/dev/null || true
  rm -rf "$prefix/share/piron"
  mv "$install_tmp/piron/share/piron" "$prefix/share/piron"
  mv "$install_tmp/piron/bin/piron" "$prefix/bin/piron"
  echo "Piron is installed to $prefix/bin/piron."
  # The engine shares the binary with the app, so it needs the app's libraries too.
  missing="$(ldd "$prefix/bin/piron" 2>/dev/null | sed -n 's/^[[:space:]]*\([^ ]*\) => not found$/\1/p')"
  if [ -n "$missing" ]; then
    echo "Piron needs $(echo "$missing" | tr '\n' ' ')to run. Install them, for example with: sudo apt install libxkbcommon0" >&2
    exit 1
  fi
  ensure_pi
  if grep -qi microsoft /proc/version 2>/dev/null; then
    echo "In Windows, run Piron-Setup.exe from https://github.com/$repo/releases/latest, then open Piron from the Start menu."
  else
    echo "Run piron to open it."
  fi
  exit 0
fi

curl -fsSL "$download_url.sha256" -o "$install_tmp/$asset.sha256"
(cd "$install_tmp" && shasum -a 256 -c "$asset.sha256")
ditto -x -k "$install_tmp/$asset" "$install_tmp"
if ! codesign --verify --strict -R "$signer" "$install_tmp/Piron.app"; then
  echo "The download isn't signed by Piron's release certificate. Not installing it." >&2
  exit 1
fi

apps="/Applications"
if [ ! -w "$apps" ]; then
  apps="$HOME/Applications"
  mkdir -p "$apps"
fi

binary="$apps/Piron.app/Contents/MacOS/piron"
pkill -f "$binary" 2>/dev/null || true
i=0
while pgrep -qf "$binary" && [ $i -lt 150 ]; do
  sleep 0.1
  i=$((i + 1))
done
rm -rf "$apps/Piron.app"
mv "$install_tmp/Piron.app" "$apps/Piron.app"
xattr -dr com.apple.quarantine "$apps/Piron.app" 2>/dev/null || true

echo "Piron $(defaults read "$apps/Piron.app/Contents/Info" CFBundleShortVersionString) is installed to $apps/Piron.app"
ensure_pi
open "$apps/Piron.app"
echo "Piron is running. Press ⌃⌥Space for the quick window."
