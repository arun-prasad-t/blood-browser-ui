#!/bin/sh
# Packs the two macOS builds into dist/ as one app for Apple silicon and Intel.
set -eu
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app="target/package/Bloodkite.app"
rm -rf target/package
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" dist
lipo -create -output "$app/Contents/MacOS/bloodkite" \
  target/aarch64-apple-darwin/release/bloodkite target/x86_64-apple-darwin/release/bloodkite
sed "s/VERSION/$version/" desktop/package/Info.plist > "$app/Contents/Info.plist"
sh desktop/package/blood.sh macos-arm64 "$app/Contents/Resources"
cp desktop/assets/AtkinsonHyperlegibleNext-OFL.txt "$app/Contents/Resources/FONT-LICENCE.txt"

icons=target/package/icon.iconset
mkdir -p "$icons"
for size in 16 32 128 256 512; do
  sips -z $size $size desktop/package/icon.png --out "$icons/icon_${size}x$size.png" >/dev/null
  sips -z $((size * 2)) $((size * 2)) desktop/package/icon.png --out "$icons/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns -o "$app/Contents/Resources/icon.icns" "$icons"

# Signed only for this file, not by a developer account, so macOS asks before the first start.
# Blood keeps its own signature if it has one, since that may carry rights its engine needs.
codesign -dv "$app/Contents/Resources/blood-browser" || codesign --force -s - "$app/Contents/Resources/blood-browser"
codesign --force -s - "$app"
ditto -c -k --keepParent "$app" dist/bloodkite-macos.zip
