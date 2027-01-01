#!/usr/bin/env bash
# The .deb. Called by packaging/build.sh.
set -euo pipefail

target="$1" version="$2" program="$3" dist="$4"
case "$target" in
x86_64-*) arch=amd64 ;;
aarch64-*) arch=arm64 ;;
*)
  echo "no .deb for $target" >&2
  exit 1
  ;;
esac

root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"

install -D -m 755 "$program" "$root/usr/bin/trem-lite"
install -D -m 644 packaging/linux/trem-lite.desktop "$root/usr/share/applications/trem-lite.desktop"
for size in 32 128 256 512; do
  case "$size" in
  256) icon='128x128@2x.png' ;;
  512) icon=icon.png ;;
  *) icon="${size}x$size.png" ;;
  esac
  install -D -m 644 "icons/$icon" "$root/usr/share/icons/hicolor/${size}x$size/apps/trem-lite.png"
done
install -D -m 644 ../../LICENSE "$root/usr/share/doc/trem-lite/copyright"

# A snapshot, 26.1.0-26w39a, precedes its release for dpkg as for the updater:
# `~` sorts before the end of a version, `-` after it.
debian="${version/-/\~}"

# The first line is what the program is linked with. The rest it loads by name
# as it needs them: OpenGL, the window on X11 or on Wayland, and its keyboard.
mkdir -p "$root/DEBIAN"
cat >"$root/DEBIAN/control" <<EOF
Package: trem-lite
Version: $debian
Architecture: $arch
Maintainer: ExpTechTW <ExpTech.tw@gmail.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: libc6 (>= 2.35), libgcc-s1, libasound2 | libasound2t64,
 libgl1, libegl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6,
 libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1
Recommends: speech-dispatcher, xdg-utils, policykit-1 | polkitd
Section: utils
Priority: optional
Homepage: https://github.com/ExpTechTW/TREM-Lite
Description: Taiwan Real-time Earthquake Monitoring
 TREM (Taiwan Real-time Earthquake Monitoring) provides real-time earthquake
 information and earthquake early warnings.
EOF

dpkg-deb --root-owner-group -Zxz -z6 --build "$root" "$dist/TREM-Lite_${version}_$arch.deb"
