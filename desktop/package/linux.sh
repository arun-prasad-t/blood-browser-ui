#!/bin/sh
# Packs target/release/bloodkite into dist/ as a .deb and a .tar.gz.
set -eu
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
case $(uname -m) in x86_64) arch=x64 deb=amd64 ;; aarch64) arch=arm64 deb=arm64 ;; esac
work=target/package/bloodkite-$version-linux-$arch
rm -rf target/package
sh desktop/package/blood.sh "linux-$arch" "$work"
cp target/release/bloodkite "$work/"
cp desktop/assets/AtkinsonHyperlegibleNext-OFL.txt "$work/FONT-LICENCE.txt"
mkdir -p dist
tar -C target/package -czf "dist/bloodkite-linux-$arch.tar.gz" "$(basename "$work")"

root=target/package/deb
mkdir -p "$root/DEBIAN" "$root/opt" "$root/usr/bin" "$root/usr/share/applications" "$root/usr/share/icons/hicolor/256x256/apps"
cp -r "$work" "$root/opt/bloodkite"
ln -s /opt/bloodkite/bloodkite "$root/usr/bin/bloodkite"
cp desktop/package/bloodkite.desktop "$root/usr/share/applications/"
cp desktop/assets/icon.png "$root/usr/share/icons/hicolor/256x256/apps/bloodkite.png"
cat > "$root/DEBIAN/control" <<END
Package: bloodkite
Version: $version
Architecture: $deb
Maintainer: Bloodkite developers <noreply@example.com>
Depends: libwebkit2gtk-4.1-0, libgtk-3-0t64 | libgtk-3-0, libgl1, libegl1, libxkbcommon-x11-0, libxkbcommon0, libx11-xcb1, libxcursor1, libxi6, libxrandr2, fontconfig
Recommends: gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-libav
Conflicts: light-browser, flitwing
Replaces: light-browser, flitwing
Section: web
Priority: optional
Description: A light web browser
END
dpkg-deb --root-owner-group -Zxz --build "$root" "dist/bloodkite-linux-$arch.deb"
