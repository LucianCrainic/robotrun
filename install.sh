#!/bin/sh
# RobotRun installer for macOS and Linux: the terminal UI, the desktop app or both.
#
# Downloads a release from GitHub, checks its SHA-256 and installs it for the
# current user (no sudo):
#
#   curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop
#
# Run with --help for the options.
set -eu

repo=${ROBOTRUN_REPO:-LucianCrainic/robotrun}
version=${ROBOTRUN_VERSION:-}
bin_dir=${ROBOTRUN_BIN_DIR:-$HOME/.local/bin}
tui=
desktop=
uninstall=

usage() {
    cat <<EOF
Install RobotRun from https://github.com/$repo/releases

Usage: install.sh [--tui] [--desktop] [--version X.Y.Z] [--bin-dir DIR] [--uninstall]

  --tui            Install the terminal UI, 'robotrun' (the default)
  --desktop        Install the desktop app (give --tui too for both)
  --version X.Y.Z  Install this version instead of the latest release
  --bin-dir DIR    Where to put the commands (default: ~/.local/bin)
  --uninstall      Remove what --tui/--desktop select (both when neither is given)

The desktop app goes to ~/Applications/RobotRun.app on macOS, and to
~/.local/share/robotrun-desktop with a menu entry on Linux (any distribution
with glibc 2.34+, RHEL 9 included: it brings its own WebKitGTK and GTK).

Environment: ROBOTRUN_VERSION, ROBOTRUN_BIN_DIR, ROBOTRUN_APP_DIR, ROBOTRUN_DOWNLOAD_URL
EOF
}

say() { printf 'robotrun: %s\n' "$*"; }
die() {
    printf 'robotrun: error: %s\n' "$*" >&2
    exit 1
}
need() { command -v "$1" >/dev/null 2>&1 || die "'$1' is required"; }

while [ $# -gt 0 ]; do
    case $1 in
    --tui) tui=1 ;;
    --desktop) desktop=1 ;;
    --uninstall) uninstall=1 ;;
    --version)
        [ $# -ge 2 ] || die "--version needs a value"
        version=${2#v}
        shift
        ;;
    --bin-dir)
        [ $# -ge 2 ] || die "--bin-dir needs a value"
        bin_dir=$2
        shift
        ;;
    -h | --help)
        usage
        exit 0
        ;;
    *) die "unknown option '$1' (see --help)" ;;
    esac
    shift
done

if [ -z "$tui$desktop" ]; then
    tui=1
    [ -z "$uninstall" ] || desktop=1
fi

os=$(uname -s)
arch=$(uname -m)
case $arch in
x86_64 | amd64) arch=x86_64 ;;
arm64 | aarch64) arch=aarch64 ;;
*) die "unsupported CPU '$arch'" ;;
esac
# A shell running under Rosetta reports x86_64 on Apple silicon.
if [ "$os" = Darwin ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || echo 0)" = 1 ]; then
    arch=aarch64
fi

case $os in
Linux)
    tui_asset=robotrun-$arch-unknown-linux-musl.tar.gz
    # Releases after 0.2.0 ship it as .tar.xz; SHA256SUMS says which (below).
    desktop_asset=robotrun-desktop-$arch-linux.tar.xz
    app_dir=${ROBOTRUN_APP_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/robotrun-desktop}
    ;;
Darwin)
    tui_asset=robotrun-$arch-apple-darwin.tar.gz
    desktop_asset=robotrun-desktop-universal-macos.app.tar.gz
    app_dir=${ROBOTRUN_APP_DIR:-$HOME/Applications}/RobotRun.app
    ;;
*) die "unsupported system '$os' (RobotRun ships for macOS and Linux)" ;;
esac
data_home=${XDG_DATA_HOME:-$HOME/.local/share}
menu_entry=$data_home/applications/robotrun-desktop.desktop
menu_icon=$data_home/icons/hicolor/128x128/apps/robotrun-desktop.png

if [ -n "$uninstall" ]; then
    if [ -n "$tui" ]; then
        rm -f "$bin_dir/robotrun"
        say "removed $bin_dir/robotrun"
    fi
    if [ -n "$desktop" ]; then
        rm -rf "$app_dir"
        rm -f "$bin_dir/robotrun-desktop" "$menu_entry" "$menu_icon"
        say "removed $app_dir and the robotrun-desktop command"
    fi
    say "your configuration (~/.config/robotrun) and run history are kept"
    exit 0
fi

need curl
need tar
need mktemp

# Releases are tagged vX.Y.Z. Take the newest stable one rather than GitHub's
# "latest release"; pre-release tags (with a '-') are skipped.
if [ -n "$version" ]; then
    tag=v$version
elif [ -n "${ROBOTRUN_DOWNLOAD_URL:-}" ]; then
    tag=local
else
    tag=$(curl -fsSL "https://api.github.com/repos/$repo/releases?per_page=100" |
        grep -o "\"tag_name\": *\"v[0-9][0-9.]*\"" |
        head -n 1 | sed 's/.*"\([^"]*\)"$/\1/') ||
        die "cannot list releases of $repo"
    [ -n "$tag" ] || die "no release found at https://github.com/$repo/releases"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
# ROBOTRUN_DOWNLOAD_URL points at a mirror (or a local file:// directory for testing).
base=${ROBOTRUN_DOWNLOAD_URL:-https://github.com/$repo/releases/download/$tag}
curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || die "cannot download $base/SHA256SUMS"

# Whether SHA256SUMS lists `$1`.
listed() { awk -v f="$1" '$2 == f || $2 == "*" f { found = 1 } END { exit !found }' "$tmp/SHA256SUMS"; }
if [ "$os" = Linux ] && [ -n "$desktop" ] && ! listed "$desktop_asset"; then
    desktop_asset=${desktop_asset%.tar.xz}.tar.gz
fi

# Download `$1` into $tmp and check it against SHA256SUMS.
fetch() {
    say "downloading $1 ($tag)"
    curl -fSL --progress-bar -o "$tmp/$1" "$base/$1" || die "cannot download $base/$1"
    expected=$(awk -v f="$1" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
    [ -n "$expected" ] || die "$1 is not listed in SHA256SUMS"
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$tmp/$1" | cut -d ' ' -f 1)
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$tmp/$1" | cut -d ' ' -f 1)
    else
        die "need sha256sum or shasum to verify the download"
    fi
    [ "$actual" = "$expected" ] || die "checksum mismatch for $1 (expected $expected, got $actual)"
}

# Write an executable `$1` that runs `$2` with the arguments it is given.
launcher() {
    cat >"$1.new" <<EOF
#!/bin/sh
exec "$2" "\$@"
EOF
    chmod 755 "$1.new"
    mv -f "$1.new" "$1"
}

mkdir -p "$bin_dir"

if [ -n "$tui" ]; then
    fetch "$tui_asset"
    tar -xzf "$tmp/$tui_asset" -C "$tmp"
    cp "$tmp/${tui_asset%.tar.gz}/robotrun" "$bin_dir/robotrun.new"
    chmod 755 "$bin_dir/robotrun.new"
    mv -f "$bin_dir/robotrun.new" "$bin_dir/robotrun"
    say "installed $bin_dir/robotrun"
fi

if [ -n "$desktop" ]; then
    fetch "$desktop_asset"
    case $os in
    Linux)
        # An unpacked AppImage (no FUSE needed) that carries WebKitGTK 4.1,
        # GTK and libstdc++, which RHEL 9 does not ship new enough.
        case $desktop_asset in
        *.xz)
            need xz
            tar -xJf "$tmp/$desktop_asset" -C "$tmp" || die "cannot unpack $desktop_asset"
            ;;
        *) tar -xzf "$tmp/$desktop_asset" -C "$tmp" || die "cannot unpack $desktop_asset" ;;
        esac
        [ -x "$tmp/robotrun-desktop/AppRun" ] || die "$desktop_asset has no robotrun-desktop/AppRun"
        mkdir -p "$(dirname "$app_dir")"
        rm -rf "$app_dir.new"
        mv "$tmp/robotrun-desktop" "$app_dir.new"
        rm -rf "$app_dir"
        mv "$app_dir.new" "$app_dir"
        launcher "$bin_dir/robotrun-desktop" "$app_dir/AppRun"
        mkdir -p "$(dirname "$menu_entry")" "$(dirname "$menu_icon")"
        cp -L "$app_dir/.DirIcon" "$menu_icon" 2>/dev/null || true
        cat >"$menu_entry" <<EOF
[Desktop Entry]
Type=Application
Name=RobotRun
GenericName=Robot Framework Test Runner
Comment=Explore, filter and run Robot Framework tests
Exec="$bin_dir/robotrun-desktop" %f
Icon=robotrun-desktop
Terminal=false
Categories=Development;
EOF
        command -v update-desktop-database >/dev/null 2>&1 &&
            update-desktop-database "$(dirname "$menu_entry")" >/dev/null 2>&1 || true
        command -v gtk-update-icon-cache >/dev/null 2>&1 &&
            gtk-update-icon-cache -q -t "$data_home/icons/hicolor" >/dev/null 2>&1 || true
        say "installed $app_dir, a RobotRun menu entry and $bin_dir/robotrun-desktop"
        ;;
    Darwin)
        tar -xzf "$tmp/$desktop_asset" -C "$tmp"
        [ -d "$tmp/RobotRun.app" ] || die "$desktop_asset has no RobotRun.app"
        mkdir -p "$(dirname "$app_dir")"
        rm -rf "$app_dir"
        mv "$tmp/RobotRun.app" "$app_dir"
        # Not notarized: a copy that was never quarantined opens without a prompt.
        xattr -dr com.apple.quarantine "$app_dir" 2>/dev/null || true
        launcher "$bin_dir/robotrun-desktop" "$app_dir/Contents/MacOS/robotrun-desktop"
        say "installed $app_dir and $bin_dir/robotrun-desktop"
        ;;
    esac
fi

case ":$PATH:" in
*":$bin_dir:"*) ;;
*) say "add $bin_dir to your PATH to run RobotRun from a terminal: export PATH=\"$bin_dir:\$PATH\"" ;;
esac
if ! command -v robot >/dev/null 2>&1; then
    say "Robot Framework was not found on PATH; RobotRun needs it to run tests:"
    say "  python3 -m pip install robotframework   (or pick a Python environment in RobotRun)"
fi
say "done"
