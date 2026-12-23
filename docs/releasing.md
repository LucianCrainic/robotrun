# Releasing

RobotRun ships for **Linux and macOS** only. One tag, `vX.Y.Z`, releases both
products at the workspace version (`[workspace.package]` in `Cargo.toml`):

- the terminal UI, `robotrun` (crate `robotrun`, robotrun-core linked in);
- the desktop app, `robotrun-desktop` (Tauri 2 around the crate's web UI).

## What a release contains

| Asset | For |
| --- | --- |
| `robotrun-{x86_64,aarch64}-unknown-linux-musl.tar.gz` | TUI, any Linux (static binary) |
| `robotrun-X.Y.Z-1.{x86_64,aarch64}.rpm` | TUI, any RPM distribution (static binary, no dependencies) |
| `robotrun-{aarch64,x86_64}-apple-darwin.tar.gz` | TUI, macOS 11+ |
| `robotrun-desktop-{x86_64,aarch64}-linux.tar.xz` | desktop, any Linux with glibc 2.34+, **RHEL 9 included** (what `install.sh --desktop` installs) |
| `robotrun-desktop-X.Y.Z-1.el9.{x86_64,aarch64}.rpm` | desktop, **RHEL / Rocky / Alma 9** with dnf: the same app directory under `/opt/robotrun-desktop` |
| `robotrun-desktop-X.Y.Z-1.{x86_64,aarch64}.rpm` | desktop, Fedora and RHEL 10 (system WebKitGTK 4.1; package name `robot-run`; refused on RHEL 9) |
| `robotrun-desktop_X.Y.Z_{amd64,arm64}.deb` | desktop, Debian 12+ and Ubuntu 22.04+ |
| `robotrun-desktop-universal-macos.app.tar.gz` | desktop, macOS (what `install.sh --desktop` installs) |
| `RobotRun-X.Y.Z-universal.dmg` | desktop, macOS, by hand |
| `install.sh`, `SHA256SUMS` | the installer and the checksums it verifies |

### How the desktop app runs on RHEL 9

Tauri 2 needs WebKitGTK 4.1 (libsoup 3). RHEL 9 and its rebuilds ship only
WebKitGTK 4.0 (`webkit2gtk3`) and glib 2.68, and Red Hat will not add 4.1 to
RHEL 9. A native RPM therefore cannot install there: dnf refuses its
`Requires: webkit2gtk4.1`, and the release workflow checks that it does.

So the Linux desktop app also ships as `robotrun-desktop-<arch>-linux.tar.xz`:
the contents of Tauri's AppImage, built on Ubuntu 22.04 (the oldest base with
WebKitGTK 4.1), which bundle WebKitGTK, libsoup 3, GTK and glib.
Ubuntu's current WebKitGTK still needs a little more than RHEL 9 has, so
`packaging/linux/appdir.sh`:

- keeps one copy of each library: the AppImage holds `libX.so`, `libX.so.N`
  and `libX.so.N.M.P` as identical files (librsvg, gio, gobject,
  gdk-pixbuf, pango), and the shorter names become relative symlinks to the
  fully versioned one;
- bundles Ubuntu's libstdc++ (WebKitGTK needs `GLIBCXX_3.4.30`; RHEL 9 has
  3.4.29) and FreeType (WebKitGTK calls FreeType 2.11's COLRv1 functions;
  RHEL 9 has 2.10). Both keep their ABI, so the newer copy also serves host
  libraries such as Mesa and fontconfig;
- rewrites the `hypot`/`hypotf` requirement of WebKitGTK, JavaScriptCore and
  cairo from `GLIBC_2.35` to the older, equivalent symbol version that every
  glibc has (`packaging/linux/glibc-compat.py`, which refuses to redirect
  anything else);
- fails (`check-glibc.sh`) if anything still needs more than glibc 2.34;
- packs it with xz -9, as the EL9 RPM's payload is: WebKitGTK, JavaScriptCore
  and ICU's data are most of the size, and xz packs them a third smaller
  than gzip.

On Rocky Linux 9 the workflow then checks that every library and symbol
resolves (`packaging/verify/check-symbols.sh`) and that the app starts and
loads its UI.
The app directory's launcher (AppImage's `AppRun`) sets `PYTHONHOME`,
`PYTHONPATH`, `LD_LIBRARY_PATH` and `PATH` for the bundle; RobotRun gives the
programs it starts (your Python, Robot, your login shell) the environment
from before it (`robotrun_core::child_env`), so a venv's Python runs as in a
terminal.

It installs two ways on RHEL 9:

- **System-wide, with dnf**: `robotrun-desktop-X.Y.Z-1.el9.<arch>.rpm`
  (`packaging/linux/robotrun-desktop-el9.spec`, built on Rocky 9 by
  `el9-rpm.sh`) puts it in `/opt/robotrun-desktop` with
  `/usr/bin/robotrun-desktop` and a menu entry. Automatic dependencies are
  off because the libraries are bundled; it requires only what an AppImage
  leaves to the system (GTK 3's stack, Mesa), so dnf never looks for
  WebKitGTK 4.1. It conflicts with the native `robot-run` package.
- **Per user, no sudo**: `install.sh --desktop` unpacks it into
  `~/.local/share/robotrun-desktop` (no FUSE needed) with a menu entry and a
  `robotrun-desktop` command.

## The pipeline

`.github/workflows/ci.yml` runs on every push to `develop`/`main` and every
pull request: fmt, clippy and the tests on Linux and macOS against Robot
Framework 7.0 and 7.5, a build of `robotrun-web` without Tauri, the UI build,
the crate boundaries, ShellCheck, actionlint and a check that every version
number agrees (`scripts/check-versions.sh`).

`.github/workflows/release.yml` runs on `v*` tags, on pushes to `release/**`
and by hand:

1. **ci**: the CI workflow (tags only).
2. **version**: the tag must be `v` + the workspace version.
   The workflow sets `ROBOTRUN_CHANNEL=release`: without it a build of a
   checkout is a development build (`0.2.0-dev+<commit>`, the amber DEV
   icon, *RobotRun Dev*), and the TUI smoke test fails on one.
3. **tui**: builds the four TUI targets, smoke-tests them, makes the
   archives and, for Linux, the RPMs (`cargo generate-rpm`).
4. **desktop-linux**: builds the AppImage, rpm and deb on Ubuntu 22.04
   (x86_64 and aarch64) and turns the AppImage into the glibc 2.34
   `linux.tar.xz` (`appdir.sh`).
5. **desktop-el9**: builds the RHEL 9 RPM from that `linux.tar.xz` in a
   Rocky Linux 9 container (x86_64 and aarch64).
6. **desktop-macos**: builds one universal `RobotRun.app` and `.dmg`,
   checks both architectures and the signature, and starts the app until its
   window has loaded the UI (`packaging/verify/desktop-macos.sh`).
7. **verify-linux**: in **Rocky Linux 9** (x86_64 and aarch64) containers,
   as a normal user (not root, which can read any directory) with a copy of
   the demo project (`crates/robotrun-core/tests/fixtures/demo`) and its own
   `.venv` (Robot Framework from PyPI): installs the TUI and the desktop app
   with `install.sh` from the built files, checks that every library and
   symbol of the desktop app resolves, starts it on a virtual display until
   its window loads the UI, then runs every demo test through it with that
   `.venv`, as the UI would (`packaging/verify/desktop-linux.sh`,
   `drive-run.py`). It uninstalls, installs the TUI RPM with dnf, checks that
   dnf refuses the native desktop RPM, then installs the EL9 desktop RPM with
   dnf, checks that every file is readable by all users, starts it and runs
   the tests the same way and removes it. In **Fedora** it installs the native
   desktop RPM with dnf, starts it and runs the tests.
8. **publish** (tags only): uploads everything with `SHA256SUMS` and
   `install.sh` to a GitHub release whose notes
   (`packaging/release-notes.md`) give the install commands. A tag with a `-`
   (`v0.3.0-rc.1`) is a pre-release, which `install.sh` skips unless asked
   for with `--version`.
9. **crates** (optional): publishes `robotrun-core` and `robotrun`.

A pushed `release/**` branch runs steps 2–7 as a dry run: download the
packages from the run's artifacts to try them.

## Cutting a release

1. Branch `release/X.Y.Z` from `develop`.
2. Set the version in `[workspace.package]` in `Cargo.toml`, in the
   `robotrun-core` dependency in `crates/robotrun-cli/Cargo.toml`, in
   `crates/robotrun-desktop/package.json` and in the README's version badge
   (`scripts/check-versions.sh`, which CI runs, fails if they disagree). Run
   `cargo check` so `Cargo.lock` follows.
3. Push the branch and wait for the dry run to pass.
4. Tag and push the tag:

   ```sh
   git tag vX.Y.Z && git push origin vX.Y.Z
   ```

5. Merge the release branch into `develop`: the install command fetches
   `install.sh` from there.

## When a package channel goes live

The README lists every channel under
[Packaging status](../README.md#-packaging-status), and its install commands are
already written. Once a package installs with its command on a clean machine:

1. In the README's status table, replace that channel's `🚧 Planned` with
   `✅` and its badge from below. The badge reads the newest version from the
   channel, so later releases need no edit.
2. With the first GitHub release, remove the "No version is published yet"
   notice there.
3. When every channel is live, remove the notes under *Install the TUI* and
   *Install the GUI*, and the 🚧 line of the legend.

The release workflow publishes to GitHub Releases, and to crates.io when
`PUBLISH_CRATES` is set. Nothing publishes to Homebrew or COPR yet: create the
[`LucianCrainic/homebrew-tap`](https://github.com/LucianCrainic/homebrew-tap)
repository (`Formula/robotrun.rb`, `Casks/robotrun.rb`) and the
[`luciancrainic/robotrun`](https://copr.fedorainfracloud.org/coprs/luciancrainic/robotrun/)
COPR project (packages `robotrun` and `robotrun-desktop`) first.

GitHub Releases, TUI and GUI:

```markdown
[![GitHub release](https://img.shields.io/github/v/release/LucianCrainic/robotrun?label=release&color=355F80)](https://github.com/LucianCrainic/robotrun/releases/latest)
```

Homebrew, TUI then GUI:

```markdown
[![Homebrew formula](https://img.shields.io/badge/dynamic/regex?url=https%3A%2F%2Fraw.githubusercontent.com%2FLucianCrainic%2Fhomebrew-tap%2Fmain%2FFormula%2Frobotrun.rb&search=%28%3F%3Aversion%20%22%7C%2Fdownload%2Fv%29%28%5B0-9%5D%5B%5E%22%2F%5D%2A%29&replace=%241&label=formula&color=355F80)](https://github.com/LucianCrainic/homebrew-tap/blob/main/Formula/robotrun.rb)
[![Homebrew cask](https://img.shields.io/badge/dynamic/regex?url=https%3A%2F%2Fraw.githubusercontent.com%2FLucianCrainic%2Fhomebrew-tap%2Fmain%2FCasks%2Frobotrun.rb&search=%28%3F%3Aversion%20%22%7C%2Fdownload%2Fv%29%28%5B0-9%5D%5B%5E%22%2F%5D%2A%29&replace=%241&label=cask&color=355F80)](https://github.com/LucianCrainic/homebrew-tap/blob/main/Casks/robotrun.rb)
```

COPR, TUI then GUI:

```markdown
[![COPR](https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dluciancrainic%26projectname%3Drobotrun%26packagename%3Drobotrun%26with_latest_succeeded_build%3DTrue&query=%24.builds.latest_succeeded.source_package.version&label=COPR&color=355F80)](https://copr.fedorainfracloud.org/coprs/luciancrainic/robotrun/package/robotrun/)
[![COPR](https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dluciancrainic%26projectname%3Drobotrun%26packagename%3Drobotrun-desktop%26with_latest_succeeded_build%3DTrue&query=%24.builds.latest_succeeded.source_package.version&label=COPR&color=355F80)](https://copr.fedorainfracloud.org/coprs/luciancrainic/robotrun/package/robotrun-desktop/)
```

crates.io, TUI:

```markdown
[![crates.io](https://img.shields.io/crates/v/robotrun?label=crates.io&color=355F80)](https://crates.io/crates/robotrun)
```

## Installing

```sh
# Terminal UI
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh
# Desktop app (on RHEL 9 too)
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop
# Both, a given version, or removal
sh install.sh --tui --desktop --version X.Y.Z
sh install.sh --uninstall
```

System-wide on RHEL 9 with dnf (TUI, then desktop app):

```sh
sudo dnf install https://github.com/LucianCrainic/robotrun/releases/download/vX.Y.Z/robotrun-X.Y.Z-1.x86_64.rpm
sudo dnf install https://github.com/LucianCrainic/robotrun/releases/download/vX.Y.Z/robotrun-desktop-X.Y.Z-1.el9.x86_64.rpm
```

## Optional settings

| Setting | Kind | Effect |
| --- | --- | --- |
| `PUBLISH_CRATES` = `true` | variable | the release also publishes `robotrun-core` and `robotrun` to crates.io (versions already there are skipped) |
| `CARGO_REGISTRY_TOKEN` | secret | crates.io token for the above |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` | secrets | sign the macOS app with a Developer ID (base64 `.p12`, its password, the identity name) instead of ad hoc |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | secrets | with the above, notarize the app (an app-specific password) so a downloaded `.dmg` opens without a Gatekeeper prompt |

Without the Apple secrets the macOS app is signed ad hoc: `install.sh`
installs it without a prompt; a `.dmg` downloaded with a browser needs
right-click → **Open** once.
