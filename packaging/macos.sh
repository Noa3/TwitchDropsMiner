#!/bin/bash
# Creates a disk image with the application: packaging/macos.sh <executable> <output.dmg>
set -euo pipefail
cd "$(dirname "$0")/.."
version="$(sed -n 's/^version = "\([0-9.]*\).*/\1/p' Cargo.toml | head -n 1)"
folder="$(mktemp -d)"
app="$folder/image/Twitch Drops Miner.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$folder/icon.iconset"
install -m 755 "$1" "$app/Contents/MacOS/TwitchDropsMiner"
cp LICENSE "$app/Contents/Resources/"
sed "s/VERSION/$version/" packaging/Info.plist > "$app/Contents/Info.plist"
for size in 16 32 128 256; do
  sips -z $size $size assets/icon.png --out "$folder/icon.iconset/icon_${size}x${size}.png" > /dev/null
done
iconutil -c icns "$folder/icon.iconset" -o "$app/Contents/Resources/icon.icns"
# Apple Silicon only runs signed code. There's no developer certificate, so it's signed locally.
codesign --force --sign - "$app"
ln -s /Applications "$folder/image/Applications"
hdiutil create -quiet -volname "Twitch Drops Miner" -srcfolder "$folder/image" -ov -format UDZO "$2"
