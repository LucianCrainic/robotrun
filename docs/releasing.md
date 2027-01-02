# Releasing

RobotRun ships for **Linux and macOS**, and its desktop app for **Windows** too. The two products are released
apart, each from its own tag and with its own GitHub release:

| Product | Tag | Release | Workflow |
| --- | --- | --- | --- |
| Terminal UI, `robotrun` | `tui-vX.Y.Z` | RobotRun TUI X.Y.Z | `release-tui.yml` |
| Desktop app, `robotrun-desktop` | `gui-vX.Y.Z` | RobotRun Desktop X.Y.Z | `release-gui.yml` |

Both take their version from `[workspace.package]` in `Cargo.toml`. A version
can be released for one product only; the other then skips that number.

## What a release contains

`<arch>` is `x86_64` or `aarch64` (`amd64` or `arm64` for a deb). Each release
also has a `SHA256SUMS`, which `install.sh` checks.

| TUI | For |
| --- | --- |
| `robotrun-X.Y.Z-linux-<arch>.tar.gz` | any Linux (what `install.sh` installs) |
| `robotrun-X.Y.Z-1.<arch>.rpm` | any RPM distribution |
| `robotrun_X.Y.Z_<arch>.deb` | any deb distribution |
| `robotrun-X.Y.Z-macos-universal.tar.gz` | macOS 11+, Apple silicon and Intel (what `install.sh` installs) |

The Linux binary is static, so none of its packages requires anything. It has no
AppImage: the `.tar.gz` holds one file that already runs everywhere, without
the FUSE an AppImage needs.

| GUI | For |
| --- | --- |
| `robotrun-desktop-X.Y.Z-linux-<arch>.AppImage` | any Linux with glibc 2.34+ (what `install.sh --desktop` unpacks) |
| `robotrun-desktop-X.Y.Z-1.<arch>.rpm` | Fedora, RHEL / Rocky / Alma 9 and 10, openSUSE: the same app under `/opt/robotrun-desktop` |
| `robotrun-desktop_X.Y.Z_<arch>.deb` | Debian 12+ and Ubuntu 22.04+ (uses the system's WebKitGTK 4.1) |
| `robotrun-desktop-X.Y.Z-macos-universal.dmg` | macOS 11+, Apple silicon and Intel (what `install.sh --desktop` installs) |
| `robotrun-desktop-X.Y.Z-windows-x86_64-setup.exe` | Windows 10 and 11: installs for the current user, and WebView2 where it is missing |

### How the desktop app runs on every Linux

Tauri 2 needs WebKitGTK 4.1 (libsoup 3). RHEL 9 and its rebuilds ship only
WebKitGTK 4.0 and Red Hat will not add 4.1 to RHEL 9, and the packages that
carry it have different names elsewhere. So the RPM and the AppImage bring their
own: both hold the contents of Tauri's AppImage, built on Ubuntu 22.04 (the
oldest base with WebKitGTK 4.1), with WebKitGTK, libsoup 3, GTK and glib.
`packaging/linux/appdir.sh` makes them run from glibc 2.34 (RHEL 9) up. It

- keeps one copy of each library: the AppImage holds `libX.so`, `libX.so.N`
  and `libX.so.N.M.P` as identical files, and the shorter names become
  relative symlinks to the fully versioned one;
- adds Ubuntu's libstdc++ and FreeType in `usr/lib/fallback`: WebKitGTK needs
  `GLIBCXX_3.4.30` and FreeType 2.11, and RHEL 9 has 3.4.29 and 2.10. The
  launcher uses each only where the host's is too old (`host-libraries.sh`).
  Elsewhere the host's must win: the Mesa of Fedora, openSUSE or Debian 13 needs
  a newer libstdc++ than the bundled one and would not load;
- rewrites the `hypot`/`hypotf` requirement of WebKitGTK, JavaScriptCore and
  cairo from `GLIBC_2.35` to the older, equivalent symbol version that every
  glibc has (`glibc-compat.py`, which refuses to redirect anything else);
- fails (`check-glibc.sh`) if anything still needs more than glibc 2.34.

`packaging/linux/package-gui.sh` then packs that directory as the AppImage and
as the RPM (`robotrun-desktop.spec`). The RPM requires what an AppImage leaves
to the system (GTK 3's stack, Mesa) by library name, since package names
differ between distributions.

The launcher (AppImage's `AppRun`) sets `PYTHONHOME`, `PYTHONPATH`,
`LD_LIBRARY_PATH` and `PATH` for the bundle; RobotRun gives the programs it
starts (your Python, Robot, your login shell) the environment from before it
(`robotrun_core::child_env`), so a venv's Python runs as in a terminal.

## The pipeline

`.github/workflows/ci.yml` runs on every push to `develop`, `main` and
`release/**` and every pull request: fmt, clippy and the tests on Linux and macOS
against Robot Framework 7.0 and 7.5, the same for the engine and the desktop app on
Windows, a build of `robotrun-web` without Tauri, the
UI build, the crate boundaries, ShellCheck, actionlint and a check that every
version number agrees (`scripts/check-versions.sh`).

`release-tui.yml` and `release-gui.yml` have the same jobs, but for **windows**:

1. **check** (`scripts/release.sh check`): the versions agree. For a tag, it must
   name that version, and CI must have passed on its commit (it waits for a run
   in progress).
2. **linux**, on x86_64 and aarch64: builds, packages
   (`packaging/linux/package-tui.sh`, `package-gui.sh`) and tests the packages in
   containers (`packaging/verify/linux-packages.sh`): Rocky Linux 9 and Debian 12,
   and for the GUI Fedora and openSUSE Tumbleweed too. Each installs the
   package, which must bring all it requires, then uses it as a normal user;
   does the same with `install.sh`; and removes both. For the GUI, "uses it"
   means that every library resolves, the host's Mesa included
   (`check-symbols.sh`), that the window loads the UI on a virtual display, and
   that the app runs the demo project's tests with a `.venv`
   (`desktop-linux.sh`, `drive-run.py`).
3. **macos**: builds one universal binary or app, installs it with `install.sh`
   and starts it (`desktop-macos.sh`).
4. **windows** (desktop app only): builds the installer, installs it, opens the app, runs
   the demo project with it and removes it (`desktop-windows.sh`). The runner is Windows
   Server: try the file on Windows 10 or 11 by hand.
5. **publish** (tags only, `scripts/release.sh publish`): the GitHub release with
   every file, `SHA256SUMS` and the install commands
   (`packaging/release-notes-{tui,gui}.md`). A tag with a `-` after the version
   (`gui-v0.4.0-rc.1`) is a pre-release, which `install.sh` skips unless asked
   for with `--version`. The TUI's also publishes the crates, when enabled.
6. **website** (after **publish**, but not for a pre-release): starts `website.yml`
   on `develop`, which publishes the website with the new version.

The workflows set `ROBOTRUN_CHANNEL=release`: without it a build of a checkout is
a development build (`0.3.0-dev+<commit>`, the amber DEV icon, *RobotRun Dev*).

A pushed `release/**` branch runs everything but **publish** and **website**:
download the packages from the run's artifacts to try them.

## Cutting a release

1. Branch `release/X.Y.Z` from `develop`.
2. Set the version in `[workspace.package]` in `Cargo.toml`, in the
   `robotrun-core` dependency in `crates/robotrun-cli/Cargo.toml`, in
   `crates/robotrun-desktop/package.json` and in the README's version badge
   (`scripts/check-versions.sh`, which CI runs, fails if they disagree). Run
   `cargo check` so `Cargo.lock` follows.
3. Push the branch and wait for CI and both dry runs to pass.
4. Merge the branch into `develop` and push it: the install command fetches
   `install.sh` from there, and CI must pass on the commit you tag.
5. Tag that commit for each product to release, and push the tags one by one:

   ```sh
   git tag tui-vX.Y.Z && git push origin tui-vX.Y.Z
   git tag gui-vX.Y.Z && git push origin gui-vX.Y.Z
   ```

## When a package channel goes live

The README lists every channel under
[Packaging status](../README.md#-packaging-status), and its install commands are
already written. Once a package installs with its command on a clean machine:

1. In the README's status table, replace that channel's `🚧 Planned` with
   `✅` and its badge from below. The badge reads the newest version from the
   channel, so later releases need no edit.
2. When every channel is live, remove the notes under *Install the TUI* and
   *Install the GUI*, and the 🚧 line of the legend.

The release workflows publish to GitHub Releases, and to crates.io when
`PUBLISH_CRATES` is set. Nothing publishes to Homebrew or COPR yet: create the
[`LucianCrainic/homebrew-tap`](https://github.com/LucianCrainic/homebrew-tap)
repository (`Formula/robotrun.rb`, `Casks/robotrun.rb`) and the
[`luciancrainic/robotrun`](https://copr.fedorainfracloud.org/coprs/luciancrainic/robotrun/)
COPR project (packages `robotrun` and `robotrun-desktop`) first.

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
# Desktop app
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop
# Both, a given version, or removal
sh install.sh --tui --desktop --version X.Y.Z
sh install.sh --uninstall
```

With dnf, system-wide (TUI, then desktop app):

```sh
sudo dnf install https://github.com/LucianCrainic/robotrun/releases/download/tui-vX.Y.Z/robotrun-X.Y.Z-1.x86_64.rpm
sudo dnf install https://github.com/LucianCrainic/robotrun/releases/download/gui-vX.Y.Z/robotrun-desktop-X.Y.Z-1.x86_64.rpm
```

## Optional settings

| Setting | Kind | Effect |
| --- | --- | --- |
| `PUBLISH_CRATES` = `true` | variable | the TUI release also publishes `robotrun-core` and `robotrun` to crates.io (versions already there are skipped) |
| `CARGO_REGISTRY_TOKEN` | secret | crates.io token for the above |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY` | secrets | sign the macOS app with a Developer ID (base64 `.p12`, its password, the identity name) instead of ad hoc |
| `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID` | secrets | with the above, notarize the app (an app-specific password) so a downloaded `.dmg` opens without a Gatekeeper prompt |

Without the Apple secrets the macOS app is signed ad hoc: `install.sh`
installs it without a prompt; an app from a `.dmg` downloaded with a browser
needs **System Settings → Privacy & Security → Open Anyway** once.

The Windows installer is not signed, so Windows shows *Windows protected your PC* until
many people have installed that file: **More info → Run anyway**. To sign it, get a
code-signing certificate and add its sign command to `bundle.windows` in
`tauri.conf.json` ([Tauri's guide](https://v2.tauri.app/distribute/sign/windows/));
ADR 0004 D7 says why the workflow does not have this yet.
