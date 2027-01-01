#!/usr/bin/env bash
# The .app, the .dmg it is handed out in, and the archive the app updates
# itself from. Called by packaging/build.sh.
#
# With APPLE_CERTIFICATE (base64 of a .p12), APPLE_CERTIFICATE_PASSWORD and
# APPLE_SIGNING_IDENTITY the bundle is signed; with APPLE_ID, APPLE_PASSWORD and
# APPLE_TEAM_ID as well it is notarised. Without them it is signed ad hoc, which
# Apple silicon needs to run it at all.
set -euo pipefail

target="$1" version="$2" program="$3" dist="$4"
case "$target" in
x86_64-*) arch=x64 ;;
aarch64-*) arch=aarch64 ;;
*)
  echo "no bundle for $target" >&2
  exit 1
  ;;
esac

work="$(mktemp -d)"
keychain="$work/signing.keychain-db"
cleanup() {
  security delete-keychain "$keychain" 2>/dev/null || true
  rm -rf "$work"
}
trap cleanup EXIT

app="$work/dmg/TREM-Lite.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$program" "$app/Contents/MacOS/trem-lite"
cp icons/icon.icns "$app/Contents/Resources/icon.icns"
# The number before the snapshot's name: macOS takes digits and dots alone.
sed -e "s/@VERSION@/$version/" -e "s/@NUMBER@/${version%%-*}/" \
  packaging/macos/Info.plist >"$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"

identity=-
if [ -n "${APPLE_CERTIFICATE:-}" ] && [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  identity="$APPLE_SIGNING_IDENTITY"
  password="$(uuidgen)"
  printf '%s' "$APPLE_CERTIFICATE" | base64 --decode >"$work/certificate.p12"
  security create-keychain -p "$password" "$keychain"
  security unlock-keychain -p "$password" "$keychain"
  security import "$work/certificate.p12" -k "$keychain" \
    -P "${APPLE_CERTIFICATE_PASSWORD:-}" -T /usr/bin/codesign
  security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
  # Beside the ones searched already, which the runner's own tools need.
  security list-keychains -d user | tr -d ' "' |
    xargs security list-keychains -d user -s "$keychain"
fi

if [ "$identity" = - ]; then
  echo "no Apple certificate: signed ad hoc"
  codesign --force --sign - "$app"
else
  codesign --force --options runtime --timestamp --sign "$identity" "$app"
fi
codesign --verify --strict "$app"

if [ "$identity" != - ] && [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_PASSWORD:-}" ]; then
  ditto -c -k --keepParent "$app" "$work/notarise.zip"
  xcrun notarytool submit "$work/notarise.zip" --wait \
    --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "${APPLE_TEAM_ID:?}"
  xcrun stapler staple "$app"
fi

# Without the ._ files that tar would make of extended attributes.
COPYFILE_DISABLE=1 tar -C "$work/dmg" -czf "$dist/TREM-Lite_$arch.app.tar.gz" TREM-Lite.app

ln -s /Applications "$work/dmg/Applications"
dmg="$dist/TREM-Lite_${version}_$arch.dmg"
rm -f "$dmg"
hdiutil create -volname TREM-Lite -srcfolder "$work/dmg" -fs HFS+ -format UDZO "$dmg"
if [ "$identity" != - ]; then
  codesign --force --timestamp --sign "$identity" "$dmg"
fi
