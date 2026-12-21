#!/usr/bin/env sh
# Install, update, or uninstall Piron for the current Linux user.
#
# Install or update:
#   curl -fsSL https://iyazerski.github.io/piron/install.sh | sh
# Uninstall:
#   curl -fsSL https://iyazerski.github.io/piron/install.sh | sh -s -- --uninstall
set -eu

repo="iyazerski/piron"
prefix="${PIRON_PREFIX:-$HOME/.local}"
version="${PIRON_VERSION:-}"
archive="${PIRON_ARCHIVE:-}"
action="install"

usage() {
  cat <<'EOF'
Usage: install.sh [options]

Options:
  --version <ver>   Install a specific release version (e.g. 0.6.1)
  --prefix <dir>    Install prefix (default: $HOME/.local)
  --uninstall       Remove Piron installed under the prefix
  -h, --help        Show this help message
EOF
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --uninstall)
      action="uninstall"
      shift
      ;;
    --version)
      [ "$#" -ge 2 ] || { echo "Missing value for --version" >&2; exit 2; }
      version="$2"
      shift 2
      ;;
    --prefix)
      [ "$#" -ge 2 ] || { echo "Missing value for --prefix" >&2; exit 2; }
      prefix="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

case "$(uname -s)" in
  Linux) ;;
  Darwin)
    echo "This installer is for Linux. On macOS, download Piron.dmg or run: brew install --cask iyazerski/tap/piron" >&2
    exit 1
    ;;
  *)
    echo "Unsupported operating system: $(uname -s)" >&2
    exit 1
    ;;
esac

# Only this user's engine at this prefix, never other Piron builds.
engine_pids() {
  expected_bin=$(cd "$prefix/bin" 2>/dev/null && printf '%s/piron' "$(pwd -P)") || expected_bin="$prefix/bin/piron"
  for pid in $(pgrep -u "$(id -u)" -x piron 2>/dev/null || true); do
    exe=$(readlink "/proc/$pid/exe" 2>/dev/null || true)
    [ "${exe% (deleted)}" = "$expected_bin" ] || continue
    arg=$(tr '\0' '\n' <"/proc/$pid/cmdline" 2>/dev/null | awk 'NR == 2 {print; exit}')
    [ "$arg" = engine ] && printf '%s\n' "$pid"
  done
  return 0
}

stop_engine() {
  pids=$(engine_pids)
  if [ -n "$pids" ]; then
    # Intentional word splitting: each item is a PID from /proc.
    # shellcheck disable=SC2086
    kill $pids 2>/dev/null || true
    for attempt in $(seq 1 30); do
      [ -z "$(engine_pids)" ] && break
      if [ "$attempt" -eq 30 ]; then
        echo "The running Piron engine didn't stop in time. Try again once active chats finish." >&2
        exit 1
      fi
      sleep 1
    done
  fi
}

refresh_desktop_caches() {
  if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$prefix/share/applications" ]; then
    update-desktop-database -q "$prefix/share/applications" 2>/dev/null || true
  fi
  if command -v gtk-update-icon-cache >/dev/null 2>&1 && [ -d "$prefix/share/icons/hicolor" ]; then
    gtk-update-icon-cache -q -t -f "$prefix/share/icons/hicolor" 2>/dev/null || true
  fi
}

# Quote Exec= per the freedesktop Desktop Entry spec when the path has special characters.
desktop_exec() {
  case "$1" in
    *[[:space:]]*|*\"*|*\'*|*\$*|*\`*|*\\*)
      escaped=$(printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g; s/\$/\\$/g; s/`/\\`/g')
      printf '"%s"' "$escaped"
      ;;
    *)
      printf '%s' "$1"
      ;;
  esac
}

if [ "$action" = "uninstall" ]; then
  stop_engine
  rm -f \
    "$prefix/bin/piron" \
    "$prefix/share/applications/dev.iyazerski.piron.desktop" \
    "$prefix/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg" \
    "$prefix/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png"
  rm -rf "$prefix/share/piron"
  refresh_desktop_caches
  state_dir="${XDG_STATE_HOME:-$HOME/.local/state}/piron"
  echo "Removed Piron from $prefix."
  echo "Kept your Piron state ($state_dir) and pi chats (~/.pi/agent)."
  exit 0
fi

case "$(uname -m)" in
  x86_64|amd64) arch="x86_64" ;;
  aarch64|arm64) arch="aarch64" ;;
  *)
    echo "Unsupported Linux architecture: $(uname -m). Piron supports x86_64 and aarch64." >&2
    exit 1
    ;;
esac

version="${version#v}"
asset="piron-linux-${arch}.tar.gz"
if [ -n "$version" ]; then
  url="https://github.com/${repo}/releases/download/v${version}/${asset}"
else
  url="https://github.com/${repo}/releases/latest/download/${asset}"
fi

mkdir -p "$prefix/bin" "$prefix/share"
work=$(mktemp -d "$prefix/.piron-install.XXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 1' HUP INT TERM

if [ -n "$archive" ]; then
  tar -xzf "$archive" -C "$work"
else
  if ! command -v curl >/dev/null 2>&1; then
    echo "curl is required to download Piron." >&2
    exit 1
  fi
  echo "Downloading $asset..."
  curl -fsSL --proto '=https' --tlsv1.2 --retry 3 "$url" -o "$work/$asset"
  tar -xzf "$work/$asset" -C "$work"
fi

new="$work/piron"
if [ ! -x "$new/bin/piron" ] || [ ! -d "$new/share/piron" ]; then
  echo "The downloaded archive is missing Piron files." >&2
  exit 1
fi

installed_version=$("$new/bin/piron" --version)
if [ -n "$version" ] && [ "$installed_version" != "$version" ]; then
  echo "Downloaded version ($installed_version) does not match requested version ($version)." >&2
  exit 1
fi

stop_engine

# Stage backups on the same filesystem so rollback is atomic if replacement fails.
restore() {
  status=$?
  if [ "$status" -ne 0 ]; then
    if [ -e "$work/old-bin" ]; then mv -f "$work/old-bin" "$prefix/bin/piron"; fi
    if [ -d "$work/old-share" ]; then
      rm -rf "$prefix/share/piron"
      mv "$work/old-share" "$prefix/share/piron"
    fi
  fi
  rm -rf "$work"
  exit "$status"
}
if [ -e "$prefix/bin/piron" ]; then cp -p "$prefix/bin/piron" "$work/old-bin"; fi
trap restore EXIT
if [ -d "$prefix/share/piron" ]; then mv "$prefix/share/piron" "$work/old-share"; fi
mv "$new/share/piron" "$prefix/share/piron"
mv -f "$new/bin/piron" "$prefix/bin/piron"

if [ -f "$new/share/applications/dev.iyazerski.piron.desktop" ]; then
  mkdir -p "$prefix/share/applications"
  exec_cmd=$(desktop_exec "$prefix/bin/piron")
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      Exec=*) printf 'Exec=%s\n' "$exec_cmd" ;;
      *) printf '%s\n' "$line" ;;
    esac
  done <"$new/share/applications/dev.iyazerski.piron.desktop" \
    >"$prefix/share/applications/dev.iyazerski.piron.desktop"
fi

if [ -f "$new/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg" ]; then
  mkdir -p "$prefix/share/icons/hicolor/scalable/apps"
  cp "$new/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg" \
    "$prefix/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg"
fi

if [ -f "$new/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png" ]; then
  mkdir -p "$prefix/share/icons/hicolor/512x512/apps"
  cp "$new/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png" \
    "$prefix/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png"
fi

refresh_desktop_caches

echo "Installed Piron $installed_version to $prefix/bin/piron."
case ":${PATH:-}:" in
  *":$prefix/bin:"*) ;;
  *)
    echo "Add $prefix/bin to your PATH to run 'piron' from a terminal:"
    echo "  export PATH=\"$prefix/bin:\$PATH\""
    ;;
esac
