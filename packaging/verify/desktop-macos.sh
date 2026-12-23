#!/usr/bin/env bash
# Start the macOS app with a clean home and wait until its window has loaded
# the UI: the WebView's connection to the app's own server is established.
# That proves the bundle, WKWebView and the embedded server all start.
#
#   packaging/verify/desktop-macos.sh RobotRun.app [project]
#
# project defaults to crates/robotrun-core/tests/fixtures/demo.
set -euo pipefail

app=$(cd "${1:?usage: $0 <RobotRun.app> [project]}" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
project=${2:-$here/../../crates/robotrun-core/tests/fixtures/demo}
timeout=${SMOKE_TIMEOUT:-60}

home=$(mktemp -d)
log=$home/desktop.log
HOME=$home "$app/Contents/MacOS/robotrun-desktop" "$project" >"$log" 2>&1 &
pid=$!
# shellcheck disable=SC2329 # run by the trap
cleanup() {
    kill "$pid" 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$home"
}
trap cleanup EXIT

for _ in $(seq "$timeout"); do
    port=$(lsof -nP -a -p "$pid" -iTCP -sTCP:LISTEN 2>/dev/null |
        grep -oE '127\.0\.0\.1:[0-9]+' | head -n 1 | cut -d: -f2 || true)
    if [ -n "$port" ] && lsof -nP -iTCP:"$port" -sTCP:ESTABLISHED 2>/dev/null | grep -q .; then
        echo "OK: the window loaded the UI from 127.0.0.1:$port"
        exit 0
    fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 1
done
echo "::error::the window never loaded the UI" >&2
cat "$log" >&2
exit 1
