#!/usr/bin/env bash
# Install the Linux packages the way a user would, in a container per
# distribution, and use them there (packaging/verify/in-container.sh). The
# containers run at the same time; their logs are printed one after another.
#
#   packaging/verify/linux-packages.sh tui|gui DIST [image...]
#
# DIST holds the packages for this machine's architecture. Needs Docker.
set -euo pipefail

usage="usage: $0 tui|gui <dist> [image...]"
product=${1:?$usage}
dist=$(realpath "${2:?$usage}")
shift 2
root=$(cd "$(dirname "$0")/../.." && pwd)
if [ $# -eq 0 ]; then
    # The oldest systems each package supports, and the newest of the others.
    case $product in
    tui) set -- rockylinux:9 debian:12 ;;
    gui) set -- rockylinux:9 fedora:latest opensuse/tumbleweed debian:12 ;;
    *) echo "$usage" >&2; exit 2 ;;
    esac
fi

logs=$(mktemp -d)
trap 'rm -rf "$logs"' EXIT
pids=()
for image in "$@"; do
    docker run --rm -v "$root:/repo:ro" -v "$dist:/dist:ro" "$image" \
        bash /repo/packaging/verify/in-container.sh "$product" >"$logs/${#pids[@]}" 2>&1 &
    pids+=($!)
done

status=0
i=0
for image in "$@"; do
    if wait "${pids[$i]}"; then
        echo "::group::OK: $product on $image"
        cat "$logs/$i"
        echo "::endgroup::"
    else
        cat "$logs/$i"
        echo "::error::the $product packages failed on $image"
        status=1
    fi
    i=$((i + 1))
done
exit $status
