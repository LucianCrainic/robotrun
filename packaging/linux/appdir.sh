#!/usr/bin/env bash
# Turn the desktop app's AppImage into an app directory that runs on every
# Linux with glibc 2.34+ (RHEL 9 included), packed as a .tar.gz.
#
#   packaging/linux/appdir.sh target/release/bundle/appimage/RobotRun_*.AppImage out.tar.gz
#
# Run it on the machine that built the AppImage (Ubuntu 22.04). It
#   - bundles this system's libstdc++ and FreeType, which AppImages leave to the
#     host: WebKitGTK needs GLIBCXX_3.4.30 (RHEL 9 has 3.4.29) and FreeType 2.11's
#     COLRv1 functions (RHEL 9 has 2.10). Both keep their ABI, so the newer copy
#     also serves the host libraries that load them (Mesa, fontconfig);
#   - redirects the hypot/hypotf GLIBC_2.35 requirement to the older, equivalent
#     symbol version (packaging/linux/glibc-compat.py);
#   - fails if anything still needs more than glibc 2.34 (check-glibc.sh);
#   - opens every directory to all users: --appimage-extract leaves them 0700,
#     so a copy installed by root (/opt) would not run for anyone else.
# The archive holds one directory, robotrun-desktop/, with AppRun at its top,
# owned by root:root.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
image=$(realpath "${1:?usage: $0 <AppImage> <out.tar.gz>}")
out=$(realpath -m "${2:?usage: $0 <AppImage> <out.tar.gz>}")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$work" && "$image" --appimage-extract >/dev/null)
app=$work/robotrun-desktop
mv "$work/squashfs-root" "$app"

for lib in libstdc++.so.6 libfreetype.so.6; do
    found=$(gcc -print-file-name="$lib")
    [ "$found" != "$lib" ] || { echo "no $lib on this system to bundle" >&2; exit 1; }
    found=$(realpath "$found")
    install -m 644 "$found" "$app/usr/lib/$lib"
    echo "bundled $found"
done

find "$app" -type f -print0 | while IFS= read -r -d '' file; do
    [ "$(head -c 4 "$file" | od -An -c | tr -d ' ')" = '177ELF' ] || continue
    python3 "$here/glibc-compat.py" "$file" | grep -v ': unchanged' || true
done

"$here/check-glibc.sh" "$app"
chmod -R u+rwX,go+rX,go-w "$app"
closed=$(find "$app" ! -perm -o+r | head -n 5)
if [ -n "$closed" ]; then
    printf 'not readable by all users:\n%s\n' "$closed" >&2
    exit 1
fi
tar -C "$work" --owner=0 --group=0 --numeric-owner -czf "$out" robotrun-desktop
echo "wrote $out"
