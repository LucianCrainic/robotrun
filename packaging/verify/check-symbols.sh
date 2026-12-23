#!/usr/bin/env bash
# On a system to support, check that the self-contained desktop app and the
# host's graphics drivers load together: every library found, every symbol and
# symbol version resolved. Catches a bundled library that expects a newer host
# library, and one that hides a newer host library from the host's Mesa, before
# anyone starts the app.
#
#   packaging/verify/check-symbols.sh /opt/robotrun-desktop
#
# Checks usr/bin/robotrun-desktop and WebKit's helper processes, which link
# everything they use, and Mesa. `ldd -r` resolves them as the loader would,
# with the library path the app's launcher sets.
set -euo pipefail

app=$(realpath "${1:?usage: $0 <app directory>}")
path=$(
    export APPDIR=$app
    unset LD_LIBRARY_PATH
    # shellcheck disable=SC1091 # in the app directory
    . "$app/apprun-hooks/host-libraries.sh"
    echo "$app/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
)
echo "library path: $path"

mapfile -t executables < <(find "$app/usr/bin" "$app/usr/lib" -type f \
    \( -path '*/usr/bin/robotrun-desktop' -o -name 'WebKit*Process' \))
[ "${#executables[@]}" -ge 3 ] || {
    echo "::error::expected robotrun-desktop and the WebKit helper processes under $app" >&2
    exit 1
}
mapfile -t drivers < <(find /usr/lib64 "/usr/lib/$(uname -m)-linux-gnu" -maxdepth 1 \
    \( -name 'libEGL_mesa.so.0' -o -name 'libGLX_mesa.so.0' -o -name 'libgallium*.so' -o -name 'libgbm.so.1' \) 2>/dev/null)
[ "${#drivers[@]}" -ge 3 ] || { echo "::error::Mesa is not installed on this system" >&2; exit 1; }

status=0
for file in "${executables[@]}" "${drivers[@]}"; do
    problems=$(LD_LIBRARY_PATH=$path ldd -r "$file" 2>&1 | grep -E 'not found|undefined symbol' || true)
    if [ -n "$problems" ]; then
        echo "::error::${file#"$app"/} does not load on this system:" >&2
        echo "$problems" >&2
        status=1
    else
        echo "OK: ${file#"$app"/}"
    fi
done
exit $status
