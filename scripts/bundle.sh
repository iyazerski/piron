#!/usr/bin/env bash
# Keep a stable signing identity across builds or macOS resets the microphone grant.
set -euo pipefail

binary=$1
version=$2
out=$3

id=dev.iyazerski.piron
app="$out/Piron.app"
rm -rf "$app"
scripts/quill.sh
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Helpers"
cp target/quill-speech "$app/Contents/Helpers/"
cp target/quill-notices.txt "$app/Contents/Resources/"
cp "$binary" "$app/Contents/MacOS/piron"
cp assets/macos/Piron.icns "$app/Contents/Resources/Piron.icns"
cp LICENSE THIRD_PARTY_LICENSES.md "$app/Contents/Resources/"
# Piron's own pi extensions, one file each, which the engine loads into the chats it runs.
resources=$(cd "$app/Contents/Resources" && pwd)
(cd extensions && bun install --frozen-lockfile >/dev/null && bun run build "$resources/pi" >/dev/null)
sed -e "s/@VERSION@/$version/g" assets/macos/Info.plist >"$app/Contents/Info.plist"
sign_args=(--force --sign "${PIRON_SIGN_IDENTITY:--}")
if [ -n "${PIRON_SIGN_KEYCHAIN:-}" ]; then
  sign_args+=(--keychain "$PIRON_SIGN_KEYCHAIN")
fi
if [[ "${PIRON_SIGN_IDENTITY:-}" == "Developer ID Application:"* ]]; then
  sign_args+=(--options runtime --timestamp)
fi
codesign "${sign_args[@]}" --identifier "$id.quill-speech" "$app/Contents/Helpers/quill-speech"
if [[ "${PIRON_SIGN_IDENTITY:-}" == "Developer ID Application:"* ]]; then
  sign_args+=(--entitlements assets/macos/entitlements.plist)
fi
codesign "${sign_args[@]}" --identifier "$id" "$app"
echo "$app"
