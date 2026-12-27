#!/bin/sh
# Builds packages for Linux on the processor of this computer: "target/hradlo-linux-x86_64.tar.gz" and
# "target/hradlo-linux-amd64.deb", on ARM such as a Raspberry Pi "…-aarch64.tar.gz" and "…-arm64.deb"
set -e
case $(uname -m) in
  x86_64) CPU=x86_64 DEBIAN=amd64;;
  aarch64 | arm64) CPU=aarch64 DEBIAN=arm64;;
  *) echo "There are no packages for the processor $(uname -m)" >&2; exit 1;;
esac
cd "$(dirname "$0")/.."
cargo build --release
VERSION=$(cargo pkgid | sed 's/.*[#@]//')
PACKAGES=target/linux
rm -rf "$PACKAGES"

# the program looks for the definitions of decoders next to itself
FOLDER="$PACKAGES/hradlo"
mkdir -p "$FOLDER/decoders"
cp target/release/hradlo tools/icon.svg LICENSE "$FOLDER/"
cp data/decoders/* "$FOLDER/decoders/"
tar -czf "target/hradlo-linux-$CPU.tar.gz" -C "$PACKAGES" hradlo

DEB="$PACKAGES/deb"
mkdir -p "$DEB/DEBIAN" "$DEB/usr/bin" "$DEB/usr/lib" "$DEB/usr/share/applications" "$DEB/usr/share/icons/hicolor/scalable/apps"
cp -R "$FOLDER" "$DEB/usr/lib/hradlo"
mv "$DEB/usr/lib/hradlo/icon.svg" "$DEB/usr/share/icons/hicolor/scalable/apps/hradlo.svg"
ln -s ../lib/hradlo/hradlo "$DEB/usr/bin/hradlo"
cat > "$DEB/usr/share/applications/hradlo.desktop" <<P
[Desktop Entry]
Type=Application
Name=Hradlo
Comment=Control of a model railway
Comment[cs]=Řízení modelové železnice
Exec=hradlo
Icon=hradlo
Categories=Utility;
P
# the C library has to be at least as new as the one the program was built with
LIBC=$(ldd --version | sed -n '1s/.* //p')
cat > "$DEB/DEBIAN/control" <<P
Package: hradlo
Version: $VERSION
Architecture: $DEBIAN
Maintainer: Hradlo <noreply@github.com>
Depends: libc6 (>= $LIBC), libgtk-3-0, libwebkit2gtk-4.1-0
Recommends: curl
Section: utils
Priority: optional
Description: Control of a model railway
P
dpkg-deb --build --root-owner-group "$DEB" "target/hradlo-linux-$DEBIAN.deb"
echo "Done: target/hradlo-linux-$CPU.tar.gz, target/hradlo-linux-$DEBIAN.deb"
