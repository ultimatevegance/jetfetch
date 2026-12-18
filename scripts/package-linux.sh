#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(awk -F'"' '/^version =/ {print $2;exit}' Cargo.toml)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/deb/opt/jetfetch"
usr="$work/deb/usr"
mkdir -p "$app" "$usr/bin" "$usr/share/applications" "$usr/share/icons/hicolor/512x512/apps" "$work/deb/DEBIAN" dist
install -m755 target/release/jetfetch "$app/"
cp -R target/engines "$app/"
cp packaging/{PHOSPHOR,LUCIDE,DEPENDENCIES}.txt "$app/engines/licenses/"
cp assets/mark.png "$app/JetFetch.png"
chmod +x "$app"/engines/{aria2c,ffmpeg,ffprobe}
for binary in "$app"/{jetfetch,engines/aria2c,engines/ffmpeg,engines/ffprobe}; do
  ldd "$binary"
  if ldd "$binary" | grep 'not found'; then exit 1; fi
done
tar -C "$work/deb/opt" -czf dist/JetFetch-Linux-x86_64.tar.gz jetfetch
install -m644 packaging/JetFetch.desktop "$usr/share/applications/app.jetfetch.JetFetch.desktop"
install -m644 assets/mark.png "$usr/share/icons/hicolor/512x512/apps/app.jetfetch.JetFetch.png"
ln -s /opt/jetfetch/jetfetch "$usr/bin/jetfetch"
cat >"$work/deb/DEBIAN/control" <<EOF
Package: jetfetch
Version: $version
Architecture: amd64
Section: net
Priority: optional
Maintainer: JetFetch contributors <ultimatevegance@users.noreply.github.com>
Homepage: https://ultimatevegance.github.io/jetfetch/
Depends: libc6 (>= 2.39), libstdc++6, libgcc-s1, libgnutls30t64 | libgnutls30, libnettle8t64 | libnettle8, libgmp10, zlib1g, libexpat1, ca-certificates, libvulkan1, libfontconfig1, libxkbcommon0, libxkbcommon-x11-0, libxcb1, libwayland-client0, libasound2t64 | libasound2, libssl3t64 | libssl3, xdg-utils
Recommends: xdg-desktop-portal
Description: JetFetch native download manager
 Parallel file, video and BitTorrent downloads with a local queue.
EOF
chmod 755 "$work/deb" "$work/deb/DEBIAN"
dpkg-deb --build --root-owner-group "$work/deb" "dist/JetFetch-Linux-amd64.deb"
dpkg-deb --info dist/JetFetch-Linux-amd64.deb
