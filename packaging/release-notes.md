## Install

RobotRun runs on Linux and macOS. It needs Robot Framework 7 in a Python
environment (`python3 -m pip install robotframework`).

### One command (Linux and macOS, no sudo)

```sh
# Terminal UI → ~/.local/bin/robotrun
curl -fsSL @RAW@ | sh -s -- --version @VERSION@

# Desktop app → menu entry + ~/.local/bin/robotrun-desktop (Linux), ~/Applications/RobotRun.app (macOS)
curl -fsSL @RAW@ | sh -s -- --desktop --version @VERSION@
```

On Linux the desktop app brings its own WebKitGTK, so this works on
**RHEL / Rocky / Alma 9**, which do not ship the WebKitGTK 4.1 it needs.
Remove either with `--uninstall` (add `--tui` or `--desktop` for just one).

### Packages

| System | Terminal UI | Desktop app |
| --- | --- | --- |
| RHEL / Rocky / Alma 9 | `sudo dnf install @DOWNLOAD@/robotrun-@VERSION@-1.x86_64.rpm` | `sudo dnf install @DOWNLOAD@/robotrun-desktop-@VERSION@-1.el9.x86_64.rpm`, or install.sh `--desktop` (above) |
| Fedora, RHEL 10 | `sudo dnf install @DOWNLOAD@/robotrun-@VERSION@-1.x86_64.rpm` | `sudo dnf install @DOWNLOAD@/robotrun-desktop-@VERSION@-1.x86_64.rpm` (not on RHEL 9: use the `.el9` one) |
| Debian, Ubuntu | install.sh, or the `.tar.gz` below | `robotrun-desktop_@VERSION@_amd64.deb` (`sudo apt install ./…deb`), or install.sh |
| Other Linux (glibc 2.34+) | install.sh, or the `.tar.gz` below | install.sh `--desktop`, or unpack `robotrun-desktop-x86_64-linux.tar.xz` anywhere and run `robotrun-desktop/AppRun` |
| macOS 11+ | install.sh, or the `.tar.gz` below | install.sh `--desktop`, or `RobotRun-@VERSION@-universal.dmg` |

ARM64 Linux builds are named `aarch64` (`arm64` for the .deb). The desktop
RPM's package is `robot-run` (`sudo dnf remove robot-run`); the RHEL 9 one is
`robotrun-desktop` (`sudo dnf remove robotrun-desktop`). Check downloads
against `SHA256SUMS`.

The macOS app is not notarized: a copy from the `.dmg` opens with
right-click → **Open** the first time (install.sh avoids the prompt).
