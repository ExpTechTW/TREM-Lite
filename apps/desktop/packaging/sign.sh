#!/usr/bin/env bash
# Signs the packages that the app updates itself with: <package>.sig beside
# each, which src/updater checks against TREM_UPDATER_PUBKEY.
#
#   TAURI_SIGNING_PRIVATE_KEY=… TAURI_SIGNING_PRIVATE_KEY_PASSWORD=… \
#     apps/desktop/packaging/sign.sh apps/desktop/target/dist
#
# The signer is the command line tool of Tauri, which the app was built with
# once. Keys and signatures are minisign's in its wrapping, and with its tool
# the key pair made then goes on being good. Nothing of it is in the app.
set -euo pipefail

dist="${1:?usage: sign.sh <directory>}"
: "${TAURI_SIGNING_PRIVATE_KEY:?the updater key is not set, see docs/release.md}"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}"

shopt -s nullglob
for package in "$dist"/*.deb "$dist"/*.app.tar.gz "$dist"/*-setup.exe; do
  bunx @tauri-apps/cli@2.13.1 signer sign "$package" >/dev/null
  test -s "$package.sig"
  echo "signed $(basename "$package")"
done
