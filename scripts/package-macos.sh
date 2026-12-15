#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
binary="${1:-target/release/jetfetch}"
if [[ ! -x $binary ]]; then
  echo "Build first with cargo build --release --locked" >&2
  exit 1
fi
app="dist/JetFetch.app"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
icons="$work/JetFetch.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
cp "$binary" "$app/Contents/MacOS/JetFetch.new"
mv -f "$app/Contents/MacOS/JetFetch.new" "$app/Contents/MacOS/JetFetch"
sips -s format png assets/mark.svg --out "$work/mark.png" >/dev/null
for n in 16 32 128 256 512; do
  sips -z "$n" "$n" "$work/mark.png" --out "$icons/icon_${n}x${n}.png" >/dev/null
  sips -z "$((2*n))" "$((2*n))" "$work/mark.png" --out "$icons/icon_${n}x${n}@2x.png" >/dev/null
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
<key>NSPrincipalClass</key><string>NSApplication</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
ditto -c -k --sequesterRsrc --keepParent "$app" dist/JetFetch-macOS.zip
