#!/usr/bin/env bash
# Builds the desktop app for one target and packs it for its system:
#
#   apps/desktop/packaging/build.sh <rust-target>
#
# into apps/desktop/target/dist, under the names that
# tool/release/rename-release-assets.mjs knows:
#
#   Linux    TREM-Lite_<version>_<amd64|arm64>.deb
#   macOS    TREM-Lite_<version>_<x64|aarch64>.dmg, TREM-Lite_<x64|aarch64>.app.tar.gz
#   Windows  TREM-Lite_<version>_<x64|arm64|x86>-setup.exe
#
# The version is Cargo.toml's (tool/release/version.sh --write stamps it). What
# the app updates itself from is given in the environment, see src/updater:
# TREM_UPDATER_ENDPOINT and TREM_UPDATER_PUBKEY. Packages are signed by
# packaging/sign.sh, macOS bundles in macos/pack.sh.
set -euo pipefail

target="${1:?usage: build.sh <rust-target>}"
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$here/.."

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)"
dist="target/dist"
mkdir -p "$dist"

cargo build --release --locked --target "$target"
built="target/$target/release"

case "$target" in
*-linux-*) bash packaging/linux/pack.sh "$target" "$version" "$built/trem-lite" "$dist" ;;
*-apple-*) bash packaging/macos/pack.sh "$target" "$version" "$built/trem-lite" "$dist" ;;
*-windows-*) bash packaging/windows/pack.sh "$target" "$version" "$built/trem-lite.exe" "$dist" ;;
*)
  echo "no package for $target" >&2
  exit 1
  ;;
esac
ls -l "$dist"
