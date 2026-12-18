#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
binary="${1:-target/release/jetfetch}"
if [[ ! -x $binary ]]; then
  echo "Build first with cargo build --release --locked" >&2
  exit 1
fi
mkdir -p dist
engines="${2:-target/engines}"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/JetFetch.app"
icons="$work/JetFetch.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
install -m755 "$binary" "$app/Contents/MacOS/JetFetch"
notices="$app/Contents/Resources/Licenses"
mkdir -p "$notices"
cp packaging/{PHOSPHOR,LUCIDE,DEPENDENCIES}.txt "$notices/"
if [[ -d $engines ]]; then
  mkdir -p "$app/Contents/Helpers"
  cp -R "$engines/licenses/." "$notices/"
  for file in aria2c ffmpeg ffprobe; do
    install -m755 "$engines/$file" "$app/Contents/Helpers/$file"
    codesign -fs - "$app/Contents/Helpers/$file"
  done
fi
# The largest Retina icon needs all 1024 pixels of the original artwork.
for n in 16 32 128 256 512; do
  sips -s format png -z "$n" "$n" assets/mark.svg --out "$icons/icon_${n}x${n}.png" >/dev/null
  sips -s format png -z "$((2*n))" "$((2*n))" assets/mark.svg --out "$icons/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/JetFetch.icns"
version=$(awk -F'"' '/^version =/ {print $2;exit}' Cargo.toml)
cat >"$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>JetFetch</string>
<key>CFBundleExecutable</key><string>JetFetch</string>
<key>CFBundleIdentifier</key><string>app.jetfetch.JetFetch</string>
<key>CFBundleIconFile</key><string>JetFetch.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleLocalizations</key><array><string>en</string><string>zh-Hans</string><string>zh-Hant</string></array>
<key>NSHighResolutionCapable</key><true/>
<key>LSMinimumSystemVersion</key><string>12.0</string>
<key>CFBundleDocumentTypes</key><array><dict>
<key>CFBundleTypeName</key><string>BitTorrent</string>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>LSHandlerRank</key><string>Alternate</string>
<key>CFBundleTypeExtensions</key><array><string>torrent</string></array>
</dict></array>
<key>CFBundleURLTypes</key><array><dict>
<key>CFBundleTypeRole</key><string>Viewer</string>
<key>CFBundleURLName</key><string>app.jetfetch.magnet</string>
<key>CFBundleURLSchemes</key><array><string>magnet</string></array>
</dict></array>
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
# Replace only this script's own output, after the new bundle is signed.
if [[ -e dist/JetFetch.app ]]; then
  test "$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' dist/JetFetch.app/Contents/Info.plist)" = app.jetfetch.JetFetch
  mv dist/JetFetch.app "$work/previous.app"
fi
mv "$app" dist/
if [[ "${JETFETCH_DISTRIBUTION:-0}" != 1 ]]; then exit 0; fi
app=dist/JetFetch.app
for file in "$app"/Contents/{MacOS/JetFetch,Helpers/{aria2c,ffmpeg,ffprobe}}; do
    lipo -archs "$file" | grep -w arm64
    lipo -archs "$file" | grep -w x86_64
done
ditto -c -k --sequesterRsrc --keepParent "$app" dist/JetFetch-macOS-universal.zip
mkdir "$work/volume"
ditto "$app" "$work/volume/JetFetch.app"
ln -s /Applications "$work/volume/Applications"
hdiutil create -quiet -ov -volname "JetFetch" -srcfolder "$work/volume" -format UDZO dist/JetFetch-macOS-universal.dmg
hdiutil verify dist/JetFetch-macOS-universal.dmg
