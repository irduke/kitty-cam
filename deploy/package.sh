#!/bin/bash
# Builds the Raspberry Pi package. Needs cargo-zigbuild and a compiled web app.
# BUILD, if set, tells builds of the same version apart.
set -euo pipefail
cd "$(dirname "$0")/.."

target=aarch64-unknown-linux-gnu
version=$(cargo pkgid --manifest-path server/Cargo.toml | sed 's/.*[#@]//')${BUILD:++$BUILD}
package=target/kittycam_${version}_arm64.deb
root=target/package

# 2.36 is the glibc of Raspberry Pi OS 12, the oldest supported.
(cd server && cargo zigbuild --release --locked --target $target.2.36)

rm -rf $root
install -Dm755 server/target/$target/release/kittycam $root/usr/bin/kittycam
install -Dm755 deploy/update.sh $root/usr/lib/kittycam/update
install -Dm644 deploy/kittycam.service $root/usr/lib/systemd/system/kittycam.service
install -Dm600 deploy/kittycam.conf $root/etc/kittycam.conf
install -Dm644 -t $root/DEBIAN deploy/debian/conffiles
install -Dm755 -t $root/DEBIAN deploy/debian/{postinst,prerm,postrm}
sed "s/@VERSION@/$version/" deploy/debian/control >$root/DEBIAN/control

dpkg-deb --root-owner-group --build $root "$package"
