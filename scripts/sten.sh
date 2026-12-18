#!/usr/bin/env bash
# Pin the attested archive, not a checksum fetched alongside it.
set -euo pipefail

version=v0.2.0
case "$(uname -s)-$(uname -m)" in
  Darwin-arm64)
    asset=sten-macos-arm64.tar.gz
    checksum=(shasum -a 256)
    sha=7bbb58d8a025b32ac4b2dbb0eb2ad05a36c576f55ed08665eac43c4088509f27
    ;;
  Linux-x86_64)
    asset=sten-linux-x64.tar.gz
    checksum=(sha256sum)
    sha=ee27c6d47a51b85446cbd26cdcc2d5d77d2bf77e93f1c1a74ba306835b635b14
    ;;
  Linux-aarch64) exit 0 ;; # No Sten release for Linux ARM yet.
  *) echo "No Sten release for this platform" >&2; exit 1 ;;
esac
cache="target/$version-$asset"
dest=${1:-target}

mkdir -p target
work=$(mktemp -d target/sten.XXXXXXXX)
trap 'rm -rf "$work"' EXIT

archive=$cache
if [[ ! -f "$archive" ]]; then
  archive="$work/$asset"
  curl -fsSL --retry 3 "https://github.com/iyazerski/sten/releases/download/$version/$asset" -o "$archive"
fi
echo "$sha  $archive" | "${checksum[@]}" -c -
tar -xzf "$archive" -C "$work" sten NOTICES.txt
if [[ "$archive" != "$cache" ]]; then
  mv "$archive" "$cache"
fi
mv "$work/sten" "$dest/sten"
mv "$work/NOTICES.txt" "$dest/sten-notices.txt"
