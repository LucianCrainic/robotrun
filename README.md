<h1 align="center">
  <img src="docs/readme-banner.svg" alt="RobotRun — Robot Framework test explorer and interactive runner">
</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.88%2B-9B481F" alt="Rust 1.88 or later">
  <img src="https://img.shields.io/badge/Ratatui-0.30.2-28544F" alt="Ratatui 0.30.2">
  <img src="https://img.shields.io/badge/Robot%20Framework-7.x-28544F" alt="Robot Framework 7.x">
  <img src="https://img.shields.io/badge/version-0.1.0-355F80" alt="Version 0.1.0">
  <img src="https://img.shields.io/badge/status-heavy%20development-785518" alt="Status: heavy development">
</p>

<p align="center">RobotRun is currently under heavy development.</p>

## Workspace

| Crate | What it is |
|---|---|
| `crates/robotrun-core` | Discovery, filters, planning, execution and results, plus the UI-agnostic `Session` and `Engine` that every front-end drives. |
| `crates/robotrun-cli` | The `robotrun` terminal UI and CLI (package name `robotrun`). |
| `crates/robotrun-gui` | An **experimental** GPUI desktop window. Not published; CI builds and tests it on macOS and Linux only. |

```sh
cargo run -p robotrun -- examples/demo        # terminal UI
cargo run -p robotrun-gui -- examples/demo    # experimental desktop GUI
```

`cargo build` and `cargo test` cover the core and the TUI; pass `-p robotrun-gui` for the GUI. On Linux the GUI needs the system libraries listed in `.github/workflows/ci.yml`. See [docs/architecture.md](docs/architecture.md) for how the crates fit together.
