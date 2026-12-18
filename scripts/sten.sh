#!/usr/bin/env bash
# Pin the attested archive, not a checksum fetched alongside it.
set -euo pipefail

version=v0.2.0
sha=7bbb58d8a025b32ac4b2dbb0eb2ad05a36c576f55ed08665eac43c4088509f27
asset=sten-macos-arm64.tar.gz
cache="target/sten-$version.tar.gz"

mkdir -p target
work=$(mktemp -d target/sten.XXXXXXXX)
trap 'rm -rf "$work"' EXIT

archive=$cache
if [[ ! -f "$archive" ]]; then
  archive="$work/$asset"
  curl -fsSL --retry 3 "https://github.com/iyazerski/sten/releases/download/$version/$asset" -o "$archive"
fi
echo "$sha  $archive" | shasum -a 256 -c -
tar -xzf "$archive" -C "$work" sten NOTICES.txt
if [[ "$archive" != "$cache" ]]; then
  mv "$archive" "$cache"
fi
mv "$work/sten" target/sten
mv "$work/NOTICES.txt" target/sten-notices.txt
