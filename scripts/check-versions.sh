#!/usr/bin/env bash
# Check that every file naming RobotRun's version agrees with the workspace
# version ([workspace.package] in Cargo.toml), then print that version.
#
#   scripts/check-versions.sh           CI
#   scripts/check-versions.sh TAG       release: the tag, tui-vX.Y.Z or gui-vX.Y.Z, must name it too
set -euo pipefail
cd "$(dirname "$0")/.."

status=0
error() {
    echo "::error file=$1::$2" >&2
    status=1
}

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[ -n "$version" ] || { echo "::error file=Cargo.toml::no workspace version" >&2; exit 1; }

found=$(sed -n 's/^  "version": "\(.*\)",$/\1/p' crates/robotrun-desktop/package.json)
[ "$found" = "$version" ] ||
    error crates/robotrun-desktop/package.json "version $found, Cargo.toml has $version"
grep -qF "robotrun-core = { path = \"../robotrun-core\", version = \"$version\" }" crates/robotrun-cli/Cargo.toml ||
    error crates/robotrun-cli/Cargo.toml "the robotrun-core dependency is not version $version"
# Shields.io writes a '-' in a badge as '--'.
grep -qF "badge/version-${version//-/--}-" README.md ||
    error README.md "the version badge does not say $version"
if [ -n "${1:-}" ] && [ "$1" != "tui-v$version" ] && [ "$1" != "gui-v$version" ]; then
    error Cargo.toml "tag $1 does not match version $version"
fi

[ "$status" = 0 ] && echo "$version"
exit "$status"
