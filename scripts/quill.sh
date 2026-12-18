#!/usr/bin/env bash
# Pin the attested archive, not a checksum fetched alongside it.
set -euo pipefail

version=v0.1.0
sha=a846da127c68df57359fc64616f242d8960c6a67e2bd9ceff96c3af228bdf5f1
asset=quill-speech-macos-arm64.tar.gz
cache="target/quill-$version.tar.gz"

mkdir -p target
work=$(mktemp -d target/quill.XXXXXXXX)
trap 'rm -rf "$work"' EXIT

archive=$cache
if [[ ! -f "$archive" ]]; then
  archive="$work/$asset"
  curl -fsSL --retry 3 "https://github.com/iyazerski/quill-speech/releases/download/$version/$asset" -o "$archive"
fi
echo "$sha  $archive" | shasum -a 256 -c -
tar -xzf "$archive" -C "$work" quill-speech NOTICES.txt
if [[ "$archive" != "$cache" ]]; then
  mv "$archive" "$cache"
fi
mv "$work/quill-speech" target/quill-speech
mv "$work/NOTICES.txt" target/quill-notices.txt
