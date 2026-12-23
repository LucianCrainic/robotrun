#!/usr/bin/env bash
# Make the terminal UI's Linux release packages from its static binary. Needs
# cargo-generate-rpm (its settings are in crates/robotrun-cli/Cargo.toml).
#
#   packaging/linux/package-tui.sh X.Y.Z <arch>-unknown-linux-musl OUTDIR
#
# Writes robotrun-X.Y.Z-linux-<arch>.tar.gz, robotrun-X.Y.Z-1.<arch>.rpm and
# robotrun_X.Y.Z_<arch>.deb to OUTDIR. The binary needs no library, so each
# installs on any distribution of its kind.
set -euo pipefail

usage="usage: $0 <version> <target> <outdir>"
version=${1:?$usage} target=${2:?$usage}
mkdir -p "${3:?$usage}"
out=$(realpath "$3")
cd "$(dirname "$0")/../.."
arch=${target%%-*}
case $arch in
x86_64) deb_arch=amd64 ;;
aarch64) deb_arch=arm64 ;;
*) echo "no packages for $arch" >&2; exit 1 ;;
esac
binary=target/$target/release/robotrun
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

name=robotrun-$version-linux-$arch
install -D -m 755 "$binary" "$work/$name/robotrun"
cp README.md LICENSE "$work/$name/"
tar -C "$work" --owner=0 --group=0 --numeric-owner -czf "$out/$name.tar.gz" "$name"

cargo generate-rpm -p crates/robotrun-cli --target "$target" -o "$out/robotrun-$version-1.$arch.rpm"

install -D -m 755 "$binary" "$work/deb/usr/bin/robotrun"
install -D -m 644 LICENSE "$work/deb/usr/share/doc/robotrun/copyright"
mkdir "$work/deb/DEBIAN"
# In a deb's version '~' sorts a pre-release before its release.
cat >"$work/deb/DEBIAN/control" <<CONTROL
Package: robotrun
Version: ${version//-/\~}
Architecture: $deb_arch
Maintainer: LucianCrainic
Installed-Size: $(du -sk "$work/deb/usr" | cut -f 1)
Section: devel
Priority: optional
Homepage: https://github.com/LucianCrainic/robotrun
Description: Terminal UI to explore, filter and run Robot Framework tests
CONTROL
dpkg-deb --root-owner-group -Zxz -b "$work/deb" "$out/robotrun_${version}_$deb_arch.deb"

ls -l "$out"
