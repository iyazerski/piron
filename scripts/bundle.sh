#!/usr/bin/env bash
# Keep a stable signing identity across builds or macOS resets microphone and speech grants.
set -euo pipefail

binary=$1
version=$2
out=$3

id=dev.iyazerski.piron
app="$out/Piron.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$binary" "$app/Contents/MacOS/piron"
cp assets/macos/Piron.icns "$app/Contents/Resources/Piron.icns"
cp LICENSE THIRD_PARTY_LICENSES.md "$app/Contents/Resources/"
# Piron's own pi extensions, one file each, which the engine loads into the chats it runs.
resources=$(cd "$app/Contents/Resources" && pwd)
(cd extensions && bun install --frozen-lockfile >/dev/null && bun run build "$resources/pi" >/dev/null)
sed -e "s/@VERSION@/$version/g" assets/macos/Info.plist >"$app/Contents/Info.plist"
sign_args=(--force --sign "${PIRON_SIGN_IDENTITY:--}" --identifier "$id")
if [ -n "${PIRON_SIGN_KEYCHAIN:-}" ]; then
  sign_args+=(--keychain "$PIRON_SIGN_KEYCHAIN")
fi
case "${PIRON_SIGN_IDENTITY:-}" in
  "Developer ID Application:"*)
    sign_args+=(--options runtime --timestamp --entitlements assets/macos/entitlements.plist)
    ;;
esac
codesign "${sign_args[@]}" "$app"
echo "$app"
