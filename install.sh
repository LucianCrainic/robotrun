#!/bin/sh
# RobotRun installer for macOS and Linux: the terminal UI, the desktop app or both.
#
# Downloads them from their GitHub releases (tui-vX.Y.Z and gui-vX.Y.Z), checks
# their SHA-256 and installs them for the current user (no sudo):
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
with glibc 2.34+: it brings its own WebKitGTK and GTK).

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

# The files to download, as patterns for the names in a release's SHA256SUMS.
case $os in
Linux)
    tui_asset="^robotrun-[0-9].*-linux-${arch}[.]tar[.]gz\$"
    desktop_asset="^robotrun-desktop-[0-9].*-linux-${arch}[.]AppImage\$"
    app_dir=${ROBOTRUN_APP_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/robotrun-desktop}
    ;;
Darwin)
    tui_asset="^robotrun-[0-9].*-macos-universal[.]tar[.]gz\$"
    desktop_asset="^robotrun-desktop-[0-9].*-macos-universal[.]dmg\$"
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

tmp=$(mktemp -d)
mount=
stage=
cleanup() {
    [ -z "$mount" ] || hdiutil detach -quiet -force "$mount" || true
    rm -rf "$tmp" ${stage:+"$stage"}
}
trap cleanup EXIT
trap 'exit 1' INT TERM

# Choose the release of product `$1` (tui or gui): sets $tag, and $base to where
# its files are. Without --version it is the newest stable one; GitHub's "latest
# release" is one for the whole repository, not one per product.
# ROBOTRUN_DOWNLOAD_URL names a mirror or a local file:// directory instead.
release() {
    if [ -n "${ROBOTRUN_DOWNLOAD_URL:-}" ]; then
        tag=$ROBOTRUN_DOWNLOAD_URL
        base=$ROBOTRUN_DOWNLOAD_URL
    else
        if [ -n "$version" ]; then
            tag=$1-v$version
        else
            [ -f "$tmp/releases" ] ||
                curl -fsSL -o "$tmp/releases" "https://api.github.com/repos/$repo/releases?per_page=100" ||
                die "cannot list the releases of $repo"
            # Pre-releases have a '-' after the version, which this skips.
            tag=$(grep -o "\"tag_name\": *\"$1-v[0-9][0-9.]*\"" "$tmp/releases" |
                head -n 1 | sed 's/.*"\([^"]*\)"$/\1/')
            [ -n "$tag" ] || die "no $1 release found at https://github.com/$repo/releases"
        fi
        base=https://github.com/$repo/releases/download/$tag
    fi
    curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || die "cannot download $base/SHA256SUMS"
}

# Download the release's file that matches `$1` to `$2`/$asset and check it
# against SHA256SUMS.
fetch() {
    line=$(awk -v pattern="$1" '{ sub(/^[*]/, "", $2) } $2 ~ pattern { print $1, $2; exit }' "$tmp/SHA256SUMS")
    [ -n "$line" ] || die "$tag has no file for $os on $arch"
    expected=${line%% *}
    asset=${line#* }
    say "downloading $asset ($tag)"
    curl -fSL --progress-bar -o "$2/$asset" "$base/$asset" || die "cannot download $base/$asset"
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$2/$asset" | cut -d ' ' -f 1)
    elif command -v shasum >/dev/null 2>&1; then
        actual=$(shasum -a 256 "$2/$asset" | cut -d ' ' -f 1)
    else
        die "need sha256sum or shasum to verify the download"
    fi
    [ "$actual" = "$expected" ] || die "checksum mismatch for $asset (expected $expected, got $actual)"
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
    release tui
    fetch "$tui_asset" "$tmp"
    tar -xzf "$tmp/$asset" -C "$tmp"
    cp "$tmp/${asset%.tar.gz}/robotrun" "$bin_dir/robotrun.new"
    chmod 755 "$bin_dir/robotrun.new"
    mv -f "$bin_dir/robotrun.new" "$bin_dir/robotrun"
    say "installed $bin_dir/robotrun"
fi

if [ -n "$desktop" ]; then
    release gui
    mkdir -p "$(dirname "$app_dir")"
    case $os in
    Linux)
        # Unpack the AppImage instead of running it as it is: that needs no
        # FUSE. It unpacks itself, so not in /tmp, which may be mounted noexec.
        stage=$(mktemp -d "$(dirname "$app_dir")/.robotrun-desktop.XXXXXX")
        fetch "$desktop_asset" "$stage"
        chmod 755 "$stage/$asset"
        (cd "$stage" && "./$asset" --appimage-extract >/dev/null) || die "cannot unpack $asset"
        [ -x "$stage/squashfs-root/AppRun" ] || die "$asset has no AppRun"
        rm -rf "$app_dir"
        mv "$stage/squashfs-root" "$app_dir"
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
        fetch "$desktop_asset" "$tmp"
        mkdir "$tmp/dmg"
        hdiutil attach -quiet -nobrowse -readonly -mountpoint "$tmp/dmg" "$tmp/$asset" || die "cannot open $asset"
        mount=$tmp/dmg
        [ -d "$mount/RobotRun.app" ] || die "$asset has no RobotRun.app"
        rm -rf "$app_dir"
        cp -R "$mount/RobotRun.app" "$app_dir"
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
