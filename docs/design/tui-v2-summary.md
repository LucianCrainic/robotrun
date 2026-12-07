# TUI v2 — summary

Branch `feature/tui-v2`, version **0.2.0**. Decisions and the phase records are in
[ADR 0002](../adr/0002-tui-v2.md) (§9–§13); the screen spec is [tui-v2.md](tui-v2.md);
the full configuration reference is [docs/configuration.md](../configuration.md).

## What changed

- **A redesigned terminal UI.** Rounded chrome with one header (project, environment chip,
  run state with a progress gauge and counts, verdict pill), a one-row footer (mode pill,
  keys by priority, toasts), and layout modes `split` · `stacked` · `explorer` · `detail`
  (`\` cycles, `z` zooms the focused pane, `<` `>` resize; narrow terminals stack
  automatically). Keys come from one declarative table that also generates the footer;
  `?` shows a one-screen cheat sheet grouped by task, checked against that table. Every
  fact has one home on screen, enforced by a render test over every state, layout and size.
- **Colour roles from the terminal palette:** blue focus and cursor (`tui.accent`,
  `mono` for the terminal foreground), yellow keys, aqua numbers and times, purple
  identity, real syntax colours in Source, one hue per footer mode.
- **Live console.** The Output tab shows Robot's unfinished line too, so the running
  test's name appears with a spinner as it starts; scrolling stops at the oldest line and
  holds still while new output arrives.
- **Test tree.** A fixed status column (`·` idle, `◌` queued, spinner, `✓ ✗ ↷`, faded when
  not in the viewed run), suites aggregating the worst child status with `done/total`,
  compact durations (slow tests stand out), `●`/`◐` selection marks, the running test
  marked and followed. Group totals are cached, so a 10 000-test tree draws its first
  frame faster than before.
- **Source tab.** Robot syntax highlighting (core tokenizer, linear on any input), a line
  gutter, a meta line with only what the source does not show (inherited tags, setup,
  teardown, timeout, template), and a result banner for the viewed run. On a suite row it
  shows every test of the suite, each with its status and failure message.
- **Global configuration** at `~/.config/robotrun/config.toml` (`$XDG_CONFIG_HOME`
  honoured; `--config` overrides), created with `robotrun --init-config [--force]` and
  shown with `robotrun --print-config`. Errors name file, line and key.
- **Python environments.** Discovery of the project venv, `$VIRTUAL_ENV`/`$CONDA_PREFIX`,
  virtualenvwrapper, pyenv, Poetry, Pipenv, conda, Hatch and configured search paths;
  each probed (Python and Robot versions, 3 s, 8 at a time). Resolution: `--python`/
  `--robot` > remembered choice > `environments.default` > project venv with Robot >
  active venv > `robot.command`. A fuzzy picker (`e`) groups them by source; the choice
  (including "robot on PATH") is remembered per project; a first-run prompt appears once
  when several candidates have Robot.
- **Run history.** Every run gets its own `run-YYYYMMDD-HHMMSS-NNNN` directory with Robot's
  native artifacts plus a `robotrun-run.toml` sidecar. The History tab (`H`/`3`) lists
  runs (verdict, age, counts, duration, scope, environment), views any run in the tree,
  pins (`p`), deletes with a confirmation that lists every directory (`d`, then `y`),
  merges marked runs with `rebot --merge` oldest first into a new run (`Space`, `m`), and
  opens the report/log (`o`/`O`). `X` resets the view and deletes nothing. Retention
  (`history.keep`, default 100) prunes only robotrun's own runs, never pinned runs, merges
  or their sources.
- **Durations** everywhere a result is shown (tree, banner, History, header).
- **Optional:** `tui.mouse` (click and wheel), `tui.notify` (`bell`/OSC 9 when a run ends),
  `y`/`Y` copy over OSC 52.
- **Robustness:** SIGTERM/SIGHUP restore the terminal and stop the run; bracketed paste
  never acts as keys; text copied or listed is stripped of control characters; quitting
  never waits on stuck background work for more than a second.

## Screenshots

Before (0.1, `develop`): [source](before/tokyonight-source.png) ·
[filters](before/tokyonight-filters.png) · [output](before/tokyonight-output.png) ·
[results](before/tokyonight-results.png) (also in `gruvbox-*` and `solarized-light-*`).

After (15 modes × 3 palettes in [after/](after/)), Tokyo Night:
[source](after/tokyonight-source.png) · [running](after/tokyonight-running.png) ·
[failed](after/tokyonight-failed.png) · [output](after/tokyonight-output.png) ·
[filters](after/tokyonight-filters.png) · [results](after/tokyonight-results.png) ·
[history](after/tokyonight-history.png) · [merge review](after/tokyonight-history-merge.png) ·
[delete confirmation](after/tokyonight-history-delete.png) ·
[environment picker](after/tokyonight-env-picker.png) ·
[zoomed explorer](after/tokyonight-zoom-explorer.png) ·
[zoomed detail](after/tokyonight-zoom-detail.png) · [stacked](after/tokyonight-stacked.png) ·
[narrow 80×24](after/tokyonight-narrow.png) · [wide 200×50](after/tokyonight-wide.png).
The same modes exist as `gruvbox-*.png` and `solarized-light-*.png`. Regenerate with
`cargo run -p robotrun --example snapshot -- <dir> all` and `rsvg-convert`.

## Configuration reference

```toml
[robot]
command = "robot"           # used when no environment is selected
variables = []              # e.g. ["ENV:local"]
pythonpath = []
extra_args = []             # an allowlist of safe Robot options
working_dir = ""            # empty = project root

[environments]
auto_detect = true
search_paths = []           # venvs or directories of venvs; ~ expands; relative = project
include = ["project", "active", "virtualenvwrapper", "pyenv", "poetry", "pipenv", "conda", "hatch"]
default = ""                # name, folder or interpreter used when nothing is remembered

[history]
dir = ".robotrun/results"   # relative = inside the project; ~ and absolute allowed;
                            # "{project}" = project name and path hash; not the project root
keep = 100                  # 0 = keep forever; enforced when a run starts

[tui]
icons = "unicode"           # unicode | nerd
accent = "default"          # default | red | green | yellow | blue | magenta | cyan
layout = "split"            # split | stacked | explorer | detail
split = 42                  # explorer share in percent, 25–75
show_durations = true
slow_test_secs = 1.0
syntax_highlighting = true
follow_running = true
mouse = false
notify = "off"              # off | bell | osc
```

Flags: `--config`, `--init-config [--force]`, `--print-config`, `--robot`, `--python`,
`--working-dir`, `--output-dir` (→ `history.dir`), `--pythonpath`, `--variable`,
`--robot-arg`, `--icons`, `--accent`, `--list`. Per-project state (remembered
environment, collapsed groups, layout, reset) lives under `~/.local/state/robotrun/`.

## Breaking changes

- **The project `robotrun.toml` is no longer read.** If one exists, robotrun shows a notice;
  move its settings to `~/.config/robotrun/config.toml` (or pass it with `--config`).
- **`robotrun.example.toml` is gone.** `robotrun --init-config` writes a commented default
  file instead.
- **`icons` and `accent` moved to `[tui]`**; the other 0.1 keys moved into `[robot]` and
  `[history]` (`output_dir` → `history.dir`), and `python` is no longer a file setting
  (pick an environment, set `environments.default`, or pass `--python`) — see the README's
  "Upgrading from 0.1".
- **Run directories are named `run-YYYYMMDD-HHMMSS-NNNN`** (0.1 used `run-<nanos>-<n>`; those
  are still listed and can be deleted with confirmation, but retention never prunes them)
  and carry a `robotrun-run.toml` sidecar; the default location is `.robotrun/results/`
  inside the project (add it to `.gitignore`), and `history.dir` may not be the project
  root itself.
- **Delete confirmation is `y` only** (never `Enter`). The old Results list is replaced by
  the History tab.

## Tests

| Gate | Outside the GUI | GUI |
|---|---:|---:|
| Baseline (`develop`) | 255 | 25 |
| Gate 1 (core) | 398 | 25 |
| Gate 2a (TUI foundation) | 415 | 25 |
| Gate 2b (TUI panes) | 487 | 25 |
| Gate 3 (integration, PTY flows, docs) | 517 | 25 |
| Gate 4 (stretch + review fixes) | **574** | **25** |

All pass with Robot Framework 7.5.1 and 7.0.1, 0 skipped; clippy `-D warnings` is clean;
the core depends on no UI crate. PTY tests drive the release binary through the main
flows with real Robot (first launch, environment detection and memory, run → fail →
rerun failures → merge with byte-identical source artifacts, reset, delete with
confirmation, signals, paste, mouse). The full list is in
[test-inventory.md](../adr/test-inventory.md). Performance against `develop`
([performance.md](../performance.md)): first frame −7…−15 %, startup ±3 %, peak RSS
≤ +4.5 %.
