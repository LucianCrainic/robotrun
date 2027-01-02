# ADR 0003 — Tree sorting, execution overrides, persistent runs and recovery

Status: accepted. Builds on [ADR 0001](0001-core-engine.md) and
[ADR 0002](0002-tui-v2.md); every rule there still holds unless this record changes it.
[ADR 0004](0004-windows-desktop.md) says how D3 to D6 work on Windows.

## 1. Context

Three requests, in order of effort:

1. **Explorer order.** Directories come first, in byte order; suite files follow, in
   byte order of their path. `T10` sorts before `T2`. Users want natural order, a
   last-modified order, either direction, and control over directories first.
2. **Execution overrides.** The only per-run knobs are the global `[robot]` section and
   command-line flags. Changing an environment variable or a Robot variable for one run
   means editing the shell, the venv or the global file.
3. **Runs that outlive the UI.** The child's stdout and stderr were pipes into the
   front-end, its process group was killed when the engine was dropped, and nothing
   about a running run was on disk until it finished. A front-end that crashed left an
   orphaned Robot process writing into broken pipes, and a reopened RobotRun neither
   knew about it nor could show or stop it. The desktop app runs the server inside the
   window's process, so closing the window stopped the run (after asking).

## 2. What already existed and is reused

- `TestTree` (core) builds every row of both front-ends; the GUI receives the nodes in
  the `project` message and only the visible rows in the `tree` section.
- The GUI settings page and `web-settings.json` (server-stored, shared by every window).
- `ProjectState`, the per-project state file, written atomically by the engine.
- The planner turns `Config` into Robot arguments and validates `extra_args`
  (`validate_extra_args`); `--variable`, `--pythonpath` and `extra_args` are layered
  already (built-in defaults < file < flags, lists extend).
- History run directories with their sidecar, `history::scan`, retention and the
  artifact server.
- The GUI already reconnects: a browser that loses its WebSocket reconnects and gets a
  full state. What it could not survive was the death of the process holding the
  session.

## 3. Decisions

### D1. Sorting lives in `tree`, and the default is the old order

`tree::TreeSort { by: SortBy, descending: bool, directories_first: bool }` with
`SortBy = Natural | Lexical | Modified`. `TestTree::set_sort` rebuilds only the node
vector (no discovery, no file reads: modification times come from the discovery
snapshot) and only when the sort changes; expansion is keyed by node key and selection
by test id, so both survive. `Default` is `Lexical`, ascending, directories first: byte
for byte the order of earlier versions.

- `Lexical` compares names by Unicode code point (uppercase before lowercase), as before.
- `Natural` splits names into digit and non-digit runs; digit runs compare by value
  (`T2` < `T10`, leading zeros break ties), text runs case-insensitively, and any tie
  falls back to `Lexical`, so the order is total and stable.
- `Modified` orders suite files by their modification time and a directory by the
  newest suite below it (a directory's own mtime changes only when entries are added or
  removed). Ties fall back to `Natural`.
- Directories and suite files are sorted at every level. Tests keep their source order:
  it is Robot's execution order, and a test has no file of its own.
- New strategies are a variant of `SortBy` and an arm of one comparator.

The GUI keeps the choice in its preferences (`treeSort` in `web-settings.json`, edited
in Settings → Explorer). The host, which owns the session, reads that key when it opens
a project and whenever the preferences are saved, and applies it with
`Command::SetTreeSort`; the explorer of every window reorders at once. The TUI reads
`[tui] sort`, `sort_descending` and `directories_first`.

### D2. Overrides are two layers merged into the plan, never into the environment

`overrides::Overrides` holds environment variables to set, variables to unset, and Robot
settings: variables (`--variable`), log level, log and report titles, split log,
include and exclude tags, Python paths, listeners and extra arguments.

Two scopes:

| Scope | Where | Lifetime |
|---|---|---|
| persistent | `ProjectState::overrides` (the project's state file) | until changed or reset |
| run | `Session` memory | the next run started (with its automatic reruns), then cleared |

`Command::SetOverrides { scope, overrides }` replaces one layer, so an edit, an
individual reset (the layer without that entry) and two windows editing at once are all
the same idempotent message; `Command::ResetOverrides { scope }` clears one or both.
Invalid input (a name with `=`, `ROBOT_OPTIONS`, an unsupported extra argument) is
refused with a notice and the layer is kept.

**Precedence, lowest first** (deterministic; the GUI shows the origin of every value):

1. The inherited environment: RobotRun's own, with the Linux app bundle's launcher
   variables removed (`child_env`).
2. Project and Robot configuration: Robot's defaults, then the suites' own settings and
   variables, then `[robot]` of the configuration file and the command-line flags.
3. Persistent overrides.
4. Run overrides.
5. What RobotRun manages: `ROBOT_OPTIONS` and `REBOT_OPTIONS` are removed, `VIRTUAL_ENV`
   is the selected environment and its `bin` goes first on `PATH` (after the
   overrides), and the options that select tests or place output (`--outputdir`,
   `--test`, `--parseinclude`, `--name`, …) cannot be overridden.
   `core::robot_options` lists every option of `robot` and which of them these are.

How each kind merges follows Robot's own rules, not one generic layer:

- Environment variables: a higher layer's value replaces a lower one's; an unset
  removes the variable unless a higher layer sets it again.
- `--variable`: every layer is passed in order. Robot uses the last value of a name, and
  command-line variables beat a suite's `*** Variables ***` and variable files, so a
  run override wins over everything but variables set at run time by keywords.
- Single-value options (log level, titles, split log) are passed after the lower
  layers' arguments; Robot takes the last value.
- Lists (Python paths, listeners, extra arguments, include and exclude tags) extend the
  lower layers, as command-line flags extend the file.
- Include and exclude tags are **not** passed to Robot: the planner applies them with
  Robot's tag-pattern rules (`AND`, `OR`, `NOT`, `*`, `?`, case, spaces and
  underscores ignored) when it resolves the tests, so the reviewed plan still lists
  exactly the tests that run and result reconciliation holds. A test whose tags use
  variables cannot be matched statically and makes the plan fail, as with the tag
  filter.

The merged result is part of the `ExecutionPlan` (`env` for the process environment,
the arguments for Robot), so the review shows what will run, `Review last run` repeats
it exactly, and nothing outside the child process changes: not the venv, not the
project, not RobotRun's own environment, not a shell file.

**Sensitive values.** A variable whose name has a word such as `PASSWORD`, `SECRET`,
`TOKEN`, `KEY`, `CREDENTIAL`, `AUTH`, `COOKIE`, `SESSION` or `PRIVATE`
(`overrides::is_sensitive`) is never sent to the UI, which shows it as hidden, and
`--variable` values with such names are masked in the displayed command, in the
sidecar's `command` and in the live run manifest. Persistent override values have to
be stored to be applied; the state file is written with mode `0600`.

Both front ends edit both layers with the same commands: the GUI in Settings → Robot
options and Environment variables, the TUI in its run environment editor (`E`, `app/overrides.rs` and
`ui/overrides.rs`). The TUI sends a whole layer per change, as the GUI does, and checks
it with `Overrides::validate` first, so a refused value keeps its text field open with
the reason. It never draws a sensitive value: the field is masked while typing, and an
edit of a secret starts empty.

### D3. A run is a detached process tree with its state on disk (hybrid)

Options weighed:

- **A, an execution worker process (daemon)** behind IPC. It keeps the in-memory state,
  but it is a second long-lived process to discover, version and stop. On Linux the
  desktop app may run as an AppImage whose files disappear when the window's process
  exits, so a worker started from it would crash. And the worker itself can still
  die.
- **B, persistent state only.** It can survive any crash, but without a parent nobody
  records how Robot exited.
- **C, hybrid (chosen).** The worker is the smallest one possible: a constant POSIX
  `/bin/sh` script that runs Robot and records its exit status. The state is files in
  the run directory, and the filesystem is the IPC. No daemon, nothing to install,
  nothing left behind.

Per run, in its run directory:

| File | Written by | What |
|---|---|---|
| `robotrun-live.toml` | the starting front-end, atomically, mode 0600 | manifest: id, project, start time, label, environment, the plan (arguments and environment changes with sensitive values masked), the leader's identity |
| `robotrun-live.lock` | the owner | an `flock` lease (D4) |
| `console-stdout.txt`, `console-stderr.txt` | Robot itself | the console, byte for byte |
| `robotrun-exit` | the wrapper (or the canceller) | `code=<n>` and `cancelled=<0|1>`, atomically (`mv`) |

The process tree is `sh -c <script> robotrun-run <exit file> <program> <args…>` with a
new session (`setsid`), stdin from `/dev/null` and stdout and stderr opened on the two
console files. Arguments are passed as `"$@"`, never interpolated into the script.
The script traps `TERM`, `INT` and `HUP`, so a stop request lets Robot write its outputs
and the wrapper still records the code. The front-end keeps no pipe to the run: Robot
never blocks on a slow or dead UI, and a full disk is the only bound on the console.

**Watching a run** is the same code for a run this process started and one it adopted:
it polls the console files every 50 ms from the last offset, splits them into lines
exactly as the old pipe pump did (carriage returns, backspaces, partial last line), and
ends when the wrapper exited (its own child: `wait`; adopted: the exit file, or the
leader no longer alive). After the end it reads both files to the end, so no line is
lost to the race between Robot's last write and the exit, and only then parses
`output.xml`. Cancelling sends `SIGTERM` to the process group, `SIGKILL` after two
seconds, and writes the exit file itself if the wrapper did not.

**Identity, not just a pid.** The leader is recorded as `(pid, start time)`: on Linux
the boot id and the start time in clock ticks from `/proc`, on macOS the start time
from `proc_pidinfo`. A process with that pid and another start time is not ours. A
process group outlives its leader while Robot runs; since a pid cannot be reused while
it names a living group, a group found with the leader gone is still ours.

### D4. Ownership by lease

Several front-ends may watch one run (two windows, the TUI and the GUI). Exactly one
continues it: records the sidecar and cleans up (the starting front-end also starts
the automatic reruns and the merge, see D5). That is the holder of an exclusive `flock` on `robotrun-live.lock`; the
starting front-end takes it before the process starts. The kernel releases it when its
holder exits or crashes, so a watcher tries again when the run ends and becomes the
owner if nobody holds it. A watcher that is not the owner shows the run, can stop it,
and records nothing.

### D5. Discovery and recovery at startup

When a project opens, the engine scans the history directory for run directories with a
manifest (`Effect::DiscoverLiveRuns`) and classifies each:

- **running**: the leader (or its group) is alive;
- **finished**: an exit file exists;
- **interrupted**: neither, e.g. the machine restarted or the tree was killed;
- **unreadable**: the manifest does not parse (a partial write cannot happen, but a
  manual edit can): listed with its reason, never adopted, never deleted
  automatically.

The session then adopts the newest running run, else the newest finished or interrupted
one (`Effect::AdoptRun`): it restarts the run state from the manifest (plan, label,
start time, environment, which tests are planned), and the watcher replays the console
from byte 0, through the same progress parser, before it follows new output. Logs,
live statuses, the running test, progress and elapsed time come back as they would
have been, and duplicating anything is impossible: the replay starts from an empty run
state, and the console file is the only source. Older finished and interrupted runs are
finalized in the background (`Effect::FinalizeRun`): their sidecar is written from the
manifest, the exit file and `output.xml`, and the live files are removed, so History
lists them like any run, artifacts included. An adopted run never starts automatic
reruns or the merge that ends a chain, whether it is still running or ended while
RobotRun was closed: reruns would start unattended from a window that did not ask for
them, and the run overrides they would need are secrets that are never written to
disk. *Rerun failed* after it works as for any run. A restored plan is never started
again as it is (its secrets are masked): reviewing it plans its tests anew.

More than one running run in a project (two TUIs, or one started elsewhere) is shown as
in progress, and either front end can watch one of them instead (`Command::AttachRun`):
the GUI's History lists them with **Attach**; the TUI's History says how many there are
and `a` opens the list. At startup both tell the user (`Notice::OtherRunsInProgress`). While a run is being adopted no other run can start.

### D6. Closing the UI leaves the run running; stopping it stays explicit

`Engine::shutdown` still stops a run, because tests and the explicit *Stop and quit*
need that. Dropping the engine (a panic unwinding), `Engine::detach` and
`Effect::Detach` (the session's `Command::QuitLeavingRun`) leave it running. The TUI
leaves the run when it gets `SIGHUP`, `SIGTERM` or `SIGQUIT` (the terminal was closed,
or RobotRun was killed) and when it fails, and its quit prompt offers *stop* (Enter),
*quit, leave it running* (`l`) and *keep running* (Esc). The desktop app's close dialog
offers *Quit, keep it running*, *Stop and quit* and *Cancel*, and quitting any other
way (the app menu, logging out) leaves the run. `robotrun-web` leaves the run on Ctrl-C. Switching the GUI
to another test suite during a run is now allowed; the run continues and is adopted
again when its suite reopens.

## 4. Consequences

- Each run directory now also holds its console (`console-stdout.txt`,
  `console-stderr.txt`), which the GUI serves like the other artifacts
  (`/runs/<id>/console-stdout.txt`). While a run is live it
  also holds the manifest, the lock, and the exit file once the run ends.
- `/bin/sh` and `mv` are required. Both are part of every supported system.
- The monitor's timeline of an adopted run starts at the adoption: console output
  carries no timestamps, so tests that finished before have no time of their own.
- Exit codes of runs killed by a signal while nobody watched read as `128 + n`. The
  verdict is unaffected, because such a run has no `output.xml`.
- `rebot --merge` (merges and the end of a rerun chain) goes through the same detached
  path.
- Process identity on other Unix systems is not implemented. RobotRun supports macOS and
  Linux only, as before.

## 5. Tests

Core: natural comparison and every strategy, direction and directories-first; sort
changes keep expansion and do nothing when unchanged; override merging, precedence,
validation, sensitivity and persistence; Robot tag patterns; the planner's static
include and exclude; process identity; manifest and exit file round trips; live-run
classification; detach, adopt, replay without duplicates, a run that finished while
detached, an interrupted run, stopping an adopted run, repeated detach and adopt, and
the lease. Session: the newest run is adopted and the others finalized, nothing
starts while adopting, the owner records the adopted run without starting reruns,
quitting leaving the run detaches; overrides reach the child process and secrets stay
out of the manifest. Engine: drop and detach leave the run; shutdown stops it. GUI:
wire decoding, the sort taken from settings, masking. TUI: the quit prompt's new
choice, and end to end in a pseudo-terminal: a terminating signal leaves the run, and
the next RobotRun reconnects to it and stops it.
