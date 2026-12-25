#!/bin/sh
# Builds "Le Collègue.app" and its disk image in target/macos, for the processor of
# this Mac. It is signed for free, without any Apple account: see the README.
set -eu
cd "$(dirname "$0")/../.."

export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --locked --release -p app

out=target/macos
app="$out/image/Le Collègue.app"
rm -rf "$out"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/app "$app/Contents/MacOS/le-collegue"
cp app/macos/icon.icns "$app/Contents/Resources/"
cp app/macos/Info.plist "$app/Contents/"

version=$(cargo pkgid -p app | sed 's/.*[#@]//')
# macOS only knows numbers: a candidate, such as 1.1.0-rc.1, gets those of its version.
for key in CFBundleShortVersionString CFBundleVersion; do
    plutil -replace "$key" -string "${version%%-*}" "$app/Contents/Info.plist"
done

# "-" is a signature without identity.
codesign --force --sign - "$app"
codesign --verify --strict "$app"

ln -s /Applications "$out/image/Applications"
hdiutil create -quiet -volname "Le Collègue" -srcfolder "$out/image" -format ULFO \
    "$out/le-collegue-macos-$(uname -m).dmg"
rm "$out/image/Applications"
mv "$app" "$out/"
rmdir "$out/image"
echo "$out"
ls "$out"
