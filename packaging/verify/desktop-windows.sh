#!/usr/bin/env bash
# Install the Windows app from its installer, start it, run the demo with it,
# and uninstall it. That proves the installer, WebView2, the embedded server
# and a run's hidden helper (ADR 0004) all work. Runs in Git's bash, and
# needs Python 3 and the network (for Robot Framework).
#
#   packaging/verify/desktop-windows.sh robotrun-desktop-X.Y.Z-windows-x86_64-setup.exe
#
# It installs for the current user and uses their settings: run it in CI.
set -euo pipefail

setup=${1:?usage: $0 <setup.exe>}
here=$(cd "$(dirname "$0")" && pwd)
timeout=${SMOKE_TIMEOUT:-60}
installed=$(cygpath -u "$LOCALAPPDATA")/RobotRun
app=$installed/robotrun-desktop.exe

fail() {
    echo "::error::$*" >&2
    exit 1
}
# Wait until a command succeeds.
wait_for() {
    for _ in $(seq "$timeout"); do
        if "$@"; then return 0; fi
        sleep 1
    done
    return 1
}

# The double slash keeps bash from turning an option into a path.
"$setup" //S
[ -f "$app" ] || fail "the installer left no $app"

work=$(mktemp -d)
cp -R "$here/../../crates/robotrun-core/tests/fixtures/demo" "$work/demo"
python -m venv "$work/demo/.venv"
python=$work/demo/.venv/Scripts/python.exe
"$python" -m pip install --quiet --disable-pip-version-check robotframework

"$app" "$(cygpath -w "$work/demo")" &
# By name: what bash knows is the process that became the app.
trap 'taskkill //F //IM robotrun-desktop.exe >/dev/null 2>&1 || true' EXIT
pid=
find_app() {
    pid=$(tasklist //FI "IMAGENAME eq robotrun-desktop.exe" //FO CSV //NH |
        awk -F '","' '/^"/ && !pid { pid = $2 } END { print pid }')
    [ -n "$pid" ]
}

# The app's server, and the window's connection to it.
port=
find_port() {
    port=$(netstat -ano -p TCP | tr -d '\r' |
        awk -v pid="$pid" '$4 == "LISTENING" && $5 == pid && !port { port = $2 }
            END { sub(/.*:/, "", port); print port }')
    [ -n "$port" ]
}
connected() {
    # Not grep -q: it stops reading early, and netstat then fails.
    netstat -ano -p TCP | grep "127\.0\.0\.1:$port .*ESTABLISHED" >/dev/null
}
wait_for find_app || fail "the app did not start, or ended at once"
if ! wait_for find_port; then
    tasklist //FI "IMAGENAME eq robotrun-desktop.exe"
    netstat -ano -p TCP
    fail "the app never started its server"
fi
wait_for connected || fail "the window never loaded the UI"
echo "OK: the window loaded the UI from 127.0.0.1:$port"
# Windows gives the folder a short name too (RUNNER~1); the app shows the long one.
python "$here/drive-run.py" "$port" "$(cygpath -wl "$python")"

taskkill //F //PID "$pid" >/dev/null
# The uninstaller goes on in a copy of itself.
"$installed/uninstall.exe" //S
gone() { [ ! -e "$app" ]; }
wait_for gone || fail "the uninstaller left $app"
echo "OK: installed, ran the demo and uninstalled"
