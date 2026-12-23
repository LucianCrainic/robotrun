#!/usr/bin/env bash
# Make the desktop app's Linux release packages from what Tauri built. Run it
# on the Ubuntu 22.04 that ran `BUNDLES=appimage,deb scripts/desktop.sh build`;
# needs rpmbuild, squashfs-tools and FreeType (libfreetype6).
#
#   packaging/linux/package-gui.sh X.Y.Z OUTDIR
#
# Writes to OUTDIR:
#   robotrun-desktop-X.Y.Z-linux-<arch>.AppImage   any distribution, glibc 2.34+
#   robotrun-desktop-X.Y.Z-1.<arch>.rpm            the same app under /opt
#   robotrun-desktop_X.Y.Z_<arch>.deb              uses the system's WebKitGTK 4.1
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
bundle=${BUNDLE_DIR:-$here/../../target/release/bundle}
version=${1:?usage: $0 <version> <outdir>}
mkdir -p "${2:?usage: $0 <version> <outdir>}"
out=$(realpath "$2")
arch=$(uname -m)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

built=$(realpath "$bundle"/appimage/*.AppImage)
app=$work/robotrun-desktop
"$here/appdir.sh" "$built" "$app"

# An AppImage is a runtime followed by a squashfs of the app directory: keep
# Tauri's runtime (and a compression it can read) and swap the squashfs.
image=$out/robotrun-desktop-$version-linux-$arch.AppImage
offset=$("$built" --appimage-offset)
compression=$(unsquashfs -s -o "$offset" "$built" | awk '$1 == "Compression" { print $2; exit }')
echo "AppImage: runtime of $offset bytes, $compression squashfs"
head -c "$offset" "$built" >"$image"
mksquashfs "$app" "$work/app.squashfs" -root-owned -noappend -quiet -no-progress -comp "$compression"
cat "$work/app.squashfs" >>"$image"
chmod 755 "$image"

# RPM versions have no '-'; '~' sorts a pre-release before its release.
rpm_version=${version//-/\~}
rpmbuild --quiet -bb "$here/robotrun-desktop.spec" \
    --define "_topdir $work/rpm" \
    --define "app_dir $app" \
    --define "pkg_version $rpm_version"
cp "$work/rpm/RPMS/$arch/robotrun-desktop-$rpm_version-1.$arch.rpm" "$out/"

# Tauri names its package after the product, "robot-run": give it the name the
# command and the RPM have.
dpkg-deb -R "$bundle"/deb/*.deb "$work/deb"
sed -i -e 's/^Package: .*/Package: robotrun-desktop/' -e 's/^Maintainer: .*/Maintainer: LucianCrainic/' \
    "$work/deb/DEBIAN/control"
dpkg-deb --root-owner-group -Zxz -b "$work/deb" \
    "$out/robotrun-desktop_${version}_$(dpkg --print-architecture).deb"

ls -l "$out"
