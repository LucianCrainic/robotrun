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

## Build and install

One script does it on either OS:
[`packaging/desktop/build.sh`](../../packaging/desktop/build.sh).

### Linux (RPM, deb, AppImage)

```bash
packaging/desktop/build.sh deps      # once: WebKitGTK, GTK, librsvg, rpm-build … (sudo)
packaging/desktop/build.sh install   # build, then install
```

You also need [Rust](https://rustup.rs) and
[pnpm](https://pnpm.io/installation) with Node 20+.

`install` uses the RPM on Fedora/RHEL/openSUSE (`dnf`/`zypper`) and the .deb
on Debian/Ubuntu. Anywhere else it puts the AppImage in `~/.local/bin` and
adds a menu entry. Plain `build` only builds; the packages land in
`target/release/bundle/{rpm,deb,appimage}/`. `BUNDLES=rpm` builds only the
RPM.

| Installed | Where |
| --- | --- |
| RPM / deb | `/usr/bin/robotrun-desktop`, a `RobotRun` menu entry and icons; remove with `sudo dnf remove robot-run` or `sudo apt remove robot-run` |
| AppImage | `~/.local/bin/RobotRun.AppImage` and `~/.local/share/applications/robotrun-desktop.desktop` |

### macOS (.app, .dmg)

```bash
packaging/desktop/build.sh install   # RobotRun.app → ~/Applications
```

The `.dmg` is in `target/release/bundle/dmg/`. The app is not signed with a
Developer ID, so a copy downloaded from elsewhere gets a Gatekeeper warning.
One built on your own Mac opens normally.

## Develop

```bash
cd crates/robotrun-web/ui && pnpm build         # the UI the server embeds
cargo run -p robotrun-desktop -- examples/demo  # debug build in a window
```

The window shows the server's own pages, so UI work is the same as for
`robotrun-web`, including `pnpm dev` hot reload in a browser.

## Not done yet

- Signing and notarization (macOS), and repository metadata for publishing
  the RPM/deb.
- CI jobs to build the packages. Each package is built on its own OS and CPU
  architecture: the script builds for the machine it runs on.

## Icons

`icons/` is generated from the pixel logo in `docs/brand/build.py`:
edit its grid, then run `python3 docs/brand/build.py --icons`.
