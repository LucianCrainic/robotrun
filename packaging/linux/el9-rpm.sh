#!/usr/bin/env bash
# Build the RHEL 9 desktop RPM from the app directory archive. Run it on
# RHEL / Rocky / Alma 9 (the release workflow uses a rockylinux:9 container),
# so the package gets the .el9 tag and RHEL 9's rpm format.
#
#   packaging/linux/el9-rpm.sh robotrun-desktop-<arch>-linux.tar.xz X.Y.Z OUTDIR
#
# Writes OUTDIR/robotrun-desktop-X.Y.Z-1.el9.<arch>.rpm.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
archive=$(realpath "${1:?usage: $0 <archive> <version> <outdir>}")
version=${2:?usage: $0 <archive> <version> <outdir>}
mkdir -p "${3:?usage: $0 <archive> <version> <outdir>}"
out=$(realpath "$3")
arch=$(uname -m)

case $(basename "$archive") in
robotrun-desktop-"$arch"-linux.tar.xz) ;;
*) echo "expected robotrun-desktop-$arch-linux.tar.xz for this $arch machine, got $(basename "$archive")" >&2; exit 1 ;;
esac
command -v rpmbuild >/dev/null || dnf install -y rpm-build
command -v xz >/dev/null || dnf install -y xz

top=$(mktemp -d)
trap 'rm -rf "$top"' EXIT
mkdir -p "$top/SOURCES"
cp "$archive" "$top/SOURCES/"
rpmbuild --quiet -bb "$here/robotrun-desktop-el9.spec" \
    --define "_topdir $top" \
    --define "pkg_version $version"
cp "$top"/RPMS/"$arch"/robotrun-desktop-"$version"-1.el9."$arch".rpm "$out/"
echo "wrote $out/robotrun-desktop-$version-1.el9.$arch.rpm"
