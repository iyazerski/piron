#!/usr/bin/env bash
# Build the pinned worker without downloading any speech model.
set -euo pipefail

rev=24acf8bebe4c30ad311aa937020aa337760ca505
sha=15a7e614c08fae6b6a8c0abd960b75155f3e9baf7bfb01d5e2e4d9418f6bcbcc
dest="target/quill-$rev"
if [[ ! -x "$dest/quill-speech" ]]; then
  mkdir -p target
  work=$(mktemp -d target/quill.XXXXXXXX)
  trap 'rm -rf "$work"' EXIT
  curl -fsSL --retry 3 "https://github.com/iyazerski/quill-speech/archive/$rev.tar.gz" -o "$work/source.tar.gz"
  echo "$sha  $work/source.tar.gz" | shasum -a 256 -c -
  tar -xzf "$work/source.tar.gz" -C "$work" --strip-components=1
  "$work/build.sh"
  mkdir "$work/bin"
  cp "$work/.build/release/"{quill-speech,NOTICES.txt} "$work/bin/"
  mv "$work/bin" "$dest"
fi
cp "$dest/quill-speech" target/quill-speech
cp "$dest/NOTICES.txt" target/quill-notices.txt
