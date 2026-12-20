#!/usr/bin/env bash
# Turn the desktop app's AppImage into an app directory that runs on every
# Linux with glibc 2.34+ (RHEL 9 included), packed as a .tar.xz.
#
#   packaging/linux/appdir.sh target/release/bundle/appimage/RobotRun_*.AppImage out.tar.xz
#
# Run it on the machine that built the AppImage (Ubuntu 22.04). It
#   - keeps one copy of each bundled library: the AppImage holds libX.so,
#     libX.so.N and libX.so.N.M.P as separate identical files, and every name
#     but the longest becomes a relative symlink to it (about 28 MiB);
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
image=$(realpath "${1:?usage: $0 <AppImage> <out.tar.xz>}")
out=$(realpath -m "${2:?usage: $0 <AppImage> <out.tar.xz>}")

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$work" && "$image" --appimage-extract >/dev/null)
app=$work/robotrun-desktop
mv "$work/squashfs-root" "$app"

# Within one directory, the names libX.so, libX.so.N and libX.so.N.M.P of
# identical files become relative symlinks to the longest (fully versioned)
# name. Longest names first, so each file is compared with the shorter names
# it versions. Files that differ keep their own copies.
saved=0
while IFS= read -r file; do
    [ -f "$file" ] && [ ! -L "$file" ] || continue # already linked
    dir=${file%/*} name=${file##*/} short=${file##*/}
    while [[ $short == *.so.* ]]; do
        short=${short%.*}
        twin=$dir/$short
        if [ -f "$twin" ] && [ ! -L "$twin" ] && cmp -s "$file" "$twin"; then
            saved=$((saved + $(stat -c %s "$twin")))
            ln -sfn "$name" "$twin"
            echo "linked ${twin#"$app"/} -> $name"
        fi
    done
done < <(find "$app" -type f -name 'lib*.so.*' | awk '{ print length, $0 }' | sort -rn | cut -d ' ' -f 2-)
echo "duplicate libraries replaced by symlinks: $((saved / 1024 / 1024)) MiB"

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
# xz -9 packs the libraries about a third smaller than gzip.
tar -C "$work" --owner=0 --group=0 --numeric-owner -cf - robotrun-desktop | xz -9 -T0 >"$out"
echo "wrote $out"
