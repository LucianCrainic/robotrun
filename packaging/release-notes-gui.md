RobotRun Desktop, the graphical app: explore, filter and run Robot Framework
tests in a window, on Linux and macOS 11 or later. The terminal UI has
[releases of its own](@REPO@/releases?q=%22RobotRun+TUI%22).

## Install

```sh
curl -fsSL @INSTALL@ | sh -s -- --desktop --version @VERSION@
```

This installs the app for you, without sudo: a menu entry and
`~/.local/bin/robotrun-desktop` on Linux, `~/Applications/RobotRun.app` on macOS.
Or download a package:

| System | File | Install |
| --- | --- | --- |
| Fedora, RHEL / Rocky / Alma 9 and 10, openSUSE | `robotrun-desktop-@VERSION@-1.<arch>.rpm` | `sudo dnf install ./robotrun-desktop-*.rpm` |
| Debian 12+, Ubuntu 22.04+ | `robotrun-desktop_@VERSION@_<arch>.deb` | `sudo apt install ./robotrun-desktop_*.deb` |
| Any other Linux with glibc 2.34+ | `robotrun-desktop-@VERSION@-linux-<arch>.AppImage` | `chmod +x` it and run it |
| macOS (Apple silicon and Intel) | `robotrun-desktop-@VERSION@-macos-universal.dmg` | open it and drag RobotRun to Applications |

`<arch>` is `x86_64` or `aarch64` (`amd64` or `arm64` for the `.deb`). Check
downloads against `SHA256SUMS`.

The macOS app is not notarized. After a download with a browser, allow it once in
**System Settings → Privacy & Security → Open Anyway**; the install command
above avoids this.

To run tests you need Python with Robot Framework 7:
`python3 -m pip install robotframework`.
