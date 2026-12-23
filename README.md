<h1 align="center">
  <img src="docs/brand/readme-banner.svg" alt="RobotRun — Robot Framework test explorer and interactive runner">
</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.88%2B-9B481F" alt="Rust 1.88 or later">
  <img src="https://img.shields.io/badge/Ratatui-0.30.2-28544F" alt="Ratatui 0.30.2">
  <img src="https://img.shields.io/badge/React-19-28544F" alt="React 19">
  <img src="https://img.shields.io/badge/TypeScript-7-28544F" alt="TypeScript 7">
  <img src="https://img.shields.io/badge/Tauri-2-28544F" alt="Tauri 2">
  <img src="https://img.shields.io/badge/Robot%20Framework-7.x-28544F" alt="Robot Framework 7.x">
  <img src="https://img.shields.io/badge/version-0.2.0-355F80" alt="Version 0.2.0">
  <img src="https://img.shields.io/badge/status-heavy%20development-785518" alt="Status: heavy development">
</p>

<p align="center">
  RobotRun is under heavy development: features, commands, configuration and file formats can change at any time.
</p>

<p align="center">
  <a href="docs/media/robotrun.mp4">
    <img src="docs/media/robotrun.jpg" width="800" alt="RobotRun demo video: pick tests, watch them run, rerun the failures and merge the results">
  </a>
  <br>
  <a href="docs/media/robotrun.mp4">▶ Demo video</a> (44 seconds, 36.5 MB download)
  <br>
  <sub>Music: “Discovery” by <a href="https://www.scottbuckley.com.au">Scott Buckley</a>, <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>, shortened and levelled.</sub>
</p>

## Packaging status

Each badge shows the newest version a package source carries, read live
from that source. The Homebrew and COPR badges read *resource not found* until the
first package is published.

| Package manager | Source | Terminal UI | Desktop app |
| --- | --- | --- | --- |
| Homebrew (macOS, Linux) | tap [`luciancrainic/tap`](https://github.com/LucianCrainic/homebrew-tap) | [![Homebrew formula](https://img.shields.io/badge/dynamic/regex?url=https%3A%2F%2Fraw.githubusercontent.com%2FLucianCrainic%2Fhomebrew-tap%2Fmain%2FFormula%2Frobotrun.rb&search=%28%3F%3Aversion%20%22%7C%2Fdownload%2Fv%29%28%5B0-9%5D%5B%5E%22%2F%5D%2A%29&replace=%241&label=formula&color=355F80)](https://github.com/LucianCrainic/homebrew-tap/blob/main/Formula/robotrun.rb) | [![Homebrew cask](https://img.shields.io/badge/dynamic/regex?url=https%3A%2F%2Fraw.githubusercontent.com%2FLucianCrainic%2Fhomebrew-tap%2Fmain%2FCasks%2Frobotrun.rb&search=%28%3F%3Aversion%20%22%7C%2Fdownload%2Fv%29%28%5B0-9%5D%5B%5E%22%2F%5D%2A%29&replace=%241&label=cask&color=355F80)](https://github.com/LucianCrainic/homebrew-tap/blob/main/Casks/robotrun.rb) |
| dnf (Fedora, RHEL / Rocky / Alma 9 and 10) | COPR [`luciancrainic/robotrun`](https://copr.fedorainfracloud.org/coprs/luciancrainic/robotrun/) | [![COPR](https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dluciancrainic%26projectname%3Drobotrun%26packagename%3Drobotrun%26with_latest_succeeded_build%3DTrue&query=%24.builds.latest_succeeded.source_package.version&label=COPR&color=355F80)](https://copr.fedorainfracloud.org/coprs/luciancrainic/robotrun/package/robotrun/) | [![COPR](https://img.shields.io/badge/dynamic/json?url=https%3A%2F%2Fcopr.fedorainfracloud.org%2Fapi_3%2Fpackage%3Fownername%3Dluciancrainic%26projectname%3Drobotrun%26packagename%3Drobotrun-desktop%26with_latest_succeeded_build%3DTrue&query=%24.builds.latest_succeeded.source_package.version&label=COPR&color=355F80)](https://copr.fedorainfracloud.org/coprs/luciancrainic/robotrun/package/robotrun-desktop/) |
| Direct download | GitHub Releases | [![GitHub release](https://img.shields.io/github/v/release/LucianCrainic/robotrun?label=release&color=355F80)](https://github.com/LucianCrainic/robotrun/releases/latest) | [![GitHub release](https://img.shields.io/github/v/release/LucianCrainic/robotrun?label=release&color=355F80)](https://github.com/LucianCrainic/robotrun/releases/latest) |

## Install

RobotRun runs on Linux and macOS. It runs your tests with Robot Framework 7,
so it needs Python with Robot Framework installed (`python3 -m pip install robotframework`).
It comes in two forms that share the same engine, history and saved suites:

- **TUI**, `robotrun`: a terminal app, one static binary.
- **GUI**, `robotrun-desktop`: a desktop app, with a native window on
  macOS and Linux.

### With a package manager

> [!NOTE]
> The Homebrew tap and the COPR repository are not published yet. Until
> they are, use the installer script or the release packages below.

```sh
# Homebrew (macOS, Linux)
brew install luciancrainic/tap/robotrun          # TUI
brew install --cask luciancrainic/tap/robotrun   # GUI (macOS)

# dnf: Fedora, and RHEL / Rocky / Alma 9 and 10
sudo dnf copr enable luciancrainic/robotrun      # once (RHEL: sudo dnf install dnf-plugins-core first)
sudo dnf install robotrun                        # TUI
sudo dnf install robotrun-desktop                # GUI
```

Upgrades then arrive with `brew upgrade` and `sudo dnf upgrade`.

### With the installer script (no sudo)

```sh
# TUI → ~/.local/bin/robotrun
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh
# GUI → ~/Applications/RobotRun.app (macOS), ~/.local/share/robotrun-desktop and a menu entry (Linux)
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop
```

The script checks each download against the release's `SHA256SUMS`. Use
`--version X.Y.Z` to install a specific version and `--uninstall` to remove
RobotRun. On Linux the GUI includes its own WebKitGTK, so it also runs on
RHEL / Rocky / Alma 9. Every release also ships `.rpm`, `.deb`, `.dmg` and
`.tar.gz` packages: see [docs/releasing.md](docs/releasing.md#what-a-release-contains).

## Build from source

You need [Rust](https://rustup.rs) 1.88 or later. To build the GUI you also
need [pnpm](https://pnpm.io/installation) with Node 20 or later.

```sh
git clone https://github.com/LucianCrainic/robotrun.git
cd robotrun
```

What you build from a checkout is a **development build**: it shows a `DEV`
badge and its commit (`0.2.0-dev+<commit>`). Set `ROBOTRUN_CHANNEL=release` to
build it as a release instead.

### TUI

The workspace's default members are the engine and the TUI, so a plain
`cargo` command builds only these two.

```sh
# Development: debug build, run against the demo suite the tests use
cargo run -- crates/robotrun-core/tests/fixtures/demo
cargo test

# Release: optimized binary at target/release/robotrun
ROBOTRUN_CHANNEL=release cargo build --release

# Install: the same, into ~/.cargo/bin/robotrun
ROBOTRUN_CHANNEL=release cargo install --path crates/robotrun-cli --locked
```

Run `robotrun --help` to see the options, such as `--python`, `--tags`,
`--list` and `--init-config`. [docs/configuration.md](docs/configuration.md)
describes the configuration file.

### GUI

The React UI is compiled into the binary, so build it before you build the
Rust code.

```sh
# Development: build the UI once, then run a debug build in a window
(cd crates/robotrun-desktop && pnpm install && pnpm build)
cargo run -p robotrun-desktop -- crates/robotrun-core/tests/fixtures/demo

# Development with hot reload: backend on :7878, UI on :5173
cargo run -p robotrun-desktop --features web --bin robotrun-web -- crates/robotrun-core/tests/fixtures/demo
(cd crates/robotrun-desktop && pnpm dev)
```

To build packages and install them, use
[`scripts/desktop.sh`](scripts/desktop.sh). It makes **RobotRun Dev**, which
installs next to a released RobotRun. With `ROBOTRUN_CHANNEL=release` it makes
the release app, **RobotRun**:

```sh
scripts/desktop.sh deps      # Linux, once: WebKitGTK 4.1, GTK and the packaging tools (uses sudo)
scripts/desktop.sh build     # macOS: .app and .dmg; Linux: .rpm, .deb and .AppImage
scripts/desktop.sh install   # build, then install the package for this system

ROBOTRUN_CHANNEL=release scripts/desktop.sh install   # the same, as the release app
```

The packages are written to `target/release/bundle/`. On macOS, `install`
copies `RobotRun Dev.app` (or `RobotRun.app`) to `~/Applications`. To build one
app for both Apple silicon and Intel, run
`TARGET=universal-apple-darwin scripts/desktop.sh build`: its packages are in
`target/universal-apple-darwin/release/bundle/`.
On Linux, `install` uses dnf or zypper for the RPM, apt for the `.deb`, and
otherwise copies the AppImage to `~/.local/bin`. RHEL 9 has no WebKitGTK 4.1,
so you can't build the GUI there: use the installer script instead.

To run the browser version (`robotrun-web`), see the
[desktop crate's README](crates/robotrun-desktop/README.md).
