#!/usr/bin/env bash
# Start the desktop app on a virtual display and wait until its window has
# loaded the UI: the WebView's WebSocket to the app's own server is open.
# That proves GTK, WebKitGTK and its helper processes all start on this system.
# Given a Python (a venv's bin/python with Robot Framework), it then runs every
# test of the project with it through the app (packaging/verify/drive-run.py),
# as a user would: the app's child processes must find and run that Python.
#
#   packaging/verify/desktop-linux.sh <command> [project [python]]
#
# <command> is robotrun-desktop, an AppImage's AppRun or an installed wrapper;
# project defaults to crates/robotrun-core/tests/fixtures/demo and must be writable when running tests.
# Needs xvfb-run, setsid, ss (iproute), pgrep and, to run tests, python3.
set -euo pipefail

command=${1:?usage: $0 <command> [project]}
here=$(cd "$(dirname "$0")" && pwd)
project=${2:-$here/../../crates/robotrun-core/tests/fixtures/demo}
python=${3:-}
timeout=${SMOKE_TIMEOUT:-60}

home=$(mktemp -d)
log=$home/desktop.log
# shellcheck disable=SC2329 # run by the trap
cleanup() {
    # The app, its WebKit processes and Xvfb: the whole process group.
    [ -n "${pid:-}" ] && kill -- "-$pid" 2>/dev/null || true
    wait 2>/dev/null || true
    rm -rf "$home"
}
trap cleanup EXIT

# A clean home: no saved project, no configuration; no D-Bus session needed.
HOME=$home XDG_CONFIG_HOME=$home/.config XDG_STATE_HOME=$home/.local/state \
    WEBKIT_DISABLE_DMABUF_RENDERER=1 NO_AT_BRIDGE=1 \
    setsid xvfb-run -a -s '-screen 0 1600x1000x24' "$command" "$project" >"$log" 2>&1 &
pid=$!

# The server's port: the loopback socket a process of this app listens on
# (an app left from an earlier check would be another process group).
port=
for _ in $(seq "$timeout"); do
    if ! kill -0 "$pid" 2>/dev/null; then
        echo "::error::the desktop app exited early" >&2
        cat "$log" >&2
        exit 1
    fi
    if [ -z "$port" ]; then
        for app in $(pgrep -g "$pid" 2>/dev/null); do
            port=$(ss -Hltnp 2>/dev/null | grep -E "pid=$app," |
                grep -oE '127\.0\.0\.1:[0-9]+' | head -n 1 | cut -d: -f2 || true)
            [ -z "$port" ] || break
        done
    fi
    if [ -n "$port" ] && [ "$(ss -Htn state established "( sport = :$port )" | wc -l)" -gt 0 ]; then
        echo "OK: the window loaded the UI from 127.0.0.1:$port"
        grep -iE 'error|warn' "$log" | head -n 20 || true
        [ -n "$python" ] || exit 0
        if ! python3 "$here/drive-run.py" "$port" "$python"; then
            echo "::error::the app could not run the tests with $python" >&2
            cat "$log" >&2
            exit 1
        fi
        echo "OK: the app ran the tests with $python"
        exit 0
    fi
    sleep 1
done
echo "::error::no WebView connection to the app's server after ${timeout}s (port: ${port:-none})" >&2
cat "$log" >&2
exit 1
