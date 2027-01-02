# robotrun-desktop

RobotRun's graphical front-end. The Rust engine (`robotrun-core`) runs
natively in a small local server (axum, loopback only), and a
TypeScript/React UI (`ui/`) renders it. Same `Session`, same `Engine`, same
history, environments and saved test suites as the TUI.

The crate builds two binaries around one library (`robotrun_desktop::start`):

| Binary | What it is |
| --- | --- |
| `robotrun-desktop` | The installable desktop app: the server in-process on a free port and a native window showing it ([Tauri 2](https://v2.tauri.app): WKWebView on macOS, WebKitGTK on Linux, WebView2 on Windows). Needs the `desktop` feature (on by default). |
| `robotrun-web` | The same server and UI for a browser. Needs the `web` feature; with `--no-default-features --features web` it needs no WebKitGTK: handy on a headless Linux machine, reached through an SSH tunnel. |

```text
React UI (window or browser)  ──WebSocket /ws──▶  server (axum, 127.0.0.1)
  renders sections              Command JSON      Host task: Session + Engine
  sends commands           ◀── state / log ───    discovery, robot child process,
                                diffs             output.xml, history, environments
                           ◀── GET /runs/<id>/log.html (run artifacts)
```

The desktop app takes its project from the command line
(`robotrun-desktop <folder>`), else the test suite opened last. With neither
(the first launch), it opens on a welcome page where you add a test suite:
its folder, a name, and the Python environment its runs use (auto-detected,
one the app found, or a virtual environment or interpreter you browse to).
Saved suites are listed there and in the title bar's suite menu, which
switches between them and adds or manages suites at any time. Closing the
window during a run asks first; quitting cancels the run, reaps Robot and
saves state.

On Linux the app turns off WebKitGTK's DMABUF renderer
(`WEBKIT_DISABLE_DMABUF_RENDERER=1`) unless the variable is already set: with
a bundled WebKitGTK and the host's Mesa (the RHEL 9 packages), a GL failure
in that renderer aborts the whole window. Set it to `0` to keep the renderer.

Started from Finder, the Dock or a desktop launcher, an app gets a minimal
`PATH` without pyenv, Homebrew or `~/.local/bin`. The app reads your login
shell's `PATH` at start, so `robot` and Python resolve as in a terminal. To
pick a different interpreter, use the environment chip in the title bar.

## Install

This installs the newest release for the current user (no sudo), into
`~/Applications/RobotRun.app` on macOS:

```bash
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop
```

On Linux this installs the app with its own WebKitGTK, GTK and libstdc++:
it works on any distribution with glibc 2.34+, including **RHEL / Rocky /
Alma 9**, which lack the WebKitGTK 4.1 Tauri 2 needs (how:
[releasing.md](../../docs/releasing.md#how-the-desktop-app-runs-on-every-linux)).

The [GUI releases](https://github.com/LucianCrainic/robotrun/releases?q=%22RobotRun+Desktop%22)
also have an `.rpm` (the same app in `/opt/robotrun-desktop`, system-wide), a
`.deb`, an `.AppImage`, a `.dmg` and, for Windows, a `-setup.exe`: see
[the README](../../README.md#install-the-gui).

## Build from source

One script does it on every system:
[`scripts/desktop.sh`](../../scripts/desktop.sh). You need
[Rust](https://rustup.rs) and [pnpm](https://pnpm.io/installation) with
Node 20+.

### Development and release builds

A build from a checkout is a **development build**: it is called
*RobotRun Dev*, has the amber DEV icon
([`icons/dev/`](icons/dev), from [`tauri.dev.conf.json`](tauri.dev.conf.json)),
its own bundle id and its own command, `robotrun-desktop-dev`, so it installs
next to a released RobotRun instead of over it. Its status bar (bottom
left), window title and favicon say `DEV` and its exact build, e.g.
`v0.3.0-dev+1411dd7`; a release's status bar shows `RELEASE v0.3.0`. The terminal UI does the same: a `DEV` badge and the
version in its header, and in `robotrun --version`.

`ROBOTRUN_CHANNEL=release scripts/desktop.sh …` builds the release app, as
the release workflow does. Both builds share the configuration and test
suites in `~/.config/robotrun`.

### Linux (RPM, deb, AppImage)

```bash
scripts/desktop.sh deps      # once: WebKitGTK 4.1, GTK, librsvg, rpm-build … (sudo)
scripts/desktop.sh install   # build, then install
```

Building needs WebKitGTK 4.1, so not on RHEL 9 (the script says so and
points to the installer above). `install` uses the RPM on Fedora/openSUSE
(`dnf`/`zypper`) and the .deb on Debian/Ubuntu. Anywhere else it puts the
AppImage in `~/.local/bin` and adds a menu entry. Plain `build` only builds;
the packages land in `target/release/bundle/{rpm,deb,appimage}/`.
`BUNDLES=rpm` builds only the RPM.

| Installed | Where |
| --- | --- |
| RPM / deb (built here) | `/usr/bin/robotrun-desktop`, a `RobotRun` menu entry and icons; remove with `sudo dnf remove robot-run` or `sudo apt remove robot-run` |
| AppImage (desktop.sh) | `~/.local/bin/RobotRun-Dev.AppImage` and `~/.local/share/applications/robotrun-desktop-dev.desktop` (a release build: `RobotRun.AppImage`, `robotrun-desktop.desktop`) |
| install.sh | `~/.local/share/robotrun-desktop/`, `~/.local/bin/robotrun-desktop` and the same menu entry; remove with `install.sh --uninstall --desktop` |
| RPM (release) | `/opt/robotrun-desktop/`, `/usr/bin/robotrun-desktop`, a `RobotRun` menu entry; remove with `sudo dnf remove robotrun-desktop` |
| deb (release) | `/usr/bin/robotrun-desktop`, a `RobotRun` menu entry and icons; remove with `sudo apt remove robotrun-desktop` |

### macOS (.app, .dmg)

```bash
scripts/desktop.sh install                                 # RobotRun Dev.app → ~/Applications
ROBOTRUN_CHANNEL=release scripts/desktop.sh install        # RobotRun.app → ~/Applications
TARGET=universal-apple-darwin scripts/desktop.sh build     # Apple silicon + Intel
```

The `.dmg` is in `target/[<TARGET>/]release/bundle/dmg/`. Builds are signed
ad hoc; the release workflow signs and notarizes with a Developer ID when its
Apple secrets are set.

### Windows (setup .exe)

You need Visual Studio's C++ build tools, and [Git](https://git-scm.com) for its `bash`:

```bash
scripts/desktop.sh install   # RobotRun Dev, for the current user
```

The installer is in `target/release/bundle/nsis/`. The app is installed in
`%LOCALAPPDATA%\RobotRun`; remove it in **Settings → Apps**.

During a run a second `robotrun-desktop.exe` is in the Task Manager, also after you close
the window: it leads the run ([ADR 0004](../../docs/adr/0004-windows-desktop.md)). Installing
an update then asks first, and stops the run if you go on.

## Develop

One `package.json` at the crate root holds the UI and the Tauri CLI; the UI
sources and Vite config are in `ui/`.

```bash
cd crates/robotrun-desktop && pnpm install && pnpm build   # UI → ui/dist, embedded at compile time
demo=crates/robotrun-core/tests/fixtures/demo                    # or any Robot Framework project
cargo run -p robotrun-desktop -- $demo                     # debug build in a window
cargo run -p robotrun-desktop --features web --bin robotrun-web -- $demo --open   # in the browser
```

The UI bundle is embedded into both binaries at compile time, so a release
binary is self-contained. `robotrun-web` options: `[PATH]` (else the last
opened test suite, else `.`), `--port` (default 7878, `0` picks one),
`--open`, `--config`, `--no-gitignore`, `--python <interpreter>`,
`--robot <command>`, `--output-dir`. Without WebKitGTK (Linux), use
`--no-default-features --features web` instead of `--features web`. The
`web` feature is off by default so that the desktop packages, which hold every
binary Cargo builds, ship only `robotrun-desktop`.

### UI development with hot reload

```bash
cargo run -p robotrun-desktop --features web --bin robotrun-web -- crates/robotrun-core/tests/fixtures/demo   # backend on :7878
cd crates/robotrun-desktop && pnpm dev                              # UI on :5173, proxies /ws and /runs
```

Set `ROBOTRUN_WEB=http://127.0.0.1:<port>` for another backend port.

### Browser tests

`pnpm test` drives the built UI in the installed Chrome. Each test starts its
own `robotrun-web` with a stand-in `robot`, so it needs no Python and leaves
your settings and history alone.

```bash
cargo build -p robotrun-desktop --features web --bin robotrun-web
cd crates/robotrun-desktop && pnpm build && pnpm test
```

## Features

### Monitor mode

For long runs left on a screen: the title bar's **Monitor** button, `M`, or
`http://127.0.0.1:<port>/#monitor` in a second browser window. It shows the
whole suite as a heat map sized to fit the screen, progress, the test
running now, the failures as they land, the pace over time, and the latest
results. Under the heat map, a strip adds statistics (pass rate, throughput,
median and 90th-percentile test time, the longest test, the share of the run
spent in tests, and a histogram of test durations), the slowest tests,
progress per suite file with the failing suites first, and the pass/fail
trend of recent runs. The header shows the automatic-rerun setting, and
which rerun is running. Each card can be hidden in Settings → Monitor. `Esc`
closes it. It fills the window: the title bar's full screen button, or `F`,
works for the workspace and the monitor alike. While it is open it keeps the
screen awake (Screen Wake Lock) and hides an idle pointer.

### Rerunning failures automatically

The toolbar's rerun button has a menu (also in the run review) to rerun a
run's failures automatically: off, once, twice or three times. When a run
ends with failures, they are rerun until they pass or the attempts run out,
and then the run and its reruns are merged with `rebot --merge` into one run
with every test's final result, a combined log and report. The setting is
kept per project and shared with the TUI (`A` there). **Run all** (`⌘⇧A` /
`Ctrl+Shift+A`) reviews a run of the whole project.

### Resetting results

**Reset** in the toolbar (also in History, or `⌥X` / `Alt+X`) clears every test's pass and fail marks, so the explorer starts
blank again; the TUI's `X` does the same. Nothing is deleted: History keeps
every run, and opening one shows its results again. The reset is remembered
when the suite opens again.

### Notifications

The title bar's bell keeps every message the window showed (a run
cancelled, results cleared, an artifact that would not open) in one
scrolling list, newest first, with the warnings found while reading the
test files (a test RobotRun cannot pick out on its own, a duplicate name)
below them. The bell turns red for an unseen error, takes the accent
color with a count for unseen messages, and shows an amber dot when only
file warnings are there. Messages still pop up briefly in the corner;
**Clear** empties the list. The status bar keeps only the build and the
connection.

### Settings, themes and layout

The title bar's gear, `⌘,` or `#settings` opens the settings in a pane that
floats over the window. The workspace, or the monitor, stays in view behind
it and shows each change as it is made; drag the pane by its header to
uncover what it hides. `⌘K` searches every setting, and the results can be
changed right there. A setting that differs from its default carries a
**Reset**, and a page with such settings a **Restore defaults**. The pages:

- **Themes.** One light and one dark theme, shown by mode (System, Light,
  Dark). Built in: RobotRun, Gruvbox, Catppuccin, Tokyo Night, Solarized,
  Rosé Pine, Everforest, One (dark and light), Nord and Dracula. **Import**
  a scheme from a file (or paste it, or drop it on the Themes page): a
  RobotRun or VS Code theme, Base16/Base24, Alacritty, kitty, Ghostty, foot,
  WezTerm, Xresources, iTerm2 or Windows Terminal. The import opens in the theme
  editor, which previews the colors across the window, flags hard-to-read
  ones, and exports a theme as JSON. A theme is 24 colors; the translucent
  tokens are derived (`ui/src/themes/`).
- **Text & display.** Text size (11 to 18 px) and code text size (8 to
  32 px), typed or stepped; the interface and code fonts, from those
  installed; zoom, 70 % to 200 %, which grows text, icons and spacing
  together; animations (as the system, on or reduced); a 24- or 12-hour
  clock. In the desktop app `⌘=` / `⌘-` (`Ctrl` on Linux and Windows) change the zoom
  and `⌘0` resets it; in a browser it adds to the browser's own zoom.
- **Layout.** The explorer, dashboard and failures feed each dock left,
  right, above or below the tabs, or hide. Move them by dragging the grip
  in a pane's header onto a side of the window, from the grip's menu, or on
  the Layout page. The title bar's panes button shows and hides them.
- **Explorer & map.** How the test tree is ordered: natural, lexicographical
  (the default) or last modified, ascending or descending, with folders
  first or mixed in. It applies at once, at every level, and keeps what is
  expanded and selected. Also the row spacing, whether the tree follows the
  running test, and how the test map groups, orders and sizes its squares.
- **Runs & console.** Whether a run is reviewed first (when it is not, a run
  with problems still stops at the review), what shows when it starts and
  ends, line wrapping, automatic reruns, the Python environment and the
  folder where the suite's results go.
- **Robot options** and **Environment variables.** What the next run, or
  every run, gets on top of the configuration: every option of `robot`,
  with what it does (the ones RobotRun manages say why), and environment
  variables (the inherited ones listed with where each effective value comes
  from, set, unset or reset one by one). *Next run* overrides are used once
  and never saved; *every run* overrides are kept in the project state.
  **Clear changes** removes either layer, or both. Values whose names suggest a secret are never shown or sent back to
  the window. The run review lists the overrides a run uses. See
  [Execution overrides](../../docs/configuration.md#execution-overrides).
- **Monitor** and **Notifications.** The monitor's cards; which pop-up
  messages show and for how long; a sound when a run ends (off by default).
- **Shortcuts**, and **Backup & reset**: export and import every setting as
  one file, see what differs from the defaults, or reset it all.

Each setting is declared once, in `ui/src/components/settings/registry.tsx`:
its page, search, reset and default all come from there.

Settings are stored by the server in
`<config_home>/robotrun/web-settings.json`: the desktop app gets a new port
each launch, so the browser's `localStorage` (per origin) would forget them.
Every open window follows a change made in another.

### Closing the window during a run

A run does not stop when the window closes: the close dialog offers
**Quit, keep it running**, **Stop and quit** and **Cancel**, and quitting
any other way leaves the run going. Opening another test suite during a
run leaves it going too. The next time its suite opens, RobotRun
reconnects to it: the console from the start, the live statuses, the
monitor and **Stop**. Runs that ended while RobotRun was closed are listed
in History. If more than one run of the suite is in progress, History
lists the others with **Attach**. `robotrun-web` leaves the run going on
Ctrl-C. See
[Runs that outlive RobotRun](../../docs/configuration.md#runs-that-outlive-robotrun).

## Why a native server, not WebAssembly

The core spawns Robot Framework (`tokio::process`), walks the filesystem
(`ignore`), and writes run history and project state. A browser's WASM
sandbox can do none of that, so the engine runs natively and the browser is
only a view. VS Code is built the same way: a web UI over native processes.
The desktop app is that server with a system webview (Tauri's WKWebView or
WebKitGTK) pointed at it, so the same UI ships as an AppImage, RPM, deb and
dmg without changes.

## Design

- **Commands only.** The browser sends `Command`s (`src/wire.rs`, one per
  core `protocol::Command`) plus a few host requests: source text, opening a
  project, profiles. It never changes state itself.
- **Section diffs.** `src/view.rs` serializes the session into independent
  sections (`tree`, `selection`, `filter`, `statuses`, `plan`, `run`,
  `dialogs`, `history`, `environments`, `overrides`). The host re-sends only the sections
  whose JSON changed, at most every 60 ms.
- **Increments for what grows.** Results go out as per-test patches
  (`resultsPatch`). The `timeline` (when each test of the live run finished)
  is appended. A long run never re-sends what the browser already has. With
  4,000 tests running, an update is about 5 KB.
- **Canvas heat map.** The test map is drawn on a canvas, not one DOM node
  per test. Only the visible part is painted, and the animation loop runs
  only while a test is running or a cell is fading in. It draws just those
  cells, on a second canvas; the settled ones are repainted when they change.
- **Lists mount what is on screen.** The explorer, console, results and
  failures are virtualized, and console lines are classified as they are
  shown, so 10,000 tests or a full console cost what one screen costs.
- **Console cursor.** Console lines go out as `(epoch, from, lines)`, so a
  full 5,000-line buffer never has to be re-sent. The epoch changes with
  every run and every project.
- **Atomic project swap.** A `project` message is always followed by a full
  state; the browser applies both together.
- **Loopback only.** The server binds `127.0.0.1` and refuses a request
  whose `Host` or `Origin` is not its own. A page on another site cannot
  drive it, even through DNS rebinding.
- **Artifacts** are served by run id from that run's directory only.
- **Profiles** are stored in `<config_home>/robotrun/gui-profiles.toml`.
- **Theme.** The base light and dark tokens are CSS custom properties
  (`ui/src/theme.css`). The default theme follows the system.

## Not done yet

- A Developer ID for signing and notarizing on macOS (the workflow is ready
  for the secrets), and a signed installer on Windows.
- A dnf/apt repository, so `dnf upgrade` picks up new releases.

## Icons

`icons/` is generated from the pixel logo in `scripts/brand.py`:
edit its grid, then run `python3 scripts/brand.py --icons`.
