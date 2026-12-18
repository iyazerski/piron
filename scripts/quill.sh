#!/usr/bin/env bash
# Build the pinned worker without downloading any speech model.
set -euo pipefail

rev=a1d7c6e0bbea65c47b9acb877ea8cde256900567
sha=0d14d1a28bc8104dadbc0baed1b13ac231a13d4a192a6838eaf0b85390d16f75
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
