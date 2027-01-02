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
- [Execution overrides](#execution-overrides)
- [Runs that outlive RobotRun](#runs-that-outlive-robotrun)

## The configuration file

### Location

`$XDG_CONFIG_HOME/robotrun/config.toml`, else `~/.config/robotrun/config.toml`, on Linux,
macOS and Windows alike (macOS uses `~/.config` too, not `~/Library`, and Windows
`C:\Users\you\.config`, not `AppData`). `XDG_CONFIG_HOME` counts
only when it is set to an absolute path; an empty or relative value is ignored. When `HOME`
(`USERPROFILE` on Windows) is unset or relative, RobotRun uses your account's home
directory as the system knows it. If no absolute home directory is known at all, RobotRun reads no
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

`extra_args` accepts complete long options, with a value as two items or as
`--option=value`. An option that could change which tests run or where output goes is
refused when a run is reviewed, because RobotRun manages it: selecting tests, input files,
output paths, `--argumentfile`, `--prerunmodifier`, `--parser` and a custom `--console`
class. `--variable`, `--pythonpath` and `--listener`, `--include` and `--exclude` have a
place of their own: the keys above, or the [overrides](#execution-overrides). The apps list
every option of `robot`, with what it does and why RobotRun manages the ones you cannot set.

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
| `virtualenvwrapper` | the subdirectories of `$WORKON_HOME` (else `~/.virtualenvs`), `~/.venvs` and `~/venvs`; on Windows also `~/Envs` |
| `pyenv` | `$PYENV_ROOT/versions/*` (else `~/.pyenv/versions/*`, or `~/.pyenv/pyenv-win/versions/*` on Windows) and their `envs/*` |
| `poetry` | `~/.cache/pypoetry/virtualenvs/*`; on macOS also `~/Library/Caches/pypoetry/virtualenvs/*`, on Windows `~/AppData/Local/pypoetry/Cache/virtualenvs/*` |
| `pipenv` | `~/.local/share/virtualenvs/*` |
| `conda` | `~/miniconda3`, `~/anaconda3`, `~/miniforge3`, `~/mambaforge`, `~/micromamba`, `~/.conda` and their `envs/*`; also `miniconda3`, `anaconda3` and `miniforge3` in `~/AppData/Local` |
| `hatch` | `~/.local/share/hatch/env/virtual`, up to 4 levels down; on macOS also `~/Library/Application Support/hatch/env/virtual`, on Windows `~/AppData/Local/hatch/env/virtual` |
| `configured` | `search_paths`; accepted in `include`, and added automatically when `search_paths` is not empty |

An environment is listed only when its interpreter exists (`bin/python`; on Windows
`Scripts\python.exe`, or `python.exe` in the environment's own folder). The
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
environment and its `bin` directory first on `PATH`.

## `[history]`

Where runs are kept. See also the [run sidecar](#run-sidecar-robotrun-runtoml).

| Key | Type | Default | Meaning |
|---|---|---|---|
| `dir` | path | `"~/.robotrun/{project}"` | The directory that holds one `run-YYYYMMDD-HHMMSS-NNNN` directory per run (local time). By default every project's runs are kept in one `~/.robotrun` folder, a directory per project, and nothing is written into the project. Relative paths are inside the project; absolute paths and `~/…` are used as given. `{project}` is replaced by the project's name and a hash of its full path, like the [state file](#per-project-state) name (`<name>-<8 hex digits>`, e.g. `api-596d2cdc`), so one absolute `dir` can serve every project, e.g. `"~/robot-runs/{project}"`, and two projects with the same directory name do not share runs. It must be a directory of its own: an empty `dir`, or one that is the project directory, the working directory or the current directory, is an error. |
| `keep` | integer ≥ 0 | `100` | How many runs to keep. Checked when a run starts: the oldest runs are deleted so that, with the new run, at most `keep` remain. Only runs with a readable sidecar are deleted this way: pinned runs, merged runs, the sources of merged runs, runs without a sidecar and runs whose sidecar cannot be read are never deleted and do not count. A merge does not count either. `0` keeps every run. |

Without `{project}`, an absolute `dir` is shared: every project then lists the same runs, and
`keep` counts them together.

You can also set the folder for one project in the apps: **Results folder** in the GUI's
*Settings → Runs & console*, or in the TUI's run environment editor (`E`). It takes the same
paths as `dir`, is kept in the [project state](#per-project-state), is shared by both apps,
and replaces `dir` for that project. `--output-dir` wins over it when RobotRun starts. Runs
made before the change stay in the old folder; History lists the runs of the new one. The
folder cannot be changed during a run.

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
| `sort` | `"lexical"` \| `"natural"` \| `"modified"` | `"lexical"` | How the explorer orders the entries of every directory and suite. `lexical` is plain character order (`test10` before `test2`), RobotRun's order so far; `natural` compares runs of digits as numbers (`test2` before `test10`) and ignores case; `modified` puts the most recently changed files last (first with `sort_descending`). Tests inside a suite file keep their order in the file. In the GUI this is *Settings → Explorer*, saved with the GUI's settings. |
| `sort_descending` | bool | `false` | Reverse the order. |
| `directories_first` | bool | `true` | List folders before suite files at every level, whatever the order; `false` mixes them. |
| `notify` | `"off"` \| `"bell"` \| `"osc"` | `"off"` | What happens when a run finishes. `bell` rings the terminal bell (`BEL`). `osc` sends a desktop notification as OSC 9 (`ESC ] 9 ; robotrun: FAILED · ✓8 ✗2 BEL`), which iTerm2, WezTerm and kitty, among others, show; terminals without it ignore the sequence. tmux does not pass OSC 9 on to the outer terminal; use `bell` there. |

### `[tui.colors]`

RobotRun draws only with your terminal's palette: ANSI colors 0 to 15 plus the default foreground and background. With nothing set here it looks like your terminal theme. To give RobotRun its own theme, set colors the way Alacritty's `[colors]` does. Each color is `"#rrggbb"` or `"0xrrggbb"`, and any color you leave out stays the terminal's own.

| Table | Keys | What they color |
|---|---|---|
| `[tui.colors.primary]` | `foreground`, `background` | Default text and the whole background. |
| `[tui.colors.normal]` | `black`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `white` | ANSI 0–7: green, red and yellow are pass, fail and skip; blue is the default accent and directories; cyan is numbers, times and locations; magenta is headings and run ids; yellow is also keys. |
| `[tui.colors.bright]` | the same eight | ANSI 8–15. `bright.black` is muted text and unfocused borders. |

```toml
[tui.colors.primary]
foreground = "#ebdbb2"
background = "#282828"

[tui.colors.normal]
red = "#cc241d"
green = "#98971a"

[tui.colors.bright]
black = "#928374"
```

### Copying to the clipboard

`y` copies the Robot long name of the test or suite under the cursor (`Project.Suite.Test`, ready for `--test` or `--suite`), or, with History focused, the directory of the run under History's cursor. In the Source tab, `Y` copies the result message of the test on screen. RobotRun writes OSC 52 (`ESC ] 52 ; c ; <base64> BEL`, at most 48 KiB of text), so this works over SSH, but the terminal must allow programs to set the clipboard: in iTerm2 enable *Applications in terminal may access clipboard*; inside tmux use `set -g set-clipboard on`. A terminal that refuses OSC 52 ignores it, and the toast still says `Copied`.

## `[gui]`

Reserved for the experimental desktop GUI. Its contents are not read or checked yet.

## Command-line flags

| Flag | Overrides | Notes |
|---|---|---|
| `--config <file>` | which file is read | The file must exist. |
| `--robot <command>` | `robot.command` | Also skips automatic environment selection for the session. Cannot be combined with `--python`. |
| `--python <interpreter>` | (no file key) | Runs `<interpreter> -m robot` (and `-m robot.rebot` for merges); skips automatic environment selection for the session. |
| `--working-dir <dir>` | `robot.working_dir` | |
| `--output-dir <dir>` | `history.dir`, and the project's own results folder | `{project}` works here too. |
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
Unknown sections and unknown keys are errors (except inside `[gui]`). Each error names the
file, the line and the key:

```text
Error: Invalid configuration /home/me/.config/robotrun/config.toml:2: [robot].commnd: unknown field `commnd`, expected one of `command`, `variables`, `pythonpath`, `extra_args`, `working_dir`
Error: Invalid configuration /home/me/.config/robotrun/config.toml:2: [environments].include[1]: unknown variant `venv`, expected one of `project`, `active`, `virtualenvwrapper`, `pyenv`, `poetry`, `pipenv`, `conda`, `hatch`, `configured`
Error: Invalid configuration /home/me/.config/robotrun/config.toml:2: [tui].split: split must be 25 to 75 (percent), not 90
Error: Configuration /home/me/project/rr.toml does not exist
```

A 0.1-style file (top-level `robot = "robot"`, `icons = …`) is rejected with the same kind
of message; `robotrun --init-config` writes a file in the current format. A
`robotrun.toml` inside the project is no longer read: when one exists, the TUI shows a
notice saying it is ignored, unless you pass that same file with `--config`.

## Per-project state

What RobotRun remembers about a project is not configuration: it is written automatically
and you never need to edit it.

**Location:** `$XDG_STATE_HOME/robotrun/projects/<name>-<hash>.toml`, else
`~/.local/state/robotrun/projects/<name>-<hash>.toml`. `<name>` is the project directory's name with characters other than ASCII
letters, digits, `-`, `_` and `.` replaced by `_`; `<hash>` is 8 hex digits derived from
the project's full path, so two projects with the same name do not collide.

```toml
version = 1
environment = "/home/me/project/.venv/bin/python"
results_reset = false
collapsed = ["dir:/home/me/project/tests/api"]
rerun_failed = 2
results_dir = "~/robot-runs/{project}"

[overrides]
loglevel = "DEBUG:INFO"
include = ["smoke"]

[overrides.options]
dryrun = ["on"]
consolewidth = ["120"]

[overrides.env]
BASE_URL = "https://staging.example.test"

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
| `rerun_failed` | How many times a run's failures are rerun automatically when it ends (`A` in the TUI, the rerun menu in the GUI); absent means never. The chain ends in a `rebot --merge` of its runs. At most 5. |
| `results_dir` | The project's own [results folder](#history), as you typed it; absent when it uses `history.dir`. |
| `[overrides]` | The persistent [execution overrides](#execution-overrides); absent when there are none. |
| `[frontends.tui]` | The TUI's view: `layout` (only after you choose one), `split`, and `detail_tab` (`source`, `output` or `history`). Zoom is not remembered. |

The file is saved when one of these changes and when you quit, by writing a temporary file
and renaming it over the old one. It is readable by you only (mode 0600), because
overrides may hold secrets. If the file cannot be read, RobotRun starts with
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

## Execution overrides

Overrides change what a run gets without touching the project, its files, the virtual
environment, your shell or the system: they apply only to the Robot process RobotRun
starts. They are set in the GUI's *Settings → Robot options* and *Environment variables*,
or the TUI's run environment editor (`E` from the explorer), in two layers (`Tab` switches
between them in the TUI):

- **Every run** (persistent): saved in the [project state](#per-project-state), until
  you clear them.
- **Next run**: kept in memory only and used by the next run you start (its automatic
  reruns use them too); then they are gone. Quitting forgets them.

What can be overridden: environment variables (set to a value, or removed from what the
run inherits), Robot variables (`--variable`), and every option of `robot` that does not
change the reviewed plan behind your back. Both apps list all of Robot's options, grouped
and described; the ones RobotRun manages, such as `--test`, `--output` or
`--prerunmodifier`, are listed with the reason and cannot be set. A flag is on, off or not
set, so *next run* can turn off what *every run* turns on. Extra arguments, for anything
else, are checked like [`robot.extra_args`](#robot). `ROBOT_OPTIONS`,
`REBOT_OPTIONS` and `VIRTUAL_ENV` cannot be overridden: RobotRun manages them (the first
two are always removed, so the reviewed command is what runs).

**Precedence**, lowest to highest; for a single value the highest layer that sets it
wins, lists are concatenated in this order:

1. the environment RobotRun inherited;
2. the configuration (`[robot]`, `--robot`, `--python`, `--output-dir`, …);
3. *every run* overrides;
4. *next run* overrides;
5. what RobotRun manages: `VIRTUAL_ENV` and the environment's `bin` first on `PATH`,
   `ROBOT_OPTIONS` and `REBOT_OPTIONS` removed, and the selection and output options.

Include and exclude patterns follow Robot's tag patterns (`AND` or `&`, `OR`, `NOT`, `*`,
`?`, `[abc]`; case, spaces and underscores ignored). RobotRun applies them when it plans the run,
so the review shows exactly the tests that run; a pattern that leaves no test refuses the
run. Values of variables whose names suggest a secret (`PASSWORD`, `SECRET`, `TOKEN`,
`KEY`, `CREDENTIAL`, `AUTH`, `COOKIE`, `SESSION`, `PRIVATE`, …) are masked wherever
RobotRun shows them, in the review's command line and in the run's manifest. The GUI
never receives them back: it shows `••••••`, and leaving that unchanged keeps the value.
The TUI draws them as `••••••` too, also while you type one; editing one starts from an
empty field, and an empty field removes the layer's value.

In the TUI editor, `Enter` edits the row under the cursor (a switch such as *Split log*
cycles on, off, unset), `a` adds a Robot variable (or, among the environment variables,
an environment variable) as `NAME=value`, `u` removes an inherited environment variable
from the run, `x` resets the row in the layer being edited, `C` clears that layer and
`X` clears both, restoring the original environment. Lists (tags, Python paths,
listeners, extra arguments) are typed as shell words: `smoke 'NOT slow'` is two
patterns. `/` filters the options and the variables, `o` shows only the overridden rows. A value
the run would refuse (an unknown log level, an unclosed quote) keeps the field open with
the reason.

## Runs that outlive RobotRun

A run does not depend on the window or terminal that started it. Robot runs in a session
of its own, so closing the terminal, quitting the GUI, a crash or a signal leaves it
running, and the next RobotRun that opens the project reconnects to it: the console from
the start, the live statuses, progress, elapsed time, and the controls (stop, the
monitor). A run that ended while RobotRun was closed is recorded and appears in History
with its artifacts. Stopping a run is always explicit: the TUI's quit prompt during a run
offers *stop* (Enter), *quit, leave it running* (`l`) and *keep running* (Esc); the GUI's
close dialog offers *Quit, keep it running* and *Stop and quit*. A reconnected run never
starts automatic reruns. If several runs of a project are in progress, the newest is
reconnected and History lists the others as running, without counts, and cannot delete them: **Attach** in the GUI; in the TUI, History
(`3`) says how many are in progress and `a` opens the list, where `Enter` watches one
instead.

While a run is live, its run directory also holds:

| File | Meaning |
|---|---|
| `console-stdout.txt`, `console-stderr.txt` | The console, as Robot wrote it. They stay with the run's other artifacts. |
| `robotrun-live.toml` | The run's manifest (mode 0600): when it started, its label and environment, the plan with sensitive values masked, and the identity (pid and start time) of the process that runs it. |
| `robotrun-live.lock` | Held by the RobotRun that records the run. |
| `robotrun-exit` | Written when the run ends: its exit code and whether it was stopped. |

They are removed once the run is recorded in its sidecar. A run directory whose manifest
cannot be read is reported and left as it is; RobotRun never deletes it by itself.
