# Architecture

RobotRun is a Cargo workspace of three crates. Its only execution dependency is the user's Robot Framework installation. The design records are [ADR 0001](adr/0001-core-engine.md) (core engine) and [ADR 0002](adr/0002-tui-v2.md) (global configuration, environments, run history, TUI v2) and [ADR 0003](adr/0003-sorting-overrides-recovery.md) (tree sorting, execution overrides, persistent runs and recovery); the screen design is [docs/design/tui-v2.md](design/tui-v2.md).

```text
crates/robotrun-core   (lib)  discovery, filter, planner, runner, results,
                              dirs, config, state, environments, history, syntax, startup,
                              TestTree, Session (state machine), Engine (Tokio actor)
        ▲                              ▲
        │ Command → Effect             │ Command → Effect
        │ CoreEvent → Session          │ CoreEvent → Session
crates/robotrun-cli           crates/robotrun-desktop (publish = false)
(package `robotrun`)          axum server + React UI, shown by
Ratatui TUI + clap CLI        robotrun-desktop (Tauri window) or robotrun-web (browser)
```

`robotrun-core` depends on no UI crate (no ratatui, crossterm, clap, axum or tauri); CI checks this. Front-ends translate input into `protocol::Command`s and render what `Session` exposes; product rules live in core.

## Repository layout

```text
crates/robotrun-core      the engine (library); tests/fixtures/demo is the Robot project
                          the core and TUI tests and the release checks run
crates/robotrun-cli       the terminal UI, package `robotrun`
crates/robotrun-desktop   the graphical front-end: server library, React UI (ui/),
                          the desktop app and robotrun-web
docs/                     guides, ADRs (adr/), the TUI's screen design (design/), logo sources (brand/)
scripts/                  developer and CI helpers: desktop.sh (build and install the
                          desktop app), check-versions.sh, release.sh (the release
                          workflows' shared steps), brand.py (logo and icons)
packaging/linux/          the Linux packages: package-tui.sh, and package-gui.sh with the
                          self-contained app directory of the AppImage and RPM
packaging/verify/         smoke tests the release workflows run on built packages
packaging/release-notes-{tui,gui}.md  the release notes templates
CONTRIBUTING.md           how to contribute, and the checks to run before a pull request
AGENTS.md                 the rules for coding agents (CLAUDE.md imports it)
install.sh                the installer (its URL is public: keep it at the root)
.github/workflows/        ci.yml (every change), release-tui.yml and release-gui.yml
                          (tags, release/** dry runs)
.github/ISSUE_TEMPLATE/   the issue forms, next to PULL_REQUEST_TEMPLATE.md
.github/actions/setup-ui  pnpm, Node and the UI's dependencies, shared by the workflows
```

## Data flow

```text
CLI args + global config.toml → Config (+ raw [tui]) → read-only discovery → Project + tag index
                                                                              ↓
         per-project state file → startup::restore → Session::restore (history scan, environment discovery)
                                                                              ↓
             front-end input → Command → Session (tree, selection, filters, review, run state,
                                                  history and viewed run, environments, project state)
                                                                              ↓ Effect
                   front-end directives (notices, prompts)     engine work (Start/Cancel/Refresh,
                                                               history, state, environments)
                                                                              ↓
                                     Engine: Tokio child process + bounded output; background jobs
                                                                              ↓ CoreEvent
                                     Session: native output.xml → result mapping; history entries
```

## robotrun-core

`discovery` traverses with `ignore`, never imports libraries, and parses English plain-text source into tests and suites. It follows no symbolic links, which Robot does, so it warns about each one that hides suites. Initialization settings apply only inside the original input root. Stable identities combine canonical source, suite/test names and duplicate occurrence; inserting unrelated lines preserves identities. Refresh caches parsed metadata by modification time and length. Every project includes source snapshots and directory signatures for freshness checks. Built-in exclusions include `.venv` and `.robotrun` (the default history directory).

`filter` compiles Boolean expressions with bounded input/depth into an AST. Tag queries use the project's canonical index; name/suite/directory predicates combine independently. Invalid input cannot create a runnable plan. Browsing filters never mutate the selection set.

`overrides` holds the two override layers (persistent, in the project state; run, in memory) and their validation, the merge into a `Config` (`apply`), the effective-environment view, the sensitive-name heuristic (`is_sensitive`) and masking (ADR 0003 D2). `execution::tags` matches Robot's tag patterns (`AND`/`&`, `OR`, `NOT`, `*`, `?` and `[abc]`), also for discovery's `-tag` removals; the planner applies include and exclude overrides statically and leaves out tests tagged `robot:exclude`, as Robot does, so the reviewed plan is exactly what runs.

`robot_options` is the table of every option of `robot`: its name, what it does, the kind of value it takes and, for those that could change the reviewed plan, why RobotRun manages it. The checks of `extra_args`, the override layers and both apps' settings read it, and `tests/robot_options.rs` compares it with `robot --help`.

`execution::planner` resolves four scopes to concrete identities, validates safe engine options and checks native name-selector collisions. Literal wildcard escaping and `--parseinclude` preserve exact file/test selection while retaining the original root's initialization behavior. Robot walks every directory under its input before the first test starts and cannot skip `target/` or a `venv/`, so discovery records `robot_root`: the deepest directory holding every suite, reached only through directories without an `__init__.robot`. The plan passes that directory with `--name <its long name under the root>`, so every test keeps its full name and every run of a project shares one root suite (`rebot --merge` requires that). A targeted filesystem audit rejects case-insensitive inclusion aliases. Robot matches every `--test` pattern against every test, so one per test makes a large run wait minutes before it starts. When the included files hold only selected tests the plan passes none; otherwise a complete suite gets one `--test 'Suite.*'` and only partly selected suites name their tests. Both require `Project::exact_files`: files where `discovery::native`, which follows Robot's own tokenizer, shows that Robot finds the same tests as discovery. If any included file is not exact (a translated or unknown header, a `Language:` row, unusual line breaks), or a suite pattern would reach an unselected test, the tests are named one by one. Large selectors move into a native argument manifest to avoid command-length limits. Plans retain expected full names and sources for final reconciliation; every run gets a new `run-YYYYMMDD-HHMMSS-NNNN` directory. A plan's `kind` is `Run` or `Merge { sources }`, and `virtual_env` names the environment the child runs in.

`execution::runner` checks the engine version and source snapshot, creates a fresh output directory and starts the run detached from the front-end (ADR 0003 D3): a constant `/bin/sh` wrapper in a session of its own (`setsid`) runs the engine with stdin from `/dev/null` and stdout and stderr appended to `console-stdout.txt` and `console-stderr.txt` in the run directory, and records the exit in `robotrun-exit`. Arguments are passed as `"$@"`, never interpolated into a script. Before the process starts, the runner takes an `flock` lease on `robotrun-live.lock` and writes the manifest `robotrun-live.toml` (atomic, mode 0600; the plan with sensitive values masked), then records the leader's identity (pid and start time, from `/proc` on Linux and `proc_pidinfo` on macOS). The child's environment is the inherited one with the plan's overrides applied, then RobotRun's own variables: `ROBOT_OPTIONS`/`REBOT_OPTIONS` removed, and with an environment `<venv python> -m robot`, `VIRTUAL_ENV` and the environment's `bin` first on `PATH`. A watcher polls the console files every 50 ms and splits them into lines as a pipe pump would; at the end it reads both to the end, so no line is lost. Cancellation terminates the process group and escalates after two seconds. Dropping the run handle detaches: the run goes on. `runner::adopt` watches a run another process started, replaying its console from the start; `execution::live` holds the manifest, exit record, classification (running, finished, interrupted, unreadable), `scan` and `finalize`. A merge plan runs `rebot --merge` through the same path; it probes rebot's version and skips source-stamp and selection reconciliation.

`execution::results` streams XML and reads each test's direct final status, start and elapsed time, ignoring keyword and aggregate statuses. One exception is Robot's own: it writes a test's status before the suite teardown runs, so a suite teardown that failed or skipped then changes the tests of its suite, as in Robot's report and exit code (`rebot` output has this done). Completion checks reported identities against the reviewed plan. Counts are authoritative only after this reconciliation. Cancellation, process errors, test failures and XML errors remain distinct. Native artifacts are never rewritten.

`dirs::Dirs` resolves the per-user directories the XDG way on Linux and macOS: `$XDG_CONFIG_HOME` (else `~/.config`) and `$XDG_STATE_HOME` (else `~/.local/state`), ignoring empty or relative values; the home is `HOME`, else the password database's entry for the account. `config` merges built-in defaults, the one global file (`<config_home>/robotrun/config.toml`, or `--config`) and `ConfigOverrides`: scalars replace, lists extend. Core deserializes `[robot]`, `[environments]` and `[history]` with `deny_unknown_fields`; `[tui]` and `[gui]` are kept raw together with the file's path and text, so a front-end deserializes its own section from the original text and reports errors as `<file>:<line>: [section].key: message`, like core. `DEFAULT_FILE` is the commented file `--init-config` writes. A project's `robotrun.toml` is no longer read; `startup` turns one into a `ProjectConfigIgnored` notice. The full reference is [configuration.md](configuration.md).

`state` is per-project memory, not configuration: `ProjectState` (remembered interpreter, reset flag, collapsed tree keys, automatic reruns of failures, its own results folder, persistent overrides, one raw table per front-end) lives in `<state_home>/robotrun/projects/<name>-<8 hex>.toml`, keyed by an FNV-1a hash of the canonical root. Writes are atomic (temporary file, sync, rename) and the file is private (mode 0600), since overrides may hold secrets. An unreadable file is ignored with a notice and replaced on the next save.

`environments` discovers Python environments as a pure function of the filesystem and an injected home/variables map (`DiscoveryInput`): project, active, virtualenvwrapper, pyenv, Poetry, Pipenv, conda, Hatch and configured search paths, in that display order, deduplicated by canonical root plus interpreter name. `probe` asks an interpreter for its Python and Robot Framework versions in one process with a 3 s timeout.

`history` owns run directories and their sidecar `robotrun-run.toml` (TOML; Robot's files are never touched): `scan` lists runs newest first and never fails per entry (unreadable runs are listed as broken), `read_meta`/`write_meta` (atomic), run directory naming, `prune_candidates` for `history.keep` (pinned runs, merged runs and merge sources never count), and `merge_plan`, which orders sources oldest first and finds `python -m robot.rebot` or the `rebot` beside `robot.command`.

`syntax::tokenize` splits one `.robot` line into byte-range tokens with a carried `LineState`, so a renderer tokenizes only the visible lines; it has no styles and allocates only the token vector.

`startup` is project opening shared by every front-end: discovery off the async runtime, the engine environment check, and `restore`, which builds the `Restore` (state file, environment discovery input, startup notices) that `Session::restore` takes.

`tree::TestTree` builds the directory → suite → test rows, expansion state and visible rows, ordered by `tree::sort::TreeSort` (natural, lexicographical or last modified; ascending or descending; folders first or mixed) at every level; changing the order rebuilds only the rows and keeps expansion and identities. Rows rebuild only when relevant state changes; a `generation()` counter tells front-ends to re-focus their cursor (`refocus`). The cursor itself is front-end state.

`session::Session` is a synchronous, deterministic state machine: `apply(Command, now)` and `handle(CoreEvent, now)` return `Effect`s and perform no I/O and no wall-clock reads. It owns the project, tree, selection, applied and draft filters (a draft can be previewed, applied or cancelled), the run review, the cancel prompt, the run state with a bounded 5,000-line output tail, and the result identity index. Each ADR 0002 feature keeps its commands, events and reads in its own submodule: `session/environments.rs` (discovery results, probes, startup resolution CLI > remembered > default > project > active > `PATH`, the one-time picker prompt, the environment lock during a run), `session/history.rs` (entries, viewed run, reset, pin, delete confirmation, merge, retention), `session/state.rs` (what is remembered and when `SaveState` is emitted), `session/overrides.rs` (setting, resetting and applying the override layers) and `session/live.rs` (runs found at startup: adopting the newest, finalizing those that ended unwatched, attaching to another, and quitting while a run goes on). `mod.rs` dispatches to them. The tree shows the statuses of exactly one run, the **viewed run**: the active run while it runs, else the latest finished run, else the run chosen in History, or nothing after a reset (which deletes nothing). `status_of`, progress, rerun-failures and result lookups all read the viewed run, while `RunState` keeps the meaning it had in ADR 0001 (the run started in this session). Without `restore` the session behaves exactly as in ADR 0001, which keeps those tests and the GUI unchanged. Messages are typed `Notice`s; each front-end words them.

`engine::Engine` is an actor on Tokio. Front-ends pass it engine effects and forward its `CoreEvent`s to the session. Events use a bounded 256-entry channel with an internal outbox, so a slow front-end never blocks the child's pipes. Runs, launches and discovery stay in the actor; history, state and environment work runs as background jobs in a `JoinSet` (polled only when the outbox is empty), one submodule per feature: `engine/history.rs` (scan, lazy `output.xml` loading, recording with the wall-clock start, pin, delete), `engine/state.rs` (atomic saves, serialized per path so a later save supersedes an earlier one) and `engine/environments.rs` (discovery, at most 8 probes at once, a probe cache keyed by interpreter path and mtime, numbered environment checks). A job that fails or panics still answers with an error event. `shutdown()` waits for a pending launch, cancels and reaps any run, then waits up to 2 s for pending jobs (so the `SaveState` sent on quit lands) and aborts the rest. `detach()`, `Effect::Detach` and dropping the engine leave a run going instead; live-run work (`DiscoverLiveRuns` and `FinalizeRun` as jobs, `AdoptRun` in the actor) answers with `LiveRuns`, `RunAdopted` and `RunFinalized`. The owner's `RecordRun` removes the run's live files once its sidecar is written.

## Front-ends

`robotrun-cli` (`robotrun` binary) owns the CLI, the `[tui]` section (`config::TuiConfig`, plus `--init-config` and `--print-config`), the terminal lifecycle and responsive views. Configuration is loaded and validated before the terminal is touched. `App` holds only view state (pane, focus, cursor, scroll offsets, focused input field, layout, toasts) plus the `Session`; `app/history.rs`, `app/layout.rs`, `app/picker.rs` and `app/overrides.rs` hold the History, layout, environment-picker and run-environment-editor view state (the editor sends whole override layers with `Command::SetOverrides`, and the list of other runs in progress sends `Command::AttachRun`). Every key goes through one declarative table, `ui/keymap.rs` (`BINDINGS`: context, keys, action, label, footer priority and condition); `App::map_key` resolves the active contexts most specific first, and both the help screen and the footer are generated from the same table, so a key cannot exist without being documented. Layout modes `split | stacked | explorer | detail` (an automatic split stacks below 100 columns), zoom and the split ratio are view state; mode, split and detail tab are persisted in the project state's `tui` table through `Command::SetFrontendState`. `ui/chrome.rs` draws the frame: a one-row header (project and counts, environment chip, the viewed run's progress and verdict), rounded explorer and detail frames, modals, scrollbars, empty states, and a one-row footer with a mode pill, context keys sized to the width and a toast area (info toasts fade after 4 s; errors stay until the next key). Each fact has exactly one home on screen (ADR 0002 §7); `ui/invariant_tests.rs` renders the main states at several sizes and checks that the header aggregate, the selection count and the tab keys appear once. The async loop selects terminal input, engine events and an 80 ms animation clock that runs only while something animates, then hands engine effects to the `Engine`. Only visible tree/output/source rows are rendered and no source file is read during rendering; the Source tab highlights from the discovery snapshot with `syntax`. Ratatui's panic hook plus a terminal guard restore terminal state; the engine is shut down (and any run reaped) before the loop returns. A quit that leaves the run, a terminating signal and an error detach it instead, and the next RobotRun reconnects to it.

`robotrun-desktop` is the graphical front-end. Its library serves the same `Session` and `Engine` to a web UI: one Tokio task owns them, a local axum server (loopback only, `Host`/`Origin` checked) carries `Command`s in over a WebSocket and pushes changed state sections and console lines out, and the React/TypeScript UI in `crates/robotrun-desktop/ui` is embedded into the binary. Run artifacts are served by run id from their run directory. Test-suite profiles live in `gui-profiles.toml`. The crate has two binaries: `robotrun-desktop`, a Tauri window that starts the server in-process on a free loopback port and shows its UI (the `desktop` feature, on by default), and `robotrun-web`, the same server for a browser, which builds without Tauri or WebKitGTK. See [its README](../crates/robotrun-desktop/README.md).

## Tests

Core tests cover business logic without a terminal, compare static metadata with Robot's native model, and compare planned identities with real execution artifacts; `end_to_end` tests wire `Session` and `Engine` against a real Robot run. ADR 0002 features have their own suites: `configuration` (merging, paths, `file:line: key` errors), `state`, `environments` (fake directory trees, resolution order, the prompt), `history`, `merge` (real `rebot --merge`: later results replace earlier ones, sources oldest first), `syntax` and `startup`. Tests that start real processes point `HOME` and `XDG_*` at temporary directories, so they never read or write the developer's configuration or state. The TUI is tested through its keymap (table-driven: every binding and every footer key has a case, cross-checked against the help screen), Ratatui's TestBackend over a matrix of states and sizes, the one-home-per-fact invariant test, CLI tests that pin `--help`, configuration commands and overrides, and pseudo-terminal tests of the real binary (`tests/terminal.rs`, with user flows in `tests/flows.rs`).
