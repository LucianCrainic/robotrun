<h1 align="center">
  <img src="docs/readme-banner.svg" alt="RobotRun — Robot Framework test explorer and interactive runner">
</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-1.88%2B-9B481F" alt="Rust 1.88 or later">
  <img src="https://img.shields.io/badge/Ratatui-0.30.2-28544F" alt="Ratatui 0.30.2">
  <img src="https://img.shields.io/badge/Robot%20Framework-7.x-28544F" alt="Robot Framework 7.x">
  <img src="https://img.shields.io/badge/version-0.2.0-355F80" alt="Version 0.2.0">
  <img src="https://img.shields.io/badge/status-heavy%20development-785518" alt="Status: heavy development">
</p>

<p align="center">RobotRun is currently under heavy development.</p>

RobotRun is a terminal test explorer for Robot Framework projects. It reads your `.robot` files without importing anything, so you can browse, filter and select tests. It runs them with your own Robot Framework installation and keeps every run, so you can compare, rerun and merge results.

## Install

RobotRun runs on macOS and Linux and needs Robot Framework 7 installed in a Python environment or on `PATH`.

**Terminal UI** — downloads the binary for your platform into `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh
```

**Desktop app (experimental)** — installs `RobotRun.app` on macOS, or adds RobotRun to your applications menu on Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/LucianCrainic/robotrun/develop/install.sh | sh -s -- --gui
```

The script verifies the download against the release's `SHA256SUMS`; pass `--version X.Y.Z` to pin a version or `--help` for the options. You can also download archives and the macOS `.dmg` from [Releases](https://github.com/LucianCrainic/robotrun/releases). Opened from Finder or a launcher, the desktop app asks which project folder to open.

**From source** (Rust 1.88 or later):

```sh
cargo install --path crates/robotrun-cli --locked
```

Then, optionally:

```sh
robotrun --init-config
```

`robotrun --init-config` writes a commented configuration file to `~/.config/robotrun/config.toml` (or `$XDG_CONFIG_HOME/robotrun/config.toml`) with every setting at its default, then prints the path. It refuses to replace an existing file unless you add `--force`.

## Quick start

```sh
robotrun path/to/project      # or just `robotrun` inside the project
```

<img src="docs/explorer.svg" alt="RobotRun after a run with one failure: the test tree with statuses and durations, and the failed test's source with its result banner">

The explorer on the left shows directories, suites and tests. The detail pane on the right has three tabs: **1 Source**, **2 Output** and **3 History**. The keys that matter:

| Key | What it does |
|---|---|
| `Space` | select or unselect the test or group under the cursor (`a` selects everything matching, `u` clears) |
| `r` | review the selection, then `Enter` starts the run |
| `t` | run the test or group under the cursor (after the same review) |
| `F` | rerun the failures of the run on screen |
| `H` · `3` | open History: every run of this project |
| `e` | pick the Python environment that runs Robot |
| `f` · `/` | filter by tags, name, suite or directory · search names |
| `\` · `z` · `<` `>` | cycle the layout (split, stacked, explorer, detail) · zoom the focused pane · resize |
| `Tab` · `1` `2` `3` | switch between explorer and detail · show a tab |
| `y` | copy the test's full long name (`Project.Suite.Test`) or, in History, the run directory, via OSC 52 |
| `?` · `q` | every key, grouped by screen · quit (asks first while a run is active) |

Every run opens a review that shows what will run and the exact command. Nothing starts until you press `Enter`. `c` stops a run in progress, after asking you to confirm.

To list tests without opening the interface, run `robotrun --list` (combine it with `--tags` or `--search`). On a terminal, control characters in names, paths and tags are shown as `\u{…}` escapes; piped, the output keeps them as they are.

## Environments

RobotRun looks for Python environments when it opens a project:

- **project**: `.venv` and any directory with a `pyvenv.cfg` directly in the project, and `*/.venv` one level down
- **active**: `$VIRTUAL_ENV` and `$CONDA_PREFIX`
- **virtualenvwrapper** (`$WORKON_HOME` or `~/.virtualenvs`, plus `~/.venvs` and `~/venvs`), **pyenv**, **Poetry**, **Pipenv**, **conda** (Miniconda, Anaconda, Miniforge, Mambaforge, micromamba), **Hatch**
- any extra directories listed in `environments.search_paths`

Each interpreter is checked in the background for its Python and Robot Framework versions. The header shows the environment in use, for example `⬢ .venv · RF 7.5.1 · project`.

At startup, RobotRun uses the first of these that applies:

1. `--python` or `--robot` on the command line
2. the environment you last picked for this project
3. `environments.default` in the configuration file
4. the first project environment that has Robot Framework
5. the active `$VIRTUAL_ENV`
6. `robot.command` (default `robot`) on `PATH`

If you have never picked an environment for this project, no default is configured, no `--python`/`--robot` is given, and more than one environment has Robot Framework, the picker opens once so you can choose. Press `e` to change the environment later (`Ctrl+R` rescans). Your choice is remembered for this project and replaces a `--python`/`--robot` choice for the rest of the session. A run inside an environment uses `<env>/bin/python -m robot` (`Scripts\python.exe` on Windows) with `VIRTUAL_ENV` set and the environment's scripts directory first on `PATH`.

`--python <interpreter>` runs `<interpreter> -m robot`. `--robot <command>` runs a specific Robot executable. Either one overrides the remembered choice for that session.

## Run history

Each run gets its own directory. By default every project's runs are kept in one
`.robotrun` folder in your home directory, one folder per project, so nothing is written
into the repository:

```text
~/.robotrun/<project>-<hash>/run-YYYYMMDD-HHMMSS-NNNN/
    output.xml  log.html  report.html    # Robot's own files, never rewritten
    robotrun-run.toml                    # what RobotRun knows about the run
```

`<hash>` comes from the project's full path, so two projects with the same name keep
separate runs. Set `history.dir` to keep them elsewhere, for example
`dir = ".robotrun/results"` for the project itself.

In the History tab (`H` or `3`):

- `Enter` shows a run's results in the explorer tree; `l` opens its detail (`x` failures only, `o` opens the report, `O` opens the log).
- `p` pins a run so retention never removes it.
- `d` deletes the run under the cursor, or every marked run, after asking you to confirm: the dialog lists every directory (`j`/`k` scroll) and how many are pinned, and only `y` deletes (`Enter` does not; `n` or `Esc` keeps them).
- `Space` marks runs; `m` merges the marked runs with `rebot --merge` into a new run (after a review, like a test run). Sources are passed oldest first, so later results replace earlier ones.
- `X` (anywhere) resets the results: the tree goes back to neutral and **nothing is deleted**. The next run, or viewing a run, brings results back.

Retention: when a run starts, the oldest runs are deleted so that at most `history.keep` (default 100) remain. Pinned runs, merged runs and the sources of merged runs don't count, and retention never removes them. `keep = 0` keeps every run. Change the location with `history.dir` or `--output-dir`.

## Configuration

All settings live in one file shared by every project: `~/.config/robotrun/config.toml` (or `$XDG_CONFIG_HOME/robotrun/config.toml`). Command-line flags win over the file. `--config <file>` reads a different file, and `robotrun --print-config` shows the effective settings. RobotRun also keeps a small state file per project, under `~/.local/state/robotrun/`, for the remembered environment, collapsed tree nodes and layout. See [docs/configuration.md](docs/configuration.md) for every key, including `tui.mouse` (clicks and the wheel, off by default) and `tui.notify` (a bell or a desktop notification when a run finishes).

## Upgrading from 0.1 (breaking changes)

- **The project's `robotrun.toml` is no longer read.** If one exists, a notice tells you it is ignored. Move its settings into the global file (`robotrun --init-config` creates it). If one project needs its own settings, point to a file in the new format with `robotrun --config <file>`.
- **`robotrun.example.toml` is gone.** Run `robotrun --init-config` instead.
- **Settings are now grouped in sections:** `robot` → `[robot] command`, `python_paths` → `[robot] pythonpath`, `variables`, `extra_args` and `working_dir` → `[robot]`, `output_dir` → `[history] dir`. `icons` and `accent` moved to `[tui]`. `python` is no longer a file setting: pick an environment with `e`, set `[environments] default`, or pass `--python`.

## Workspace

| Crate | What it is |
|---|---|
| `crates/robotrun-core` | Discovery, filters, planning, execution and results, configuration, environments and run history, plus the UI-agnostic `Session` and `Engine` that every front-end drives. |
| `crates/robotrun-cli` | The `robotrun` terminal UI and CLI (package name `robotrun`). |
| `crates/robotrun-gui` | An **experimental** GPUI desktop window. Not published; CI builds and tests it on macOS and Linux only. |

```sh
cargo run -p robotrun -- examples/demo        # terminal UI
cargo run -p robotrun-gui -- examples/demo    # experimental desktop GUI
```

`cargo build` and `cargo test` cover the core and the TUI; pass `-p robotrun-gui` for the GUI. On Linux the GUI needs the system libraries listed in `.github/workflows/ci.yml`. See [docs/architecture.md](docs/architecture.md) for how the crates fit together.
