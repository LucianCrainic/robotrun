#!/usr/bin/env bash
# Turn the desktop app's AppImage into an app directory that runs on every
# Linux with glibc 2.34+ (RHEL 9 and later). The released AppImage and RPM are
# made from it (packaging/linux/package-gui.sh).
#
#   packaging/linux/appdir.sh target/release/bundle/appimage/RobotRun_*.AppImage OUTDIR
#
# Run it on the machine that built the AppImage (Ubuntu 22.04). It
#   - keeps one copy of each bundled library: the AppImage holds libX.so,
#     libX.so.N and libX.so.N.M.P as separate identical files, and every name
#     but the longest becomes a relative symlink to it (about 28 MiB);
#   - bundles this system's libstdc++ and FreeType, which AppImages leave to the
#     host, for hosts whose own are too old: WebKitGTK needs GLIBCXX_3.4.30
#     (RHEL 9 has 3.4.29) and FreeType 2.11's COLRv1 functions (RHEL 9 has
#     2.10). Newer hosts keep using theirs (host-libraries.sh);
#   - redirects the hypot/hypotf GLIBC_2.35 requirement to the older, equivalent
#     symbol version (glibc-compat.py);
#   - fails if anything still needs more than glibc 2.34 (check-glibc.sh);
#   - opens every directory to all users: --appimage-extract leaves them 0700,
#     so a copy installed by root (/opt) would not run for anyone else.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
image=$(realpath "${1:?usage: $0 <AppImage> <outdir>}")
app=$(realpath -m "${2:?usage: $0 <AppImage> <outdir>}")
[ ! -e "$app" ] || { echo "$app already exists" >&2; exit 1; }

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
(cd "$work" && "$image" --appimage-extract >/dev/null)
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

# "<directory under usr/lib/fallback> <library>", as host-libraries.sh expects.
while read -r name lib; do
    found=$(gcc -print-file-name="$lib")
    [ "$found" != "$lib" ] || { echo "no $lib on this system to bundle" >&2; exit 1; }
    found=$(realpath "$found")
    install -D -m 644 "$found" "$app/usr/lib/fallback/$name/$lib"
    echo "bundled $found"
done <<LIBRARIES
libstdc++ libstdc++.so.6
freetype libfreetype.so.6
LIBRARIES
install -m 644 "$here/host-libraries.sh" "$app/apprun-hooks/host-libraries.sh"
# shellcheck disable=SC2016 # $this_dir is AppRun's
sed -i 's|^exec .*AppRun\.wrapped.*|source "$this_dir"/apprun-hooks/host-libraries.sh\n\n&|' "$app/AppRun"
grep -q host-libraries.sh "$app/AppRun" || { echo "cannot add host-libraries.sh to AppRun" >&2; exit 1; }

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
echo "wrote $app"
