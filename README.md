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
  <img src="https://img.shields.io/badge/version-0.3.1-355F80" alt="Version 0.3.1">
  <img src="https://img.shields.io/badge/status-heavy%20development-785518" alt="Status: heavy development">
</p>

<p align="center">
  RobotRun is under heavy development: features, commands, configuration and file formats can change at any time.
</p>

<div align="center">

https://github.com/user-attachments/assets/895d6545-bea4-44c8-9913-32d321fd0f9a

<sub>Music: “Discovery” by <a href="https://www.scottbuckley.com.au">Scott Buckley</a>, <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>, shortened and levelled.</sub>

</div>

## 🧭 Contents

| | [💻 Terminal UI (TUI)](#-terminal-ui-tui) | [🪟 Desktop app (GUI)](#-desktop-app-gui) |
| --- | --- | --- |
| **Install** a published version | [Install the TUI](#install-the-tui) | [Install the GUI](#install-the-gui) |
| **Develop**: run your changes | [Develop the TUI](#develop-the-tui) | [Develop the GUI](#develop-the-gui) |
| **Release build** from source | [Build the TUI for release](#build-the-tui-for-release) | [Build the GUI for release](#build-the-gui-for-release) |

Also: [What is RobotRun?](#-what-is-robotrun) ·
[Packaging status](#-packaging-status) ·
[Before you start](#-before-you-start) ·
[Documentation](#-documentation) ·
[Contributing](#-contributing) ·
[License](#-license)

## 🤖 What is RobotRun?

RobotRun finds the [Robot Framework](https://robotframework.org) tests in a
project and lets you pick them in a tree, filter them by tag, watch them run,
rerun only the failures and merge the rerun into one result.

It comes as two apps that share the same engine, run history and environments:

| | 💻 TUI | 🪟 GUI |
| --- | --- | --- |
| Command | `robotrun` | `robotrun-desktop` |
| What it is | A terminal app in a single binary | A desktop app with a native window |
| Good for | Terminals, SSH sessions, servers | Everyday work on a desktop |
| Runs on | Linux, macOS | Linux, macOS, Windows |

## 📦 Packaging status

| Where | Systems | 💻 TUI | 🪟 GUI |
| --- | --- | --- | --- |
| Source code | Linux, macOS, Windows (GUI only) | ✅ Available | ✅ Available |
| GitHub Releases | Linux, macOS, Windows (GUI only) | ✅ [![TUI release](https://img.shields.io/github/v/release/LucianCrainic/robotrun?filter=tui-v*&label=release&color=355F80)](https://github.com/LucianCrainic/robotrun/releases?q=%22RobotRun+TUI%22) | ✅ [![GUI release](https://img.shields.io/github/v/release/LucianCrainic/robotrun?filter=gui-v*&label=release&color=355F80)](https://github.com/LucianCrainic/robotrun/releases?q=%22RobotRun+Desktop%22) |
| Installer script | Linux, macOS | ✅ Available | ✅ Available |
| Homebrew | macOS, Linux (TUI only) | 🚧 Planned | 🚧 Planned |
| dnf, from COPR | Fedora, RHEL / Rocky / Alma 9 and 10 | 🚧 Planned | 🚧 Planned |
| Cargo, from crates.io | Any system with Rust | 🚧 Planned | – |

✅ works today · 🚧 the install command is ready below, but nothing is published
there yet · – not offered

## 🧰 Before you start

**To run tests**, both apps need Python with Robot Framework 7:

```sh
python3 -m pip install robotframework
```

**To build from source**, you need [Rust](https://rustup.rs) 1.88 or later and
a copy of the code. The GUI also needs
[pnpm](https://pnpm.io/installation) with Node 20 or later.

```sh
git clone https://github.com/LucianCrainic/robotrun.git
cd robotrun
```

A build from a checkout is either:

- a **development build** (the default), marked with a `DEV` badge and its
  commit, such as `0.3.0-dev+<commit>`;
- a **release build**, when you set `ROBOTRUN_CHANNEL=release`.

---

## 💻 Terminal UI (TUI)

### Install the TUI

> [!NOTE]
> A command works once its channel is marked ✅ in
> [Packaging status](#-packaging-status).

**Installer script** (Linux, macOS; no sudo), into `~/.local/bin/robotrun`

```sh
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh
```

**Direct download**, from the
[TUI releases](https://github.com/LucianCrainic/robotrun/releases?q=%22RobotRun+TUI%22)
(`tui-v…`), for `x86_64` and `aarch64`:

| System | File |
| --- | --- |
| macOS (Apple silicon and Intel) | `robotrun-*-macos-universal.tar.gz` |
| Fedora, RHEL, openSUSE and other RPM systems | `robotrun-*.rpm` |
| Debian, Ubuntu and other deb systems | `robotrun_*.deb` |
| Any other Linux | `robotrun-*-linux-*.tar.gz` |

**Homebrew** (macOS, Linux)

```sh
brew install luciancrainic/tap/robotrun
```

**dnf** (Fedora, RHEL / Rocky / Alma 9 and 10)

```sh
sudo dnf install dnf-plugins-core             # RHEL, Rocky and Alma, once
sudo dnf copr enable luciancrainic/robotrun   # once
sudo dnf install robotrun
```

**Cargo** (any system with Rust)

```sh
cargo install robotrun --locked
```

<details>
<summary><b>Update or remove the TUI</b></summary>

| Installed with | Update | Remove |
| --- | --- | --- |
| Homebrew | `brew upgrade robotrun` | `brew uninstall robotrun` |
| dnf | `sudo dnf upgrade robotrun` | `sudo dnf remove robotrun` |
| Cargo | `cargo install robotrun --locked` | `cargo uninstall robotrun` |
| Installer script | Run it again | Run it with `sh -s -- --uninstall --tui` |
| `.rpm` or `.deb` | Install the new one | `sudo dnf remove robotrun` or `sudo apt remove robotrun` |

</details>

### Develop the TUI

A plain `cargo` command builds only the engine and the TUI.

```sh
# Run a debug build on the demo project the tests use
cargo run -- crates/robotrun-core/tests/fixtures/demo

# Run the tests
cargo test
```

`cargo run -- --help` lists the options, such as `--python`, `--tags` and
`--list`.

### Build the TUI for release

```sh
# Build target/release/robotrun
ROBOTRUN_CHANNEL=release cargo build --release

# Or build it and install it as ~/.cargo/bin/robotrun
ROBOTRUN_CHANNEL=release cargo install --path crates/robotrun-cli --locked
```

---

## 🪟 Desktop app (GUI)

### Install the GUI

> [!NOTE]
> A command works once its channel is marked ✅ in
> [Packaging status](#-packaging-status).

**Installer script** (Linux, macOS; no sudo), into `~/Applications/RobotRun.app`
on macOS, or `~/.local/share/robotrun-desktop` with a menu entry on Linux

```sh
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --desktop
```

**Direct download**, from the
[GUI releases](https://github.com/LucianCrainic/robotrun/releases?q=%22RobotRun+Desktop%22)
(`gui-v…`), for `x86_64` and `aarch64`:

| System | File |
| --- | --- |
| macOS (Apple silicon and Intel) | `robotrun-desktop-*.dmg` |
| Fedora, RHEL / Rocky / Alma 9 and 10, openSUSE | `robotrun-desktop-*.rpm` |
| Debian 12+, Ubuntu 22.04+ | `robotrun-desktop_*.deb` |
| Any other Linux with glibc 2.34+ | `robotrun-desktop-*.AppImage` |
| Windows 10 and 11 (`x86_64`) | `robotrun-desktop-*-setup.exe` |

The Windows installer needs no administrator. It is not signed yet: if Windows says it
protected your PC, choose **More info → Run anyway**.

**Homebrew** (macOS)

```sh
brew install --cask luciancrainic/tap/robotrun
```

**dnf** (Fedora, RHEL / Rocky / Alma 9 and 10)

```sh
sudo dnf install dnf-plugins-core             # RHEL, Rocky and Alma, once
sudo dnf copr enable luciancrainic/robotrun   # once
sudo dnf install robotrun-desktop
```

<details>
<summary><b>Update or remove the GUI</b></summary>

| Installed with | Update | Remove |
| --- | --- | --- |
| Homebrew | `brew upgrade --cask robotrun` | `brew uninstall --cask robotrun` |
| dnf | `sudo dnf upgrade robotrun-desktop` | `sudo dnf remove robotrun-desktop` |
| Installer script | Run it again | Run it with `sh -s -- --uninstall --desktop` |
| `.rpm` or `.deb` | Install the new one | `sudo dnf remove robotrun-desktop` or `sudo apt remove robotrun-desktop` |
| Windows installer | Run the new one | **Settings → Apps → Installed apps** |

</details>

### Develop the GUI

On Linux, install the system libraries once with `scripts/desktop.sh deps`
(it uses sudo). Then build the web UI, which is compiled into the app:

```sh
(cd crates/robotrun-desktop && pnpm install && pnpm build)
```

**In a window**

```sh
cargo run -p robotrun-desktop -- crates/robotrun-core/tests/fixtures/demo
```

**In the browser with hot reload**, using two terminals

```sh
# Terminal 1: the backend on port 7878
cargo run -p robotrun-desktop --features web --bin robotrun-web -- crates/robotrun-core/tests/fixtures/demo
```

```sh
# Terminal 2: the UI on http://localhost:5173
cd crates/robotrun-desktop && pnpm dev
```

**As an installed app**: `scripts/desktop.sh install` builds and installs
**RobotRun Dev**, which sits next to a released RobotRun without replacing it.

The [desktop app's README](crates/robotrun-desktop/README.md) covers its tests,
its features and the browser version, `robotrun-web`.

### Build the GUI for release

```sh
# Linux, once: WebKitGTK 4.1, GTK and the packaging tools (uses sudo)
scripts/desktop.sh deps

# Build the packages: .app and .dmg on macOS; .rpm, .deb and .AppImage on Linux;
# a setup .exe on Windows (in Git's bash)
ROBOTRUN_CHANNEL=release scripts/desktop.sh build

# Or build them and install the one for this system
ROBOTRUN_CHANNEL=release scripts/desktop.sh install
```

The packages are in `target/release/bundle/`.

- **macOS**: to build one app for both Apple silicon and Intel, add
  `TARGET=universal-apple-darwin`. Its packages are in
  `target/universal-apple-darwin/release/bundle/`.
- **RHEL / Rocky / Alma 9**: you can't build the GUI there, because the system
  has no WebKitGTK 4.1. The published `.rpm` and `.AppImage` include their own
  copy.

---

## 📚 Documentation

| Guide | What it covers |
| --- | --- |
| [Configuration](docs/configuration.md) | The configuration file, command-line flags, environments and run history |
| [Desktop app](crates/robotrun-desktop/README.md) | GUI features, settings, tests and design |
| [Architecture](docs/architecture.md) | How the engine, TUI and GUI fit together, and the repository layout |
| [Releasing](docs/releasing.md) | What a release contains, and how to publish one |
| [Website](website/README.md) | How to run the website, record the apps for it and publish it |

## 🤝 Contributing

Try RobotRun on your system and
[tell us how it went](https://github.com/LucianCrainic/robotrun/discussions), or
[open an issue](https://github.com/LucianCrainic/robotrun/issues/new/choose) for a
bug or a small improvement. To change the code, start with
[CONTRIBUTING.md](CONTRIBUTING.md). Coding agents follow [AGENTS.md](AGENTS.md).

## 📄 License

RobotRun is available under the [MIT License](LICENSE).
