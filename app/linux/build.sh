#!/bin/sh
# Builds the Linux app in target/linux, for the processor of this machine: a Debian
# package, and an archive of the same files for other distributions.
set -eu
cd "$(dirname "$0")/../.."

cargo build --locked --release -p app

id=io.github.lucasglmt.le-collegue
name="le-collegue-linux-$(uname -m)"
out="$PWD/target/linux"
root="$out/$name"
rm -rf "$out"
install -D target/release/app "$root/usr/bin/le-collegue"
install -Dm644 "app/linux/$id.desktop" "$root/usr/share/applications/$id.desktop"
install -Dm644 app/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/$id.svg"
tar -czf "$out/$name.tar.gz" -C "$out" --owner=0 --group=0 "$name"

# The libraries that the program is linked to. It expects this file.
mkdir "$out/debian"
printf 'Source: le-collegue\n\nPackage: le-collegue\nArchitecture: any\n' > "$out/debian/control"
libraries=$(cd "$out" && dpkg-shlibdeps -O "$root/usr/bin/le-collegue" | sed 's/^shlibs:Depends=//')

# 1.1.0~rc.1 comes before 1.1.0, unlike 1.1.0-rc.1.
version=$(cargo pkgid -p app | sed 's/.*[#@]//; s/-/~/')
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<EOF
Package: le-collegue
Version: $version
Architecture: $(dpkg --print-architecture)
Maintainer: Le Collègue <https://github.com/lucasGlmt/le_collegue/issues>
Depends: $libraries, libvulkan1, libwayland-client0
Recommends: gnome-keyring | kwalletmanager
Section: utils
Priority: optional
Homepage: https://github.com/lucasGlmt/le_collegue
Description: Desktop app of Le Collègue
 Talk with proactive agents that run on your server.
EOF
dpkg-deb --root-owner-group --build "$root" "$out/$name.deb"
rm -r "$root" "$out/debian"
