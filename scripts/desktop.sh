#!/usr/bin/env bash
# Build (and optionally install) the RobotRun desktop app on this machine.
#
#   scripts/desktop.sh deps       Linux: install the system packages the build needs (sudo)
#   scripts/desktop.sh            build the packages for this OS
#   scripts/desktop.sh install    build, then install for the current user / system
#
# macOS → RobotRun.app and a .dmg      (install: copies RobotRun.app to ~/Applications)
# Linux → .rpm, .deb and .AppImage     (install: dnf/zypper for the rpm, apt for the deb,
#                                       else the AppImage into ~/.local/bin with a menu entry)
# Windows → a setup .exe, in Git's bash (install: runs it, for the current user)
# BUNDLES=rpm (or deb, appimage, …) builds only those on Linux.
# TARGET=universal-apple-darwin (or another Rust target) cross-builds for it.
# Packages land in target/[<TARGET>/]release/bundle/<kind>/.
#
# A build here is a development build unless ROBOTRUN_CHANNEL=release (the
# release workflow sets it): "RobotRun Dev", with the amber DEV icon, its own
# bundle id and its own command (robotrun-desktop-dev), so it installs next to
# a released RobotRun and is told apart from it in the Dock, the app menu and
# its window title. ROBOTRUN_CHANNEL=release builds the release app.
#
# RHEL / Rocky / Alma 9 cannot build or run the rpm: they have no WebKitGTK 4.1.
# Install the released app there instead (see docs/releasing.md).
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
desktop=$root/crates/robotrun-desktop
target=${TARGET:-}
bundle=$root/target/${target:+$target/}release/bundle
os=$(uname -s)
export ROBOTRUN_CHANNEL=${ROBOTRUN_CHANNEL:-dev}
case $ROBOTRUN_CHANNEL in
    release) app_name=RobotRun bin_name=robotrun-desktop tauri_config=() ;;
    dev) app_name="RobotRun Dev" bin_name=robotrun-desktop-dev tauri_config=(--config tauri.dev.conf.json) ;;
    *) printf 'error: ROBOTRUN_CHANNEL must be release or dev, not %s\n' "$ROBOTRUN_CHANNEL" >&2; exit 1 ;;
esac

say() { printf '\033[1m==> %s\033[0m\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

# RHEL 9 and its rebuilds: WebKitGTK 4.0 only, and no libsoup 3 to build 4.1 on.
el9() {
    [ -r /etc/os-release ] || return 1
    # shellcheck disable=SC1091
    (. /etc/os-release && case " ${ID:-} ${ID_LIKE:-} " in *" rhel "*) [ "${VERSION_ID%%.*}" = 9 ] ;; *) false ;; esac)
}
el9_note() {
    die "RHEL 9 and its rebuilds have no WebKitGTK 4.1, which the desktop app needs to build or run.
Install the released app instead (it brings its own WebKitGTK):
  curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop"
}

deps() {
    [ "$os" = Linux ] || die "deps is for Linux; install Rust, pnpm and Xcode's command line tools (macOS) or Visual Studio's C++ build tools (Windows)"
    el9 && el9_note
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
        el9 && el9_note
        die "WebKitGTK 4.1 development files are missing: run '$0 deps' first"
    fi
    case $os in
        Darwin) bundles=app,dmg ;;
        Linux) bundles=${BUNDLES:-rpm,deb,appimage} ;;
        MINGW* | MSYS*) bundles=nsis ;;
        *) die "unsupported OS: $os" ;;
    esac
    say "Building the UI"
    (cd "$desktop" && pnpm install --frozen-lockfile && pnpm build)
    say "Building $app_name ($bundles, $ROBOTRUN_CHANNEL build)"
    # linuxdeploy (the AppImage tool) is itself an AppImage: run it without FUSE.
    if ! (cd "$desktop" && APPIMAGE_EXTRACT_AND_RUN=1 NO_STRIP=${NO_STRIP:-} \
        pnpm tauri build ${tauri_config[@]+"${tauri_config[@]}"} --bundles "$bundles" ${target:+--target "$target"}); then
        [ "$os" = Darwin ] || die "the build failed"
        # hdiutil sometimes cannot unmount the dmg it is writing ("Resource
        # busy"). Bundle again from the built app; naming `app` too keeps
        # the .app, which a dmg-only bundle run deletes.
        for attempt in 2 3; do
            say "Bundling again (attempt $attempt)"
            sleep 5
            if (cd "$desktop" && pnpm tauri bundle ${tauri_config[@]+"${tauri_config[@]}"} --bundles "$bundles" ${target:+--target "$target"}); then
                break
            fi
            [ "$attempt" = 3 ] && die "bundling failed three times"
        done
    fi
    say "Packages"
    find "$bundle" -maxdepth 2 \( -name '*.app' -o -name '*.dmg' -o -name '*.rpm' -o -name '*.deb' -o -name '*.AppImage' -o -name '*-setup.exe' \) -print
}

install() {
    case $os in
        Darwin)
            app=$bundle/macos/$app_name.app
            [ -d "$app" ] || die "no $app"
            mkdir -p "$HOME/Applications"
            rm -rf "$HOME/Applications/$app_name.app"
            cp -R "$app" "$HOME/Applications/"
            # The Dock and Finder cache icons by path: have them read this one.
            touch "$HOME/Applications/$app_name.app"
            say "Installed ~/Applications/$app_name.app"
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
                image_name=${app_name// /-}.AppImage
                icon=$desktop/icons/icon.png
                [ "$ROBOTRUN_CHANNEL" = dev ] && icon=$desktop/icons/dev/icon.png
                install -m 755 "$image" "$HOME/.local/bin/$image_name"
                cp "$icon" "$HOME/.local/share/icons/hicolor/512x512/apps/$bin_name.png"
                cat >"$HOME/.local/share/applications/$bin_name.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=$app_name
GenericName=Robot Framework Test Runner
Comment=Explore, filter and run Robot Framework tests
Exec=$HOME/.local/bin/$image_name %f
Icon=$bin_name
Terminal=false
Categories=Development;
DESKTOP
                say "Installed ~/.local/bin/$image_name and a menu entry"
            else
                die "nothing to install: build first"
            fi
            ;;
        MINGW* | MSYS*)
            setup=$(ls -t "$bundle"/nsis/*-setup.exe 2>/dev/null | head -1 || true)
            [ -n "$setup" ] || die "nothing to install: build first"
            "$setup"
            ;;
    esac
}

case ${1:-build} in
    deps) deps ;;
    build) build ;;
    install) build && install ;;
    *) die "usage: $0 [deps|build|install]" ;;
esac
