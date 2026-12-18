# robotrun-desktop

RobotRun as an installable desktop app: the `robotrun-web` server runs inside
the app on a free loopback port, and a native window shows its UI
([Tauri 2](https://v2.tauri.app): WKWebView on macOS, WebKitGTK on Linux).
Same UI, same engine, same history and saved test suites as the browser
version.

```text
RobotRun.app / robotrun-desktop
  ├─ robotrun_web::start(project, port 0)   the engine + server, in-process
  └─ native window ──▶ http://127.0.0.1:<port>/
```

The project comes from the command line (`robotrun-desktop <folder>`), else
the test suite opened last, else a folder picker. Closing the window during a
run asks first; quitting cancels the run, reaps Robot and saves state.

Started from Finder, the Dock or a desktop launcher, an app gets a minimal
`PATH` without pyenv, Homebrew or `~/.local/bin`. The app reads your login
shell's `PATH` at start, so `robot` and Python resolve as in a terminal. To
pick a different interpreter, use the environment chip in the title bar.

## Install

Released builds, for the current user (no sudo):

```bash
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop
```

On Linux this installs the app with its own WebKitGTK, GTK and libstdc++:
it works on any distribution with glibc 2.34+, including **RHEL / Rocky /
Alma 9**, which lack the WebKitGTK 4.1 Tauri 2 needs (how:
[releasing.md](../../docs/releasing.md#how-the-desktop-app-runs-on-rhel-9)).

With dnf instead:

- RHEL / Rocky / Alma 9: the release's `robotrun-desktop-*.el9.<arch>.rpm`,
  the same app in `/opt/robotrun-desktop`, system-wide.
- Fedora / RHEL 10: the release's `robotrun-desktop-*-1.<arch>.rpm` (system
  WebKitGTK 4.1; refused on RHEL 9).

Debian / Ubuntu can also install the release's `.deb`. On macOS it installs `~/Applications/RobotRun.app`. See
[releasing.md](../../docs/releasing.md) for every package.

## Build from source

One script does it on either OS:
[`packaging/desktop/build.sh`](../../packaging/desktop/build.sh). You need
[Rust](https://rustup.rs) and [pnpm](https://pnpm.io/installation) with
Node 20+.

### Linux (RPM, deb, AppImage)

```bash
packaging/desktop/build.sh deps      # once: WebKitGTK 4.1, GTK, librsvg, rpm-build … (sudo)
packaging/desktop/build.sh install   # build, then install
```

Building needs WebKitGTK 4.1, so not on RHEL 9 (the script says so and
points to the installer above). `install` uses the RPM on Fedora/openSUSE
(`dnf`/`zypper`) and the .deb on Debian/Ubuntu. Anywhere else it puts the
AppImage in `~/.local/bin` and adds a menu entry. Plain `build` only builds;
the packages land in `target/release/bundle/{rpm,deb,appimage}/`.
`BUNDLES=rpm` builds only the RPM.

| Installed | Where |
| --- | --- |
| RPM / deb | `/usr/bin/robotrun-desktop`, a `RobotRun` menu entry and icons; remove with `sudo dnf remove robot-run` or `sudo apt remove robot-run` |
| AppImage (build.sh) | `~/.local/bin/RobotRun.AppImage` and `~/.local/share/applications/robotrun-desktop.desktop` |
| install.sh | `~/.local/share/robotrun-desktop/`, `~/.local/bin/robotrun-desktop` and the same menu entry; remove with `install.sh --uninstall --desktop` |
| EL9 RPM (release) | `/opt/robotrun-desktop/`, `/usr/bin/robotrun-desktop`, a `RobotRun` menu entry; remove with `sudo dnf remove robotrun-desktop` |

### macOS (.app, .dmg)

```bash
packaging/desktop/build.sh install                                 # RobotRun.app → ~/Applications
TARGET=universal-apple-darwin packaging/desktop/build.sh build     # Apple silicon + Intel
```

The `.dmg` is in `target/[<TARGET>/]release/bundle/dmg/`. Builds are signed
ad hoc; the release workflow signs and notarizes with a Developer ID when its
Apple secrets are set.

## Develop

```bash
cd crates/robotrun-web/ui && pnpm build         # the UI the server embeds
cargo run -p robotrun-desktop -- examples/demo  # debug build in a window
```

The window shows the server's own pages, so UI work is the same as for
`robotrun-web`, including `pnpm dev` hot reload in a browser.

## Not done yet

- A Developer ID for signing and notarizing on macOS (the workflow is ready
  for the secrets).
- A dnf/apt repository, so `dnf upgrade` picks up new releases.

## Icons

`icons/` is generated from the pixel logo in `docs/brand/build.py`:
edit its grid, then run `python3 docs/brand/build.py --icons`.
