#!/bin/sh
# RobotRun installer for macOS and Linux.
#
# Downloads a release from GitHub, checks its SHA-256 and installs it.
#
#   Terminal UI:  curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh
#   Desktop app:  curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --gui
#
# Run with --help for the options.
set -eu

repo=${ROBOTRUN_REPO:-LucianCrainic/robotrun}
version=${ROBOTRUN_VERSION:-}
bin_dir=${ROBOTRUN_BIN_DIR:-$HOME/.local/bin}
product=tui

usage() {
    cat <<EOF
Install RobotRun from https://github.com/$repo/releases

Usage: install.sh [--gui] [--version X.Y.Z] [--bin-dir DIR]

  --gui            Install the desktop app (RobotRun.app on macOS,
                   a launcher entry on Linux) instead of the terminal UI
  --version X.Y.Z  Install this version instead of the latest release
  --bin-dir DIR    Where to put the command (default: ~/.local/bin)

Environment: ROBOTRUN_VERSION, ROBOTRUN_BIN_DIR, ROBOTRUN_DOWNLOAD_URL,
             ROBOTRUN_APP_DIR (macOS app folder, default /Applications or ~/Applications)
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
    --gui) product=gui ;;
    --tui) product=tui ;;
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

need curl
need tar
need uname
need mktemp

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

case $product-$os in
tui-Linux) asset=robotrun-$arch-unknown-linux-musl.tar.gz ;;
tui-Darwin) asset=robotrun-$arch-apple-darwin.tar.gz ;;
gui-Linux) asset=robotrun-gui-$arch-unknown-linux-gnu.tar.gz ;;
gui-Darwin) asset=robotrun-gui-macos-universal.tar.gz ;;
*) die "unsupported system '$os' (RobotRun ships for macOS and Linux)" ;;
esac

# TUI and GUI are released under their own tags (tui-vX.Y.Z, gui-vX.Y.Z), so
# GitHub's single "latest release" is not enough: take the newest stable tag
# of this product. Pre-release tags (with a '-') are skipped.
if [ -n "$version" ]; then
    tag=$product-v$version
else
    tag=$(curl -fsSL "https://api.github.com/repos/$repo/releases?per_page=100" |
        grep -o "\"tag_name\": *\"$product-v[0-9][0-9.]*\"" |
        head -n 1 | sed 's/.*"\([^"]*\)"$/\1/') ||
        die "cannot list releases of $repo"
    [ -n "$tag" ] || die "no $product release found at https://github.com/$repo/releases"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT INT TERM
# ROBOTRUN_DOWNLOAD_URL points at a mirror (or a local file:// directory for testing).
base=${ROBOTRUN_DOWNLOAD_URL:-https://github.com/$repo/releases/download/$tag}

say "downloading $asset ($tag)"
curl -fSL --progress-bar -o "$tmp/$asset" "$base/$asset" || die "cannot download $base/$asset"
curl -fsSL -o "$tmp/SHA256SUMS" "$base/SHA256SUMS" || die "cannot download $base/SHA256SUMS"

expected=$(awk -v f="$asset" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$expected" ] || die "$asset is not listed in SHA256SUMS"
if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp/$asset" | cut -d ' ' -f 1)
elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$tmp/$asset" | cut -d ' ' -f 1)
else
    die "need sha256sum or shasum to verify the download"
fi
[ "$actual" = "$expected" ] || die "checksum mismatch for $asset (expected $expected, got $actual)"

tar -xzf "$tmp/$asset" -C "$tmp"
unpacked=$tmp/${asset%.tar.gz}
mkdir -p "$bin_dir"

case $product-$os in
tui-*)
    cp "$unpacked/robotrun" "$bin_dir/robotrun.new"
    chmod 755 "$bin_dir/robotrun.new"
    mv -f "$bin_dir/robotrun.new" "$bin_dir/robotrun"
    command_name=robotrun
    say "installed $bin_dir/robotrun"
    ;;
gui-Darwin)
    apps=${ROBOTRUN_APP_DIR:-/Applications}
    [ -n "${ROBOTRUN_APP_DIR:-}" ] || [ -w "$apps" ] || apps=$HOME/Applications
    mkdir -p "$apps"
    rm -rf "$apps/RobotRun.app"
    mv "$tmp/RobotRun.app" "$apps/RobotRun.app"
    # curl sets no quarantine flag, but a copy fetched another way may carry one.
    xattr -dr com.apple.quarantine "$apps/RobotRun.app" 2>/dev/null || true
    ln -sf "$apps/RobotRun.app/Contents/MacOS/robotrun-gui" "$bin_dir/robotrun-gui"
    command_name=robotrun-gui
    say "installed $apps/RobotRun.app (open it from Launchpad or Spotlight)"
    ;;
gui-Linux)
    share=${XDG_DATA_HOME:-$HOME/.local/share}
    dest=$share/robotrun-gui
    rm -rf "$dest"
    mkdir -p "$dest" "$share/applications" "$share/icons/hicolor/512x512/apps"
    cp -R "$unpacked/." "$dest/"
    chmod 755 "$dest/robotrun-gui"
    ln -sf "$dest/robotrun-gui" "$bin_dir/robotrun-gui"
    cp "$dest/robotrun.png" "$share/icons/hicolor/512x512/apps/robotrun.png"
    sed "s|^Exec=.*|Exec=$dest/robotrun-gui|" "$dest/robotrun-gui.desktop" \
        >"$share/applications/robotrun-gui.desktop"
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$share/applications" 2>/dev/null || true
    fi
    command_name=robotrun-gui
    say "installed $dest and a RobotRun entry in your applications menu"
    missing=$(ldd "$dest/robotrun-gui" 2>/dev/null | awk '/not found/ { print $1 }' | tr '\n' ' ')
    if [ -n "$missing" ] || ! (ldconfig -p 2>/dev/null | grep -q 'libvulkan\.so\.1'); then
        say "the desktop app needs Vulkan, xkbcommon, Wayland/X11 and fontconfig libraries;"
        say "on Debian/Ubuntu: sudo apt install libvulkan1 mesa-vulkan-drivers libxkbcommon-x11-0 libwayland-client0 libfontconfig1"
        [ -z "$missing" ] || say "missing now: $missing"
    fi
    ;;
esac

case ":$PATH:" in
*":$bin_dir:"*) ;;
*) say "add $bin_dir to your PATH to run '$command_name' from a terminal: export PATH=\"$bin_dir:\$PATH\"" ;;
esac
if ! command -v robot >/dev/null 2>&1; then
    say "Robot Framework was not found on PATH; RobotRun needs it to run tests:"
    say "  python3 -m pip install robotframework   (or point RobotRun at a Python with --python)"
fi
say "done"
