#!/usr/bin/env sh
# Non-interactive pi install run by Piron after the user confirms.
# Installs standalone Node.js 22.x if Node 22.19+ and npm aren't already available,
# then runs pi's official installer (https://pi.dev/install.sh).
set -eu

if ! command -v curl >/dev/null 2>&1; then
  echo "curl is required to install pi." >&2
  exit 1
fi

download() {
  curl -fSL --connect-timeout 15 --speed-limit 1024 --speed-time 30 --max-time 240 "$@"
}

node_base="${XDG_DATA_HOME:-$HOME/.local/share}/pi-node"
if [ -d "$node_base/current/bin" ]; then
  PATH="$node_base/current/bin:$PATH"
fi
for dir in /opt/homebrew/bin /usr/local/bin "$HOME/.local/bin"; do
  case ":$PATH:" in
    *":$dir:"*) ;;
    *) [ -d "$dir" ] && PATH="$PATH:$dir" ;;
  esac
done
export PATH

on_windows_drive() {
  command -v wslpath >/dev/null 2>&1 || return 1
  case "$(wslpath -w "$1" 2>/dev/null || true)" in
    [A-Za-z]:\\*) return 0 ;;
  esac
  return 1
}

node_ok() {
  node_bin=$(command -v node 2>/dev/null || true)
  npm_bin=$(command -v npm 2>/dev/null || true)
  [ -n "$node_bin" ] && [ -n "$npm_bin" ] || return 1
  if on_windows_drive "$node_bin" || on_windows_drive "$npm_bin"; then
    return 1
  fi
  "$node_bin" -e 'const [maj, min] = process.versions.node.split(".").map(Number); process.exit(maj > 22 || (maj === 22 && min >= 19) ? 0 : 1)' >/dev/null 2>&1
}

work=$(mktemp -d "${TMPDIR:-/tmp}/piron-pi-install.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM

install_node() {
  case "$(uname -s)" in
    Darwin) platform=darwin ;;
    Linux) platform=linux ;;
    *)
      echo "Unsupported operating system for Node.js install: $(uname -s)" >&2
      return 1
      ;;
  esac
  case "$(uname -m)" in
    x86_64|amd64) arch=x64 ;;
    arm64|aarch64) arch=arm64 ;;
    *)
      echo "Unsupported CPU architecture for Node.js install: $(uname -m)" >&2
      return 1
      ;;
  esac

  base_url="https://nodejs.org/dist/latest-v22.x"
  mkdir -p "$node_base"

  echo "Piron: Resolving Node.js 22 for $platform-$arch..."
  download -sS "$base_url/SHASUMS256.txt" -o "$work/SHASUMS256.txt"
  archive=$(awk -v suffix="-$platform-$arch.tar.gz" '
    index($2, "node-v") == 1 && length($2) >= length(suffix) && substr($2, length($2) - length(suffix) + 1) == suffix { print $2; exit }
  ' "$work/SHASUMS256.txt")
  if [ -z "$archive" ]; then
    echo "No Node.js 22 archive found for $platform-$arch." >&2
    return 1
  fi

  echo "Piron: Downloading Node.js 22..."
  download --progress-bar "$base_url/$archive" -o "$work/$archive" 2>&1
  echo "Piron: Verifying Node.js..."
  awk -v file="$archive" '$2 == file { print }' "$work/SHASUMS256.txt" >"$work/checksum.txt"
  if [ ! -s "$work/checksum.txt" ]; then
    echo "Missing SHA-256 checksum for $archive." >&2
    return 1
  fi
  if command -v sha256sum >/dev/null 2>&1; then
    (cd "$work" && sha256sum -c checksum.txt)
  elif command -v shasum >/dev/null 2>&1; then
    (cd "$work" && shasum -a 256 -c checksum.txt)
  else
    echo "Neither sha256sum nor shasum is available to verify Node.js." >&2
    return 1
  fi

  node_name=${archive%.tar.gz}
  mkdir -p "$work/extract"
  echo "Piron: Extracting Node.js..."
  tar -xzf "$work/$archive" -C "$work/extract"
  rm -rf "$node_base/$node_name"
  mv "$work/extract/$node_name" "$node_base/$node_name"
  rm -f "$node_base/current"
  ln -s "$node_base/$node_name" "$node_base/current"
  PATH="$node_base/current/bin:$PATH"
  export PATH
}

echo "Piron: Checking Node.js and npm..."
if ! node_ok; then
  install_node
  if ! node_ok; then
    echo "Node.js 22.19+ was installed, but node and npm still couldn't run." >&2
    exit 1
  fi
fi

echo "Piron: Downloading pi installer..."
download -sS https://pi.dev/install.sh -o "$work/pi-install.sh"
echo "Piron: Running pi's installer..."
sh "$work/pi-install.sh" </dev/null
echo "Piron: Checking pi's version..."

agent_dir="${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}"
pi_bin=""
if [ -x "$agent_dir/bin/pi" ]; then
  pi_bin="$agent_dir/bin/pi"
elif found=$(command -v pi 2>/dev/null) && ! on_windows_drive "$found"; then
  pi_bin="$found"
fi

if [ -z "$pi_bin" ]; then
  echo "pi finished installing, but the pi executable wasn't found." >&2
  exit 1
fi

"$pi_bin" --version >/dev/null
