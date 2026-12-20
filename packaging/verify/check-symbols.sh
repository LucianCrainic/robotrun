#!/usr/bin/env bash
# On the system to support (RHEL 9 in CI), check that the desktop app's
# executables load: every library found, every symbol resolved, every symbol
# version present. Catches a bundled library that expects a newer host library
# (FreeType, fontconfig, Mesa …) before anyone starts the app.
#
#   packaging/verify/check-symbols.sh ~/.local/share/robotrun-desktop
#
# Checks usr/bin/robotrun-desktop and WebKit's helper processes, which link
# everything they use; `ldd -r` resolves them as the loader would, with the
# bundled usr/lib first on the library path as the AppImage launcher sets it
# (the helpers have no RUNPATH of their own).
set -euo pipefail

app=$(realpath "${1:?usage: $0 <app directory>}")
mapfile -t executables < <(find "$app/usr/bin" "$app/usr/lib" -type f \
    \( -path '*/usr/bin/robotrun-desktop' -o -name 'WebKit*Process' \))
[ "${#executables[@]}" -ge 3 ] || {
    echo "::error::expected robotrun-desktop and the WebKit helper processes under $app" >&2
    exit 1
}

status=0
for executable in "${executables[@]}"; do
    problems=$(LD_LIBRARY_PATH="$app/usr/lib" ldd -r "$executable" 2>&1 | grep -E 'not found|undefined symbol' || true)
    if [ -n "$problems" ]; then
        echo "::error::${executable#"$app"/} does not load on this system:" >&2
        echo "$problems" >&2
        status=1
    else
        echo "OK: ${executable#"$app"/}"
    fi
done
exit $status
