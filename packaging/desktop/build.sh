#!/usr/bin/env bash
# Build (and optionally install) the RobotRun desktop app on this machine.
#
#   packaging/desktop/build.sh deps       Linux: install the system packages the build needs (sudo)
#   packaging/desktop/build.sh            build the packages for this OS
#   packaging/desktop/build.sh install    build, then install for the current user / system
#
# macOS → RobotRun.app and a .dmg      (install: copies RobotRun.app to ~/Applications)
# Linux → .rpm, .deb and .AppImage     (install: dnf/zypper for the rpm, apt for the deb,
#                                       else the AppImage into ~/.local/bin with a menu entry)
# BUNDLES=rpm (or deb, appimage, …) builds only those on Linux.
# Packages land in target/release/bundle/<kind>/.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
ui=$root/crates/robotrun-web/ui
desktop=$root/crates/robotrun-desktop
bundle=$root/target/release/bundle
os=$(uname -s)

say() { printf '\033[1m==> %s\033[0m\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

deps() {
    [ "$os" = Linux ] || die "deps is for Linux; on macOS install Xcode command line tools, Rust and pnpm"
    if has dnf; then
        sudo dnf install -y webkit2gtk4.1-devel gtk3-devel libsoup3-devel openssl-devel \
            librsvg2-devel libappindicator-gtk3-devel gcc gcc-c++ make pkgconf-pkg-config \
            curl wget file rpm-build
    elif has apt-get; then
        sudo apt-get update
        sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libssl-dev \
            librsvg2-dev libayatana-appindicator3-dev build-essential pkg-config \
            curl wget file rpm
    elif has zypper; then
        sudo zypper install -y webkit2gtk3-soup2-devel libopenssl-devel librsvg-devel \
            libappindicator3-1 gcc gcc-c++ make pkg-config curl wget file rpm-build
    else
        die "unknown package manager: install WebKitGTK 4.1, GTK 3, libsoup 3, OpenSSL and librsvg dev packages"
    fi
    has cargo || say "Rust is missing: https://rustup.rs"
    has pnpm || say "pnpm is missing: https://pnpm.io/installation (needs Node 20+)"
}

build() {
    has cargo || die "cargo not found: install Rust from https://rustup.rs"
    has pnpm || die "pnpm not found: https://pnpm.io/installation"
    if [ "$os" = Linux ] && ! pkg-config --exists webkit2gtk-4.1 2>/dev/null; then
        die "WebKitGTK 4.1 development files are missing: run '$0 deps' first"
    fi
    case $os in
        Darwin) bundles=app,dmg ;;
        Linux) bundles=${BUNDLES:-rpm,deb,appimage} ;;
        *) die "unsupported OS: $os" ;;
    esac
    say "Building the web UI"
    (cd "$ui" && pnpm install --frozen-lockfile && pnpm build)
    say "Building RobotRun ($bundles)"
    (cd "$desktop" && pnpm install --frozen-lockfile)
    # linuxdeploy (the AppImage tool) is itself an AppImage: run it without FUSE.
    (cd "$desktop" && APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=${NO_STRIP:-} pnpm tauri build --bundles "$bundles")
    say "Packages"
    find "$bundle" -maxdepth 2 \( -name '*.app' -o -name '*.dmg' -o -name '*.rpm' -o -name '*.deb' -o -name '*.AppImage' \) -print
}

install() {
    case $os in
        Darwin)
            app=$bundle/macos/RobotRun.app
            [ -d "$app" ] || die "no $app"
            mkdir -p "$HOME/Applications"
            rm -rf "$HOME/Applications/RobotRun.app"
            cp -R "$app" "$HOME/Applications/"
            say "Installed ~/Applications/RobotRun.app"
            ;;
        Linux)
            rpm=$(ls -t "$bundle"/rpm/*.rpm 2>/dev/null | head -1 || true)
            deb=$(ls -t "$bundle"/deb/*.deb 2>/dev/null | head -1 || true)
            image=$(ls -t "$bundle"/appimage/*.AppImage 2>/dev/null | head -1 || true)
            if [ -n "$rpm" ] && has dnf; then
                sudo dnf install -y "$rpm"
            elif [ -n "$rpm" ] && has zypper; then
                sudo zypper install -y --allow-unsigned-rpm "$rpm"
            elif [ -n "$deb" ] && has apt-get; then
                sudo apt-get install -y "$deb"
            elif [ -n "$image" ]; then
                mkdir -p "$HOME/.local/bin" "$HOME/.local/share/applications" "$HOME/.local/share/icons/hicolor/512x512/apps"
                install -m 755 "$image" "$HOME/.local/bin/RobotRun.AppImage"
                cp "$desktop/icons/icon.png" "$HOME/.local/share/icons/hicolor/512x512/apps/robotrun-desktop.png"
                cat >"$HOME/.local/share/applications/robotrun-desktop.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=RobotRun
GenericName=Robot Framework Test Runner
Comment=Explore, filter and run Robot Framework tests
Exec=$HOME/.local/bin/RobotRun.AppImage %f
Icon=robotrun-desktop
Terminal=false
Categories=Development;
DESKTOP
                say "Installed ~/.local/bin/RobotRun.AppImage and a menu entry"
            else
                die "nothing to install: build first"
            fi
            ;;
    esac
}

case ${1:-build} in
    deps) deps ;;
    build) build ;;
    install) build && install ;;
    *) die "usage: $0 [deps|build|install]" ;;
esac
