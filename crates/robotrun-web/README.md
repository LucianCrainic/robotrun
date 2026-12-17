# robotrun-web

RobotRun in the browser: the Rust engine (`robotrun-core`) runs natively in a
small local server, and a TypeScript/React UI renders it. Same `Session`,
same `Engine`, same history, environments and profiles as the TUI and the
desktop GUI.

```text
browser (React UI)  ──WebSocket /ws──▶  robotrun-web (axum, 127.0.0.1)
  renders sections      Command JSON     Host task: Session + Engine
  sends commands   ◀── state / log ───   discovery, robot child process,
                        diffs            output.xml, history, environments
                  ◀── GET /runs/<id>/log.html (run artifacts)
```

## Build and run

```bash
cd crates/robotrun-web/ui && pnpm install && pnpm build   # UI → ui/dist
cargo run -p robotrun-web --release -- examples/demo --open
```

The UI bundle is embedded into the binary at compile time, so the release
binary is self-contained. Options: `[PATH]` (else the last opened test suite,
else `.`), `--port` (default 7878, `0` picks one), `--open`, `--config`,
`--no-gitignore`, `--python <interpreter>`, `--robot <command>`,
`--output-dir`.

### Desktop app (macOS .app, Linux RPM / deb / AppImage)

The same server and UI in a native window:
[`crates/robotrun-desktop`](../robotrun-desktop/README.md). Build and install it
with `packaging/desktop/build.sh install`.

### Monitor mode

For long runs left on a screen: the title bar's **Monitor** button, `M`, or
`http://127.0.0.1:<port>/#monitor` in a second browser window. It shows the
whole suite as a heat map sized to fit the screen, progress and the expected
end time, the test running now, the failures as they land, the pace over
time, and the latest results. `F` toggles full screen and `Esc` closes it.
While it is open it keeps the screen awake (Screen Wake Lock) and hides an
idle pointer.

### Settings, themes and layout

The title bar's gear, `⌘,` or `#settings` opens the settings page:

- **Themes.** One light and one dark theme, shown by mode (System, Light,
  Dark). Built in: RobotRun, Gruvbox, Catppuccin, Tokyo Night, Solarized,
  Rosé Pine, Everforest, One (dark and light), Nord and Dracula. **Import**
  a scheme from a file (or paste it, or drop it on the page): a RobotRun or
  VS Code theme, Base16/Base24, Alacritty, kitty, Ghostty, foot, WezTerm,
  Xresources, iTerm2 or Windows Terminal. The import opens in the theme
  editor, which previews the colors across the window, flags hard-to-read
  ones, and exports a theme as JSON. A theme is 24 colors; the translucent
  tokens are derived (`ui/src/themes/`).
- **Layout.** The explorer, dashboard and failures feed each dock left,
  right, above or below the tabs, or hide. Move them by dragging the grip
  in a pane's header onto a side of the window, from the grip's menu, or on
  the Layout page. The title bar's panes button shows and hides them.
- Test map, console, run and monitor options, and a shortcut list.

Settings are stored by the server in
`<config_home>/robotrun/web-settings.json`: the desktop app gets a new port
each launch, so the browser's `localStorage` (per origin) would forget them.
Every open window follows a change made in another.

### UI development with hot reload

```bash
cargo run -p robotrun-web -- examples/demo       # backend on :7878
cd crates/robotrun-web/ui && pnpm dev            # UI on :5173, proxies /ws and /runs
```

Set `ROBOTRUN_WEB=http://127.0.0.1:<port>` for another backend port.

### Smoke test

With a server running on a fast suite, this runs it, switches to another
project and back, runs again, and checks the console, statuses, artifacts
and the server's origin and path guards:

```bash
node crates/robotrun-web/ui/scripts/smoke.mjs 7878 examples/live
```

## Why a native server, not WebAssembly

The core spawns Robot Framework (`tokio::process`), walks the filesystem
(`ignore`), and writes run history and project state. A browser's WASM
sandbox can do none of that, so the engine runs natively and the browser is
only a view. VS Code is built the same way: a web UI over native processes.
The same server can be wrapped later in a desktop shell (a system webview
such as Tauri's WebKitGTK/WKWebView pointed at it) to ship AppImage, RPM,
deb and dmg packages without changing the UI.

## Design

- **Commands only.** The browser sends `Command`s (`src/wire.rs`, one per
  core `protocol::Command`) plus a few host requests: source text, opening a
  project, profiles. It never changes state itself.
- **Section diffs.** `src/view.rs` serializes the session into independent
  sections (`tree`, `selection`, `filter`, `statuses`, `plan`, `run`,
  `dialogs`, `history`, `environments`). The host re-sends only the sections
  whose JSON changed, at most every 60 ms.
- **Increments for what grows.** Results go out as per-test patches
  (`resultsPatch`). The `timeline` (when each test of the live run finished)
  is appended. A long run never re-sends what the browser already has. With
  4,000 tests running, an update is about 5 KB.
- **Canvas heat map.** The test map is drawn on a canvas, not one DOM node
  per test. Only the visible part is painted, and the animation loop runs
  only while a test is running or a cell is fading in.
- **Console cursor.** Console lines go out as `(epoch, from, lines)`, so a
  full 5,000-line buffer never has to be re-sent. The epoch changes with
  every run and every project.
- **Atomic project swap.** A `project` message is always followed by a full
  state; the browser applies both together.
- **Loopback only.** The server binds `127.0.0.1` and refuses a request
  whose `Host` or `Origin` is not its own. A page on another site cannot
  drive it, even through DNS rebinding.
- **Artifacts** are served by run id from that run's directory only.
- **Profiles** use the GPUI front-end's file
  (`<config_home>/robotrun/gui-profiles.toml`), so both list the same suites.
- **Theme.** The GUI's light and dark tokens as CSS custom properties
  (`ui/src/theme.css`). The default theme follows the system.
