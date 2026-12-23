#!/usr/bin/env bash
# Run by linux-packages.sh as root in a fresh container, with the repository at
# /repo and the packages at /dist. Installs this distribution's package, which
# must bring every library it needs, then install.sh's copy for one user, uses
# both as that user (root could read any directory, whatever its mode) and
# removes both.
#
#   in-container.sh tui|gui
set -euo pipefail

product=$1
arch=$(uname -m)
. /etc/os-release
echo "== $PRETTY_NAME, $arch"

# curl comes with the RPM distributions' images (RHEL's conflicts with curl).
tools=(python3 tar gzip)
case " $ID ${ID_LIKE:-} " in
*" rhel "* | *" fedora "*)
    install() { dnf install -y -q --setopt=install_weak_deps=False "$@"; }
    remove() { dnf remove -y -q "$@"; }
    kind=rpm
    tools+=(shadow-utils util-linux)
    [ "$product" = tui ] || tools+=(/usr/bin/xvfb-run xorg-x11-xauth iproute procps-ng findutils dejavu-sans-fonts)
    ;;
*suse*)
    install() { zypper -n -q install --no-recommends --allow-unsigned-rpm "$@"; }
    remove() { zypper -n -q remove "$@"; }
    kind=rpm
    tools+=(shadow util-linux)
    [ "$product" = tui ] || tools+=(xvfb-run xauth iproute2 procps findutils dejavu-fonts)
    ;;
*" debian "*)
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq
    install() { apt-get install -y -qq --no-install-recommends "$@"; }
    remove() { apt-get remove -y -qq "$@"; }
    kind=deb
    tools+=(curl python3-venv)
    [ "$product" = tui ] || tools+=(xvfb xauth iproute2 procps fonts-dejavu-core)
    ;;
*) echo "::error::no steps for $ID" >&2; exit 1 ;;
esac

step() { printf '\n== %s\n' "$*"; }
as_user() { runuser -u tester -- "$@"; }
# The one file in /dist that matches.
package() {
    local found
    mapfile -t found < <(compgen -G "/dist/$1")
    [ "${#found[@]}" = 1 ] && [ -f "${found[0]}" ] || { echo "::error::expected one $1 in /dist" >&2; exit 1; }
    echo "${found[0]}"
}

case $product-$kind in
tui-rpm) name=robotrun file=$(package "robotrun-[0-9]*.$arch.rpm") ;;
tui-deb) name=robotrun file=$(package "robotrun_*_$(dpkg --print-architecture).deb") ;;
gui-rpm) name=robotrun-desktop file=$(package "robotrun-desktop-[0-9]*.$arch.rpm") ;;
gui-deb) name=robotrun-desktop file=$(package "robotrun-desktop_*_$(dpkg --print-architecture).deb") ;;
esac

step "Install $(basename "$file") and what it requires"
install "$file"

step "A user with a project and its own .venv"
install "${tools[@]}"
useradd -m tester
as_user sh -ec 'cp -r /repo/crates/robotrun-core/tests/fixtures/demo ~/demo; rm -rf ~/demo/.robotrun'
if [ "$product" = gui ]; then
    as_user sh -ec 'python3 -m venv ~/demo/.venv; ~/demo/.venv/bin/pip install -q "robotframework>=7,<8"'
fi

# Use the command $1 as the user.
use() {
    if [ "$product" = tui ]; then
        as_user "$1" --version
        as_user "$1" /home/tester/demo --list >/dev/null
    else
        as_user /repo/packaging/verify/desktop-linux.sh "$1" /home/tester/demo /home/tester/demo/.venv/bin/python
    fi
}

step "The package's command works"
[ ! -d /opt/robotrun-desktop ] || /repo/packaging/verify/check-symbols.sh /opt/robotrun-desktop
use "/usr/bin/$name"

step "install.sh's copy works"
mkdir -p /srv/release
cp /dist/* /srv/release/
(cd /srv/release && sha256sum -- * >/tmp/sums && mv /tmp/sums SHA256SUMS)
chmod -R a+rX /srv/release
flag=--tui
[ "$product" = tui ] || flag=--desktop
as_user env ROBOTRUN_DOWNLOAD_URL=file:///srv/release sh /repo/install.sh "$flag"
if [ "$product" = gui ]; then
    /repo/packaging/verify/check-symbols.sh /home/tester/.local/share/robotrun-desktop
    as_user grep '^Exec=' /home/tester/.local/share/applications/robotrun-desktop.desktop
fi
use "/home/tester/.local/bin/$name"
as_user sh /repo/install.sh --uninstall "$flag"
[ ! -e "/home/tester/.local/bin/$name" ] && [ ! -e /home/tester/.local/share/robotrun-desktop ]

step "The package removes cleanly"
remove "$name"
[ ! -e "/usr/bin/$name" ] && [ ! -e /opt/robotrun-desktop ]
echo "== everything passed on $PRETTY_NAME"
