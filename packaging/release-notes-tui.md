`robotrun`, the terminal UI: explore, filter and run Robot Framework tests from
a terminal. It is one binary, for Linux and macOS 11 or later. The desktop app
has [releases of its own](@REPO@/releases?q=%22RobotRun+Desktop%22).

## Install

```sh
curl -fsSL @INSTALL@ | sh -s -- --version @VERSION@
```

This puts `robotrun` in `~/.local/bin`, without sudo. Or download a package:

| System | File | Install |
| --- | --- | --- |
| Fedora, RHEL, openSUSE and other RPM systems | `robotrun-@VERSION@-1.<arch>.rpm` | `sudo dnf install ./robotrun-*.rpm` |
| Debian, Ubuntu and other deb systems | `robotrun_@VERSION@_<arch>.deb` | `sudo apt install ./robotrun_*.deb` |
| Any other Linux | `robotrun-@VERSION@-linux-<arch>.tar.gz` | unpack it and run `robotrun` |
| macOS (Apple silicon and Intel) | `robotrun-@VERSION@-macos-universal.tar.gz` | unpack it and run `robotrun` |

`<arch>` is `x86_64` or `aarch64` (`amd64` or `arm64` for a `.deb`). Check
downloads against `SHA256SUMS`.

To run tests you need Python with Robot Framework 7:
`python3 -m pip install robotframework`.
