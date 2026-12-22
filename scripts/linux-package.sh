#!/usr/bin/env bash
# Build Linux release artifacts (.tar.gz, .deb, .rpm) from a compiled piron binary.
set -euo pipefail

if [[ $# -ne 4 ]]; then
  echo "usage: $0 <binary> <version> <arch> <out-dir>" >&2
  exit 2
fi

binary=$1
version=$2
arch=$3
out=$4

nfpm_version=2.49.2
case "$arch" in
  x86_64)
    deb_arch=amd64
    nfpm_arch=amd64
    ;;
  aarch64)
    deb_arch=arm64
    nfpm_arch=arm64
    ;;
  *)
    echo "Unsupported Linux architecture: $arch" >&2
    exit 1
    ;;
esac

case "$(uname -m)" in
  x86_64)
    nfpm_asset="nfpm_${nfpm_version}_Linux_x86_64.tar.gz"
    nfpm_sha=494554fc9105c0bcea5c5e8e6cb9b4ac155ff5b22f27501c9e9e8d8803ca1c15
    ;;
  aarch64)
    nfpm_asset="nfpm_${nfpm_version}_Linux_arm64.tar.gz"
    nfpm_sha=c8fbda66464c76d0dff238ac6edbca5d818c14b333a10611f7dd9a492b7cefde
    ;;
  *)
    echo "Unsupported host architecture for packaging: $(uname -m)" >&2
    exit 1
    ;;
esac

ensure_nfpm() {
  if command -v nfpm >/dev/null 2>&1; then
    command -v nfpm
    return
  fi
  local bin="target/nfpm-${nfpm_version}/nfpm"
  if [[ -x "$bin" ]]; then
    printf '%s\n' "$bin"
    return
  fi
  mkdir -p "target/nfpm-${nfpm_version}"
  local tmp
  tmp=$(mktemp -d target/nfpm.XXXXXXXX)
  curl -fsSL --retry 3 \
    "https://github.com/goreleaser/nfpm/releases/download/v${nfpm_version}/${nfpm_asset}" \
    -o "$tmp/$nfpm_asset"
  echo "$nfpm_sha  $tmp/$nfpm_asset" | sha256sum -c - >&2
  tar -xzf "$tmp/$nfpm_asset" -C "$tmp" nfpm
  mv "$tmp/nfpm" "$bin"
  chmod 0755 "$bin"
  rm -rf "$tmp"
  printf '%s\n' "$bin"
}

mkdir -p "$out" target
work=$(mktemp -d target/linux-package.XXXXXXXX)
trap 'rm -rf "$work"' EXIT

stage="$work/piron"
share="$stage/share/piron"
mkdir -p \
  "$stage/bin" \
  "$share" \
  "$stage/share/applications" \
  "$stage/share/icons/hicolor/scalable/apps" \
  "$stage/share/icons/hicolor/512x512/apps"

install -m 0755 "$binary" "$stage/bin/piron"
install -m 0644 LICENSE THIRD_PARTY_LICENSES.md "$share/"
install -m 0644 assets/linux/dev.iyazerski.piron.desktop "$stage/share/applications/"
install -m 0644 site/icon.svg "$stage/share/icons/hicolor/scalable/apps/dev.iyazerski.piron.svg"
install -m 0644 site/icon.png "$stage/share/icons/hicolor/512x512/apps/dev.iyazerski.piron.png"

scripts/sten.sh "$share"
abs_share=$(cd "$share" && pwd)
(cd extensions && bun install --frozen-lockfile >/dev/null && bun run build "$abs_share/pi" >/dev/null)

tar -czf "$out/piron-linux-${arch}.tar.gz" -C "$work" piron

nfpm=$(ensure_nfpm)
abs_stage=$(cd "$stage" && pwd)
VERSION="$version" NFPM_ARCH="$nfpm_arch" STAGE="$abs_stage" \
  "$nfpm" package --config assets/linux/nfpm.yaml --packager deb --target "$out/piron-linux-${deb_arch}.deb"
VERSION="$version" NFPM_ARCH="$nfpm_arch" STAGE="$abs_stage" \
  "$nfpm" package --config assets/linux/nfpm.yaml --packager rpm --target "$out/piron-linux-${arch}.rpm"
