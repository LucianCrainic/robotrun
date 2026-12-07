# Configuration reference

RobotRun reads **one configuration file shared by every project**. It also keeps a small
**state file per project** for what it remembers (the environment you picked, collapsed
tree nodes, layout), and writes a **sidecar** next to each run's Robot output. This page
describes all three.

- [The configuration file](#the-configuration-file)
- [`[robot]`](#robot) · [`[environments]`](#environments) · [`[history]`](#history) · [`[tui]`](#tui) · [`[gui]`](#gui)
- [Command-line flags](#command-line-flags)
- [Errors](#errors)
- [Per-project state](#per-project-state)
- [Run sidecar `robotrun-run.toml`](#run-sidecar-robotrun-runtoml)

## The configuration file

### Location

| Platform | File |
|---|---|
| Linux, macOS | `$XDG_CONFIG_HOME/robotrun/config.toml`, else `~/.config/robotrun/config.toml` |
| Windows | `%XDG_CONFIG_HOME%\robotrun\config.toml`, else `%USERPROFILE%\.config\robotrun\config.toml` |

macOS uses `~/.config` too, not `~/Library`. On Windows RobotRun does not use `%APPDATA%`:
the home directory is `%USERPROFILE%` (`%HOME%` if that is unset). `XDG_CONFIG_HOME` counts
only when it is set to an absolute path; an empty or relative value is ignored. When `HOME`
is unset or relative, RobotRun uses your account's home directory (on Linux and macOS, from
the password database). If no absolute home directory is known at all, RobotRun reads no
default configuration file and remembers no project state, and says so when it starts; it
never looks for them relative to the current directory.

`robotrun --config <file>` reads `<file>` instead. That file must exist. A missing default
file is not an error: RobotRun then uses the built-in defaults.

### Creating and checking it

```sh
robotrun --init-config            # write the commented default file, print its path
robotrun --init-config --force    # overwrite an existing file
robotrun --print-config           # show which file was read and the effective settings
```

`--init-config` writes to the `--config` path when you give one, creates missing
directories, and refuses to overwrite an existing file without `--force`. Every key in
the file it writes is set to its built-in default, so you can edit values in place.

`--print-config` prints `# <file>` (or `# built-in defaults (<file> does not exist)`), then
every section with the command-line flags applied and paths resolved for the project
(the current directory, or the `PATH` argument). It needs that path to exist but does not
need any tests in it. `--init-config`, `--print-config` and `--list` cannot be combined.

### Precedence

Built-in defaults < the file < command-line flags. A flag that takes one value replaces
the key; a repeatable flag (`--variable`, `--pythonpath`, `--robot-arg`) adds to the list.
Every key is optional; a missing key keeps its default.

### Paths

- Relative paths in `pythonpath`, `working_dir`, `history.dir` and
  `environments.search_paths` are inside the **project**: the directory you opened, or
  the directory of the suite file you opened.
  This also applies to the matching command-line flags, which are resolved against the
  project, not against your shell's directory.
- A leading `~` expands to your home directory in `pythonpath`, `working_dir`,
  `history.dir`, `environments.search_paths` and `environments.default`.
- `robot.command` and `--python`: a bare name (`robot`, `python3`) is looked up on
  `PATH`; a relative path with a directory (`bin/robot`) is inside the project.

## `[robot]`

How Robot Framework is started.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `command` | string | `"robot"` | The Robot Framework command. Used only when no Python environment is selected (see [`[environments]`](#environments)). Without an environment, merging runs uses the `rebot` next to it, so it must then be named `robot` (or `robot.exe`). |
| `variables` | list of strings | `[]` | Passed as `--variable`, e.g. `["ENV:local", "BROWSER:firefox"]`. |
| `pythonpath` | list of paths | `[]` | Passed as `--pythonpath`. |
| `extra_args` | list of strings | `[]` | Extra Robot options, one argument per item, e.g. `["--loglevel", "DEBUG"]`. |
| `working_dir` | path | `""` | The directory Robot runs in; empty means the project root. Must exist. |

`extra_args` accepts only complete long options that do not change which tests run or
where output goes: `--loglevel`, `--console`, `--consolewidth`, `--consolecolors`,
`--consolemarkers`, `--maxassignlength`, `--maxerrorlines`, `--reporttitle`,
`--logtitle`, `--tagdoc`, `--tagstatinclude`, `--tagstatexclude`, `--tagstatcombine`,
`--tagstatlink`, `--removekeywords`, `--flattenkeywords` (each with a value, as two items
or as `--option=value`), and the flags `--splitlog` and `--nostatusrc`. Anything else is
refused when a run is reviewed: selection, input files, listeners, argument files and
output paths are managed by RobotRun.

## `[environments]`

Which Python environments RobotRun lists in the environment picker (`e`) and uses to run
Robot.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `auto_detect` | bool | `true` | Look for environments in the sources listed in `include`. With `false`, only `search_paths` are searched, and with no `search_paths` either, nothing is searched and runs use `robot.command`. |
| `search_paths` | list of paths | `[]` | Extra places to look. Each entry is either an environment (a directory with `pyvenv.cfg`, `conda-meta/` or a Python interpreter) or a directory whose subdirectories are environments. Setting it adds the `configured` source. |
| `include` | list of sources | all but `configured` (below) | The sources to search. |
| `default` | string | `""` | The environment to use when a project has no remembered choice: an environment's name as the picker shows it, its directory, or its interpreter path. It must be one that discovery finds: a default that matches no discovered environment is ignored, with a notice, exactly as if it were empty (so the first-run picker still opens). Empty means none. |

Sources for `include` (the picker always lists them in this order, whatever order
`include` uses):

| Source | Where it looks |
|---|---|
| `project` | `.venv` and any directory with a `pyvenv.cfg` directly inside the project; `<dir>/.venv` one level down. `.git`, `node_modules`, `.robotrun` and `__pycache__` are skipped. |
| `active` | `$VIRTUAL_ENV` and `$CONDA_PREFIX` |
| `virtualenvwrapper` | the subdirectories of `$WORKON_HOME` (else `~/.virtualenvs`), `~/.venvs` and `~/venvs` |
| `pyenv` | `$PYENV_ROOT/versions/*` (else `~/.pyenv/versions/*`) and their `envs/*` |
| `poetry` | `~/.cache/pypoetry/virtualenvs/*`; on macOS also `~/Library/Caches/pypoetry/virtualenvs/*` |
| `pipenv` | `~/.local/share/virtualenvs/*` |
| `conda` | `~/miniconda3`, `~/anaconda3`, `~/miniforge3`, `~/mambaforge`, `~/micromamba`, `~/.conda` and their `envs/*` |
| `hatch` | `~/.local/share/hatch/env/virtual`, up to 4 levels down; on macOS also `~/Library/Application Support/hatch/env/virtual` |
| `configured` | `search_paths`; accepted in `include`, and added automatically when `search_paths` is not empty |

An environment is listed only when its interpreter exists (`bin/python`; on Windows
`Scripts\python.exe`, or `python.exe` at the root for conda and plain installations). The
same environment found by two sources is listed once, under the first. Each interpreter is
then checked in the background, at most 8 at a time with a 3 s limit each, for its Python
and Robot Framework versions.

**Which environment runs Robot.** At startup, the first of these that applies:

1. `--python` or `--robot` on the command line;
2. the environment you last picked for this project (from the [state file](#per-project-state)), if discovery still finds it;
3. `environments.default`;
4. the first `project` environment that has Robot Framework (while those are still being checked, the header says *resolving…* and a run uses the next step);
5. the environment of `$VIRTUAL_ENV`;
6. `robot.command` on `PATH`.

If none of 1–3 applies and more than one environment has Robot Framework, the picker opens
once after the checks finish. Picking an environment in the picker is remembered for the
project and replaces `--python`/`--robot` for the rest of the session. Picking the
`robot.command on PATH` row forgets the remembered environment, so the next start resolves
again from step 3. The environment cannot be changed while a run is active.

A run in an environment starts `<interpreter> -m robot` with `VIRTUAL_ENV` set to the
environment and its `bin` (`Scripts` on Windows) directory first on `PATH`.

## `[history]`

Where runs are kept. See also the [run sidecar](#run-sidecar-robotrun-runtoml).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `dir` | path | `".robotrun/results"` | The directory that holds one `run-YYYYMMDD-HHMMSS-NNNN` directory per run (local time). Relative paths are inside the project; absolute paths and `~/…` are used as given. `{project}` is replaced by the project's name and a hash of its full path, like the [state file](#per-project-state) name (`<name>-<8 hex digits>`, e.g. `api-596d2cdc`), so one absolute `dir` can serve every project, e.g. `"~/robot-runs/{project}"`, and two projects with the same directory name do not share runs. It must be a directory of its own: an empty `dir`, or one that is the project directory, the working directory or the current directory, is an error. |
| `keep` | integer ≥ 0 | `100` | How many runs to keep. Checked when a run starts: the oldest runs are deleted so that, with the new run, at most `keep` remain. Only runs with a readable sidecar are deleted this way: pinned runs, merged runs, the sources of merged runs, runs without a sidecar and runs whose sidecar cannot be read are never deleted and do not count. A merge does not count either. `0` keeps every run. |

Without `{project}`, an absolute `dir` is shared: every project then lists the same runs.

Only directories with a name RobotRun gives its runs are runs: `run-YYYYMMDD-HHMMSS-NNNN`,
and `run-<digits>-<digits>` from earlier versions. Anything else in `dir`, such as your own
`robot --outputdir` results, is not listed, never deleted by `keep` and cannot be deleted
from History.

## `[tui]`

Settings of the terminal interface. They are read only by `robotrun`.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `icons` | `"unicode"` \| `"nerd"` | `"unicode"` | Explorer glyphs. `nerd` needs a [Nerd Font](https://www.nerdfonts.com/). |
| `accent` | `"default"` \| `"red"` \| `"green"` \| `"yellow"` \| `"blue"` \| `"magenta"` \| `"cyan"` \| `"mono"` | `"default"` | The focus color (borders, cursor, active tab), taken from your terminal's palette. `default` is the palette's blue; `mono` uses the terminal's foreground. |
| `layout` | `"split"` \| `"stacked"` \| `"explorer"` \| `"detail"` | `"split"` | The layout for a project that has none saved. `split` puts the explorer left of the detail pane and switches to `stacked` (explorer on top) below 100 columns. `explorer` and `detail` show one pane. Once you change the layout with `\` (or `z` from a one-pane layout), the project remembers your choice. |
| `split` | integer, 25–75 | `42` | The explorer's width (`split`) or height (`stacked`) in percent of the screen. `<` and `>` change it by 5 and the project remembers it. |
| `show_durations` | bool | `true` | Show test durations in the explorer tree. |
| `slow_test_secs` | number ≥ 0 | `1.0` | Durations at or above this many seconds use the normal text color; shorter ones are dim. |
| `syntax_highlighting` | bool | `true` | Highlight `.robot` syntax in the Source tab. |
| `follow_running` | bool | `true` | During a run, the explorer cursor follows the running test until you move it. |
| `mouse` | bool | `false` | Clicks and the wheel. A click on a tree row moves the cursor there, on a History run moves History's cursor, on a tab title (`1 Source`, `2 Output`, `3 History`) shows that tab; the wheel scrolls the pane under the pointer. While a dialog is open, clicks do nothing. Off by default because capturing the mouse takes plain text selection away from the terminal: hold Shift (Option in iTerm2) to select text while it is on. |
| `notify` | `"off"` \| `"bell"` \| `"osc"` | `"off"` | What happens when a run finishes. `bell` rings the terminal bell (`BEL`). `osc` sends a desktop notification as OSC 9 (`ESC ] 9 ; robotrun: FAILED · ✓8 ✗2 BEL`), which iTerm2, WezTerm and kitty, among others, show; terminals without it ignore the sequence. tmux does not pass OSC 9 on to the outer terminal; use `bell` there. |

### Copying to the clipboard

`y` copies the Robot long name of the test or suite under the cursor (`Project.Suite.Test`, ready for `--test` or `--suite`), or, with History focused, the directory of the run under History's cursor. In the Source tab, `Y` copies the result message of the test on screen. RobotRun writes OSC 52 (`ESC ] 52 ; c ; <base64> BEL`, at most 48 KiB of text), so this works over SSH, but the terminal must allow programs to set the clipboard: in iTerm2 enable *Applications in terminal may access clipboard*; inside tmux use `set -g set-clipboard on`. A terminal that refuses OSC 52 ignores it, and the toast still says `Copied`.

## `[gui]`

Read by the experimental desktop GUI (`robotrun-gui`) only; the TUI ignores it.

```toml
[gui]
theme = "system"   # system (follow the OS appearance) | light | dark; --theme overrides it
accent = "default" # default | red | green | yellow | blue | magenta | cyan | mono
```

Unknown keys are errors when the GUI starts, reported with the file and line like the other sections.

### Test suite profiles

The GUI keeps named **test suites** (a suite folder and the Python that runs it) in their own file, `<config_home>/robotrun/gui-profiles.toml`. The window writes it: click the project name in the title bar to add, edit, forget or open a suite. You do not need to edit it by hand.

```toml
last = "Users API"   # opened when robotrun-gui starts without a PATH

[[profile]]
name = "Users API"
root = "/work/api-tests"                        # folder of .robot files, or one suite file
python = "/work/api-tests/.venv/bin/python"     # omitted: [environments] discovery picks one
```

A profile's `python` runs `python -m robot`, as `--python` would, so it replaces `--python` and `--robot` for that suite. A `PATH` given on the command line opens that folder, and uses the venv of a profile for the same folder unless `--python` or `--robot` is given. Every suite opened in the window shares the command line's `--config`, `--no-gitignore` and `--output-dir`. Without `--output-dir`, each suite keeps its own run history.

## Command-line flags

| Flag | Overrides | Notes |
|---|---|---|
| `--config <file>` | which file is read | The file must exist. |
| `--robot <command>` | `robot.command` | Also skips automatic environment selection for the session. Cannot be combined with `--python`. |
| `--python <interpreter>` | (no file key) | Runs `<interpreter> -m robot` (and `-m robot.rebot` for merges); skips automatic environment selection for the session. |
| `--working-dir <dir>` | `robot.working_dir` | |
| `--output-dir <dir>` | `history.dir` | `{project}` works here too. |
| `--pythonpath <dir>` | adds to `robot.pythonpath` | Repeatable. |
| `-v`, `--variable <name:value>` | adds to `robot.variables` | Repeatable. |
| `--robot-arg <arg>` | adds to `robot.extra_args` | Repeatable, one argument each, e.g. `--robot-arg=--loglevel --robot-arg=DEBUG`. |
| `--icons <style>` | `tui.icons` | |
| `--accent <color>` | `tui.accent` | |

`--tags`, `--search`, `--no-gitignore` and `--list` have no file setting. Picking an
environment in the picker replaces `--python`/`--robot` for the rest of the session.

## Errors

The configuration is read and checked before the terminal is touched, so a bad file never
leaves the terminal in a broken state. RobotRun prints the error and exits with status 1.
Unknown sections and unknown keys are errors (the TUI does not check `[gui]`). Each error names the
file, the line and the key:

```text
Error: Invalid configuration /home/me/.config/robotrun/config.toml:2: [robot].commnd: unknown field `commnd`, expected one of `command`, `variables`, `pythonpath`, `extra_args`, `working_dir`
Error: Invalid configuration /home/me/.config/robotrun/config.toml:2: [environments].include[1]: unknown variant `venv`, expected one of `project`, `active`, `virtualenvwrapper`, `pyenv`, `poetry`, `pipenv`, `conda`, `hatch`, `configured`
Error: Invalid configuration /home/me/.config/robotrun/config.toml:2: [tui].split: split must be 25 to 75 (percent), not 90
Error: Configuration /home/me/project/rr.toml does not exist
```

A 0.1-style file (top-level `robot = "robot"`, `icons = …`) is rejected with the same kind
of message; see [Upgrading from 0.1](../README.md#upgrading-from-01-breaking-changes) for
where each setting moved. A `robotrun.toml` inside the project is no longer read: when one
exists, the TUI shows a notice saying it is ignored, unless you pass that same file with
`--config`.

## Per-project state

What RobotRun remembers about a project is not configuration: it is written automatically
and you never need to edit it.

**Location:** `$XDG_STATE_HOME/robotrun/projects/<name>-<hash>.toml`, else
`~/.local/state/robotrun/projects/<name>-<hash>.toml` (on Windows, under `%USERPROFILE%`
the same way). `<name>` is the project directory's name with characters other than ASCII
letters, digits, `-`, `_` and `.` replaced by `_`; `<hash>` is 8 hex digits derived from
the project's full path, so two projects with the same name do not collide.

```toml
version = 1
environment = "/home/me/project/.venv/bin/python"
results_reset = false
collapsed = ["dir:/home/me/project/tests/api"]

[frontends.tui]
layout = "stacked"
split = 42
detail_tab = "history"
```

| Key | Meaning |
|---|---|
| `version` | The state format (1). |
| `environment` | The interpreter you picked; absent when nothing is remembered. |
| `results_reset` | `true` after `X` (reset results) until the next run or until you view a run. |
| `collapsed` | Collapsed explorer nodes (`dir:<path>` or `suite:<path>`); everything else is expanded. |
| `[frontends.tui]` | The TUI's view: `layout` (only after you choose one), `split`, and `detail_tab` (`source`, `output` or `history`). Zoom is not remembered. |

The file is saved when one of these changes and when you quit, by writing a temporary file
and renaming it over the old one. If the file cannot be read, RobotRun starts with
defaults, shows *Ignoring unreadable project state*, and replaces the file on the next
save. Deleting it makes RobotRun forget the project; it deletes no runs.

## Run sidecar `robotrun-run.toml`

Every run directory holds Robot's own `output.xml`, `log.html` and `report.html`, which
RobotRun never rewrites, and `robotrun-run.toml`, which records what Robot's files do not:

```toml
format = 1
start = "2026-12-06T20:17:46Z"
start_unix_ms = 1796588266717
elapsed_ms = 197
exit_code = 1
verdict = "failed"
scope = "T01 Authentication"
planned = ["<test id>", "…"]
command = "/home/me/project/.venv/bin/python -m robot --outputdir … -- /home/me/project"
merged_from = []
pinned = false

[counts]
passed = 2
failed = 1
skipped = 1

[environment]
name = ".venv"
path = "/home/me/project/.venv"
python = "3.14.2"
robot = "7.5.1"
```

| Key | Meaning |
|---|---|
| `format` | The sidecar format (1). |
| `start` | When the run started, UTC, for reading. |
| `start_unix_ms` | When the run started, in milliseconds since 1970; History is sorted by it. |
| `elapsed_ms` | How long the run took. |
| `exit_code` | Robot's (or rebot's) exit code; absent when the process gave none. |
| `verdict` | `passed`, `failed`, `cancelled` or `error`. |
| `scope` | What was run, as History shows it: a scope (`Selected matching tests`), a target (`T01 Authentication`, `2 failed tests`) or `merge of N runs`. |
| `planned` | The identities of the tests that were planned; empty for a merge. |
| `command` | The command line, for reading (it is never run from here). |
| `merged_from` | For a merge: the source run ids, in the order passed to rebot (oldest first). |
| `pinned` | Pinned runs are never removed by `history.keep`. Toggle with `p` in History. |
| `[counts]` | Passed, failed and skipped tests; absent when Robot wrote no `output.xml`. |
| `[environment]` | What the run used: for a discovered environment, its name, directory, and Python and Robot Framework versions; for `--python`, the environment that holds the interpreter (else the interpreter's path) with the versions when known; for `--robot`, the command itself, without versions. Absent only when the run used `robot.command` found on `PATH`. |

Unknown keys are ignored and missing keys take their defaults, so older and newer sidecars
both read. A run directory without a sidecar (for example one from an earlier version) is
still listed if it holds an `output.xml`; pinning it writes a minimal sidecar. A run whose
files cannot be read is listed as broken. A sidecar that is not a regular file, is larger
than 64 KiB, or does not parse makes its run broken; values that still read on their own,
such as `pinned` and `merged_from`, keep protecting runs from `keep`, and a pin never
overwrites such a sidecar. Deleting runs from History removes only directories with a run
name (see [`[history]`](#history)).
