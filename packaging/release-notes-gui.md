RobotRun Desktop, the graphical app: explore, filter and run Robot Framework
tests in a window, on Linux, macOS 11 or later and Windows 10 or 11. The terminal UI has
[releases of its own](@REPO@/releases?q=%22RobotRun+TUI%22).

## Install

On Linux and macOS:

```sh
curl -fsSL @INSTALL@ | sh -s -- --desktop --version @VERSION@
```

This installs the app for you, without sudo: a menu entry and
`~/.local/bin/robotrun-desktop` on Linux, `~/Applications/RobotRun.app` on macOS.
Or download a package, as on Windows:

| System | File | Install |
| --- | --- | --- |
| Fedora, RHEL / Rocky / Alma 9 and 10, openSUSE | `robotrun-desktop-@VERSION@-1.<arch>.rpm` | `sudo dnf install ./robotrun-desktop-*.rpm` |
| Debian 12+, Ubuntu 22.04+ | `robotrun-desktop_@VERSION@_<arch>.deb` | `sudo apt install ./robotrun-desktop_*.deb` |
| Any other Linux with glibc 2.34+ | `robotrun-desktop-@VERSION@-linux-<arch>.AppImage` | `chmod +x` it and run it |
| macOS (Apple silicon and Intel) | `robotrun-desktop-@VERSION@-macos-universal.dmg` | open it and drag RobotRun to Applications |
| Windows 10 and 11 (x86_64) | `robotrun-desktop-@VERSION@-windows-x86_64-setup.exe` | open it; no administrator needed |

`<arch>` is `x86_64` or `aarch64` (`amd64` or `arm64` for the `.deb`). Check
downloads against `SHA256SUMS`.

The macOS app is not notarized. After a download with a browser, allow it once in
**System Settings → Privacy & Security → Open Anyway**; the install command
above avoids this.

The Windows installer is not signed. If Windows says it protected your PC, choose
**More info → Run anyway**. Installing over a RobotRun with a run in progress stops
that run; the installer asks first.

To run tests you need Python with Robot Framework 7:
`python3 -m pip install robotframework` (`py -m pip install robotframework` on Windows).
