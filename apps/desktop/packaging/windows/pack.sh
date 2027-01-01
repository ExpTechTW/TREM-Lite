#!/usr/bin/env bash
# The installer. Called by packaging/build.sh, on Windows or anywhere else that
# has NSIS.
set -euo pipefail

target="$1" version="$2" program="$3" dist="$4"
case "$target" in
x86_64-*) arch=x64 ;;
aarch64-*) arch=arm64 ;;
i686-*) arch=x86 ;;
*)
  echo "no installer for $target" >&2
  exit 1
  ;;
esac

makensis="$(command -v makensis || true)"
if [ -z "$makensis" ]; then
  makensis="/c/Program Files (x86)/NSIS/makensis.exe"
  [ -x "$makensis" ] || choco install nsis -y --no-progress
fi

# NSIS reads paths as from the script's directory; these are whole ones, and
# Windows' own where there is a tool to say them.
whole() {
  local path
  path="$(cd "$(dirname "$1")" && pwd)/$(basename "$1")"
  if command -v cygpath >/dev/null; then cygpath -w "$path"; else printf '%s' "$path"; fi
}

setup="$dist/TREM-Lite_${version}_$arch-setup.exe"
# The switches as `-D`: Git Bash would take `/D` for a path.
"$makensis" -V2 -WX -INPUTCHARSET UTF8 \
  "-DVERSION=$version" "-DNUMBER=${version%%-*}.0" "-DARCH=$arch" \
  "-DPROGRAM=$(whole "$program")" "-DICONS=$(whole icons)" "-DSETUP=$(whole "$setup")" \
  packaging/windows/installer.nsi
