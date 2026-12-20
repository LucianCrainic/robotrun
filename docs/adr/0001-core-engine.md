# ADR 0001 — `robotrun-core` engine with TUI and GPUI front-ends

Status: accepted (Phase 0). Owner: lead architect. Branch: `refactor/core-engine`.

> **Update:** the GPUI front-end (`robotrun-gui`, §9) has been removed. The
> graphical front-end is now `robotrun-desktop`: a web UI over the same
> `Session` and `Engine`, shown in a Tauri window or, as `robotrun-web`, in
> a browser.
> The core-engine decisions in this record still stand.

## 1. Context

RobotRun is one crate today. Product logic that is already UI-free lives in `model`,
`discovery`, `filter` and `execution`. Two files mix product logic with the terminal:

- `src/app.rs` (`App`): filter draft/applied state, selection, scope, tree, review
  preview, run state, result association, bounded logs — all reachable only through
  `App::key(crossterm::KeyEvent)`.
- `src/ui/mod.rs` (`run_with_filter`): the only implementation of run launching,
  cancel-during-launch, refresh on a blocking worker, and the shutdown sequence that
  reaps the child before the Tokio runtime drops.

Goal: one engine crate, two thin front-ends. Any behaviour both UIs share is
implemented once, in core.

## 2. Decisions

### D1. Workspace layout

```
Cargo.toml                  [workspace] members = ["crates/*"]
                            default-members = ["crates/robotrun-core", "crates/robotrun-cli"]
                            [workspace.package] edition/license/repository/rust-version
                            [workspace.dependencies] shared versions
crates/robotrun-core/       package robotrun-core (lib)
crates/robotrun-cli/        package robotrun (bin `robotrun` + thin lib), the ratatui TUI
crates/robotrun-gui/        package robotrun-gui (bin `robotrun-gui` + lib for view models)
```

`cargo install robotrun` still installs the TUI. Core and CLI keep `rust-version = "1.88"`.
The GUI declares its own MSRV (D9). `[profile.release]` moves to the workspace root.
Each publishable crate carries `LICENSE` as a symlink to the root file (cargo packages
the target) and `readme = "../../README.md"`. The demo project stays at the repo root
(`examples/demo`); crate tests reach it via `CARGO_MANIFEST_DIR/../../examples/demo`.

### D2. Phase 1 and Phase 2 are merged (deviation from the brief)

`execution::planner::plan(&Config, …)` and `execution::runner::check_environment(&Config)`
take `config::Config`, so `Config` must move to core together with `execution`.
`Config` derives `clap::ValueEnum` and `Config::load` takes `&cli::Cli`; moving it
unchanged would put `clap` into core and make the Phase 1 dependency-isolation test
fail. Therefore the Phase 1 implementer also does the config decoupling
(`ConfigOverrides`, `Config::load(input, config_path, overrides)`), in two commits,
with one combined gate (Gate 1/2).

### D3. Core is a synchronous `Session` + an async `Engine` actor

- `Session` — a deterministic state machine with no I/O and no clock reads. Every
  mutation goes through `apply(Command, now)` or `handle(CoreEvent, now)`, both
  returning `Vec<Effect>`. Read access is through `&Session` accessors.
- `Engine` — an actor task on Tokio that carries out engine `Effect`s and emits
  `CoreEvent`s on a bounded channel. It owns everything `ui/mod.rs` does today besides
  the terminal: the launch task and its cancel race, `RunHandle` pumping, the refresh
  worker with its `DiscoveryCache`, and the reaping shutdown.

Front-end loop (identical for both UIs):

```
input → front-end maps to Command(s) → session.apply(cmd, now) → effects
effects: engine kinds → engine.execute(effect); front-end kinds → handled locally
engine events (CoreEvent) → session.handle(event, now) → effects (same routing)
render from &Session + front-end view state
```

### D4. `Effect` carries both engine work and front-end directives (deviation: clarifies the brief)

The brief describes Effects as engine work. Some outcomes are front-end directives
(show a notice, a status changed, the run started/ended, exit now). They are typed
variants of the same enum so ordering is preserved; `Effect::is_engine()` routes them.
Human-readable notice text is formatted by each front-end from `Notice`.

### D5. Presentation stays out of core

Animation (`flashes`, `FLASH`, `tick`, `animating`, `finished_at`), the `notice`
string, `plural()`, scrolling, cursor, panes, views, input fields and dialogs' looks are
front-end. Core emits `Effect::StatusChanged{id,status}` (for flashes), `RunStarted`,
`RunEnded`, `Notify(Notice)`.

Small helpers: `relative()` → core (`Project::relative(&self, &Path)`), because both UIs
display project-relative paths with the same rule. `plural()` → each front-end
(one-line English presentation helper).

### D6. Pending prompts are core state; their looks are not

`Dialog::Confirm` content is `Session::review()` (`Option<Review>`), and
`Dialog::Cancel{quit}` is `Session::cancel_prompt()` (`Option<CancelPrompt>`). A
front-end shows a dialog iff the session has a pending review/prompt. This keeps
"a review is open, its target/scope/plan", "quit after cancel", "finish closes the
cancel prompt" in one place. Dialog scroll stays front-end.

### D7. The cursor stays in the front-end; re-focusing after a tree rebuild is core

`TestTree` exposes a `generation()` counter that changes on every visible-row rebuild,
and `refocus(previous_key, previous_row) -> row` implementing today's
`rebuild_visible` focus rule (same key if still visible, else the old row clamped).
`parent_row` and `root_row` implement `h`/Left and `-` cursor moves.

### D8. Errors

`anyhow` stays at boundaries (discovery, config, planning, runner). Everything a UI
branches on is typed: `CoreEvent` variants (StartFailed/StartCancelled/StartLost/
RunLost/CancelFailed/RefreshFailed), `ReviewBlocked`, `Notice`, `RunOutcome`. Error
details travel as `String` formatted with `{:#}` (anyhow errors are not `Clone`).

### D9. GPUI version and GUI MSRV — see §9 (filled in before Phase 5 starts).

### D10. Hardening of two unreachable stalls (documented behaviour change: none visible)

In the old loop, `launch_sender`/`refresh_sender` are owned by the loop itself, so a
panicking launch/refresh task would leave `launching`/`refreshing` set forever
(`recv()` never yields `None`). The engine awaits the task `JoinHandle` instead and
maps a panic to `StartLost` / `RefreshFailed`. Likewise, `replace_project` with an
invalid draft filter would leave stale visible rows; it is unreachable (refresh is
only reachable from Explorer, where the filter is always valid), and core always
rebuilds with the last valid compiled filter.

## 3. Public core API (frozen at Gate 0; changes need an ADR amendment)

```rust
// robotrun_core (lib.rs)
pub mod model; pub mod discovery; pub mod filter; pub mod execution;   // moved unchanged
pub mod config; pub mod tree; pub mod session; pub mod engine; pub mod startup;
pub mod protocol;  // Command, CoreEvent, Effect, Notice, FilterField, Operator, RunOutcome;
                   // re-exported from `session`. Owned by the architect so 3a/3b share it.

// ---- config ----
#[derive(Clone, Debug, Deserialize)] #[serde(default, deny_unknown_fields)]
pub struct Config { /* fields unchanged */ }
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)] pub enum IconStyle { Unicode, Nerd }
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)] pub enum Accent { Default, Red, Green, Yellow, Blue, Magenta, Cyan }
#[derive(Clone, Debug, Default)]
pub struct ConfigOverrides {
    pub robot: Option<String>, pub python: Option<String>,
    pub working_dir: Option<PathBuf>, pub output_dir: Option<PathBuf>,
    pub python_paths: Vec<PathBuf>, pub variables: Vec<String>, pub extra_args: Vec<String>,
    pub icons: Option<IconStyle>, pub accent: Option<Accent>,
}
impl Config {
    /// `input` is the opened project path; `config_path` is an explicit --config.
    pub fn load(input: &Path, config_path: Option<&Path>, overrides: &ConfigOverrides) -> anyhow::Result<Self>;
}
// IconStyle/Accent: also `impl FromStr` + `pub const VARIANTS: &[&str]` so front-ends can parse
// without clap in core. The CLI uses a clap `value_parser` built on these.

// ---- model (addition) ----
impl Project { pub fn relative<'a>(&self, path: &'a Path) -> &'a Path; }

// ---- startup ----
/// Discovery on a blocking worker; errors with the current "No executable tests…" message when empty.
pub async fn discover(path: &Path, respect_gitignore: bool) -> anyhow::Result<Project>;
/// Adds a failed environment probe to `project.warnings` (what main.rs does today).
pub async fn check_environment(config: &Config, project: &mut Project);

// ---- tree ----
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub enum NodeKind { Directory, Suite, Test }
#[derive(Clone, Debug, Default)]
pub struct Node { pub key: String, pub label: String, pub depth: usize, pub kind: NodeKind,
                  pub tests: Vec<usize>, pub code_end: usize, pub title_start: usize,
                  pub code_shared: usize, pub code_column: usize }
pub struct TestTree { /* nodes, expanded, visible, rails, generation */ }
impl TestTree {
    pub fn new(project: &Project, matching: &[usize]) -> Self;       // every group expanded
    pub fn nodes(&self) -> &[Node];
    pub fn visible(&self) -> &[usize];                                 // node indices per row
    pub fn rails(&self) -> &[u128];                                    // per visible row
    pub fn expanded(&self) -> &HashSet<String>;
    pub fn row(&self, row: usize) -> Option<&Node>;
    pub fn row_of(&self, key: &str) -> Option<usize>;
    pub fn parent_row(&self, row: usize) -> Option<usize>;            // nearest shallower row above
    pub fn root_row(&self, row: usize) -> Option<usize>;              // depth-0 row at/above (clamped)
    pub fn refocus(&self, previous_key: Option<&str>, previous_row: usize) -> usize;
    pub fn generation(&self) -> u64;
    // pub(crate): rebuild, replace_project (keeps `expanded`), set_expanded, toggle_expanded,
    //             expand_all, collapse_all — reached only through Session commands.
}

// ---- session ----
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum FilterField { Search, Suite, Directory, Expression }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Operator { And, Or, Not, Open, Close }
#[derive(Clone, Debug, PartialEq, Eq)] pub struct RunTarget { pub label: String, pub ids: HashSet<String> }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum ReviewBlocked { InvalidFilter(String), Plan(String) }
#[derive(Clone, Debug)] pub struct Review { pub target: Option<RunTarget>, pub plan: Result<ExecutionPlan, ReviewBlocked> }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct CancelPrompt { pub quit: bool }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum RunPhase { Idle, Launching, Running }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum RunOutcome { Cancelled, ReconciliationFailed, Failures, Passed }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    // tree
    ToggleExpanded { key: String }, SetExpanded { key: String, expanded: bool }, ExpandAll, CollapseAll,
    // selection and scope
    ToggleSelection { key: String }, SelectAllMatching, ClearSelection, CycleScope { forward: bool },
    // filters (draft = live preview; Begin snapshots, Cancel restores, Apply commits)
    BeginFilterEdit, SetFilterField { field: FilterField, value: String }, AddTag { tag: String },
    AppendOperator(Operator), RemoveLastTerm, ClearFilter, ApplyFilterEdit, CancelFilterEdit,
    // review and run
    ReviewSelection, ReviewNode { key: String }, ReviewResult { index: usize }, ReviewFailed,
    ReviewLastRun, CloseReview, ConfirmRun,
    RequestCancel, ConfirmCancel, DismissCancel, Quit,
    Refresh,
}

#[derive(Debug)]
pub enum CoreEvent {
    Launched,
    StartFailed { error: String }, StartCancelled, StartLost,
    Output { stderr: bool, line: String },
    Finished { code: Option<i32>, cancelled: bool, elapsed: Duration, results: Result<RunResults, String> },
    RunLost, CancelFailed { error: String },
    Refreshed(Project), RefreshFailed { error: String },
}

#[derive(Debug)]
pub enum Effect {
    // engine
    Start(Box<ExecutionPlan>), Cancel, Refresh { root: PathBuf, respect_gitignore: bool },
    // front-end
    Notify(Notice), StatusChanged { id: String, status: Status },
    RunStarted, RunEnded, ShowOutput, Exit,
}
impl Effect { pub fn is_engine(&self) -> bool; }

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    SelectionChanged { selected: usize, selected_matching: usize },
    CollapsedAll, ExpandedAll,
    FiltersApplied { matching: usize, selected_matching: usize }, FiltersCancelled, FilterInvalidForApply,
    Review { tests: usize }, FilterInvalidForRun { error: String }, PlanFailed { error: String },
    RunAlreadyActive, WaitForActiveRun, NothingToRun { label: String },
    NoResultToRerun, ResultNotAssociated { label: String }, NoFailuresToRerun, NoPreviousRun,
    Launching, Cancelling { quit: bool }, CancelFailed { error: String },
    StartFailed { error: String }, StartCancelled, StartLost, RunLost,
    RunFinished(RunOutcome),
    Refreshing, Refreshed { tests: usize, elapsed: Duration }, RefreshFailed { error: String },
}

pub struct RunState {   // read-only to front-ends (returned by &)
    pub phase: RunPhase, pub started: Option<Instant>, pub elapsed: Duration,
    pub exit_code: Option<i32>, pub cancelled: bool, pub quit_after_cancel: bool,
    pub logs: VecDeque<(bool, String)>, pub results: Vec<TestResult>,
    pub result_by_id: HashMap<String, usize>, pub result_error: Option<String>,
    pub last_plan: Option<ExecutionPlan>, pub live: HashMap<String, Status>,
    pub planned: HashSet<String>, /* tracker: private */
}
impl RunState { pub fn active(&self) -> bool; }

pub struct Session { /* private */ }
impl Session {
    pub const MAX_LOG_LINES: usize = 5_000;  pub const MAX_LINE_CHARS: usize = 4_096;
    pub fn new(project: Project, config: Config, respect_gitignore: bool) -> Self;
    pub fn with_filter(project: Project, config: Config, respect_gitignore: bool, filter: Filter) -> Self;
    pub fn apply(&mut self, command: Command, now: Instant) -> Vec<Effect>;
    pub fn handle(&mut self, event: CoreEvent, now: Instant) -> Vec<Effect>;
    // reads
    pub fn project(&self) -> &Project; pub fn config(&self) -> &Config; pub fn respect_gitignore(&self) -> bool;
    pub fn filter(&self) -> &Filter; pub fn filter_error(&self) -> Option<&str>;
    pub fn compiled(&self) -> &CompiledFilter; pub fn matching(&self) -> &[usize];
    pub fn editing_filter(&self) -> bool;
    pub fn selected(&self) -> &HashSet<String>; pub fn scope(&self) -> Scope;
    pub fn tree(&self) -> &TestTree;
    pub fn review(&self) -> Option<&Review>; pub fn cancel_prompt(&self) -> Option<CancelPrompt>;
    pub fn run(&self) -> &RunState; pub fn refreshing(&self) -> bool;
    pub fn selected_matching(&self) -> usize; pub fn selected_in(&self, node: &Node) -> usize;
    pub fn selection_scoped(&self) -> bool;
    pub fn status_of(&self, test: usize) -> Option<Status>;
    pub fn running_test(&self) -> Option<usize>;
    pub fn progress(&self) -> (usize, usize, usize, usize);
    pub fn elapsed(&self, now: Instant) -> Duration;
    pub fn result_test_id(&self, index: usize) -> Option<&str>;   // reverse of result_by_id
}

// ---- engine ----
pub struct Engine { /* request sender + actor JoinHandle */ }
pub struct ShutdownReport { pub launch_resolved: bool, pub run_finished: bool, pub had_run: bool }
impl Engine {
    pub const EVENT_CAPACITY: usize = 256;
    pub const LAUNCH_GRACE: Duration = Duration::from_secs(10);
    pub const FINISH_GRACE: Duration = Duration::from_secs(6);
    /// Spawn the actor on the current Tokio runtime.
    pub fn spawn() -> (Engine, tokio::sync::mpsc::Receiver<CoreEvent>);
    /// Spawn on an explicit runtime handle (GUI: background runtime thread).
    pub fn spawn_on(runtime: &tokio::runtime::Handle) -> (Engine, tokio::sync::mpsc::Receiver<CoreEvent>);
    /// Non-blocking, callable from any thread. Front-end effects are ignored.
    pub fn execute(&self, effect: Effect);
    /// Reap exactly like today's TUI: wait ≤10 s for a pending launch, cancel the run,
    /// wait ≤6 s for Finished. Idempotent with respect to an already-finished run.
    pub async fn shutdown(self) -> ShutdownReport;
}
```

Behaviour contracts carried from `ui/mod.rs` into `Engine` (each has a test, §6):

| Old loop behaviour | Engine contract |
|---|---|
| `Action::Start` spawns `runner::start(plan)` and keeps `launching` | `execute(Start)` spawns the launch; success → `Launched`, error → `StartFailed{error:"{:#}"}` |
| Cancel while launching: abort task, await it, `try_recv` a handle that just started; none → "startup cancelled" | identical; none → `StartCancelled`; a handle that won the race is cancelled and ends as `Finished{cancelled:true}` |
| Cancel while running: `request_cancel`; error → "Cancellation failed", `quit_after_cancel=false` | identical; error → `CancelFailed` (session clears `quit_after_cancel`) |
| Run channel closes without `Finished` → "Execution task ended unexpectedly" | `RunLost` |
| Launch result channel closed → "Execution startup task ended unexpectedly" | `StartLost` (also on launch-task panic, D10) |
| Refresh via `spawn_blocking` + `Arc<Mutex<DiscoveryCache>>` | identical; `Refreshed(Project)` / `RefreshFailed{error:"{:#}"}` (also on panic / poisoned lock) |
| Terminal stream ends → request cancel and return | front-end calls `engine.shutdown().await` (which cancels) |
| Shutdown: wait ≤10 s for launch, cancel, wait ≤6 s for `Finished` | `shutdown()` identical, returns `ShutdownReport` |

Session behaviour is a 1:1 port of `App` minus view state (see §4). Notable rules that
must survive: draft vs applied filter with snapshot restore; an invalid draft keeps the
previous valid matches; `ToggleSelection` deselects only when all node tests are
selected; `SelectAllMatching` selects matching only; review with a target has a fixed
scope (`CycleScope` ignored); `ReviewLastRun` uses `fresh_run()` and sets `scope`;
`ConfirmRun` → `[RunStarted, Notify(Launching), Start(plan)]` and the session is
active immediately; console statuses mark only unambiguous planned tests; results
associate only on a unique `(long_name, source?, line?)` identity; logs keep the newest
5000 lines with control characters removed and 4096-char truncation; `Finished` closes
the cancel prompt, emits `StatusChanged` for final statuses that differ from live ones,
then `RunEnded`, `Notify(RunFinished(outcome))`, and `Exit` when `quit_after_cancel`;
`Refreshed` keeps only still-existing selected ids, keeps `expanded` as-is, re-associates
results.

## 4. Ownership table (complete)

| Today (`App` field / fn, `ui/mod.rs` local) | New home | Notes |
|---|---|---|
| model, discovery, filter, execution/* | core (moved) | paths only |
| `Config`, `IconStyle`, `Accent`, TOML load/resolve | core `config` | clap derives dropped; `ConfigOverrides` |
| `Cli`, `--list` printing, Cli→ConfigOverrides | cli | `--list` byte-identical (fixture test) |
| main.rs discovery + empty-project bail + env probe | core `startup` | both front-ends call it |
| `project`, `config`, `respect_gitignore` | core session | |
| `filter`, `compiled`, `filter_error`, `matching`, `filter_snapshot`(filter part), `refresh_filter`, `open_filters`/`apply_filters`/`cancel_filters`(state part), `add_tag`, `append_operator`, field editing, `u` reset | core session | `FilterField`, `Operator` |
| `filter_snapshot.{cursor,tree_offset,inspector_scroll}` | front-end | TUI keeps its own view snapshot |
| `selected`, `scope`, `toggle_current`, `change_scope`, `selected_in`, `selected_matching`, `selection_scoped` | core session | front-end passes the node key |
| `nodes`, `expanded`, `visible`, `rails`, `build_nodes`, `annotate_codes`, `rebuild_visible`(rows+rails), `-`/`+` semantics | core `tree` | cursor part → `refocus`/`root_row` |
| `cursor`, `tree_offset`, `inspector_scroll`, `result_scroll`, `help_scroll`, `log_scroll`, `follow_output`, `result_cursor`, `inspector_focus`, `input`, `tag_cursor`, `view`, `pane`, `dialog_scroll`, `move_cursor`, `cycle_pane`, `show_pane`, `next_filter_field` | front-end | |
| `dialog: Confirm` + `preview` + `target` + `update_preview`/`open_confirmation`/`close_dialog`/`run_target`/`run_current`/`rerun_failed`/exec-pane `r` | core session `review` | front-end chooses ReviewNode vs ReviewResult |
| `dialog: Cancel{quit}`, `quit_after_cancel` | core session `cancel_prompt` + `RunState.quit_after_cancel` | |
| `active`, `started`, `elapsed`, `exit_code`, `cancelled`, `logs`, `results`, `result_by_id`, `result_error`, `last_plan`, `live`, `tracker`, `planned`, `start_state`, `append_output`, `record_console`, `finish`, `associate_results`, `status_of`, `running_test`, `progress`, `elapsed_now` | core session `RunState` | clock passed in |
| `refreshing`, `replace_project` | core session | |
| `flashes`, `FLASH`, `flash()`, `tick`, `animating`, `finished_at`, `notice` | front-end | from `StatusChanged`/`RunEnded`/`Notify` |
| `relative()` | core `Project::relative` | |
| `plural()` | each front-end | |
| `Action` enum, `App::key` | cli keymap (→ `Vec<Command>` + view changes) | |
| ui/mod.rs launch task, cancel race, runner pumping, refresh worker + cache, shutdown reaping | core `engine` | §3 table |
| ui/mod.rs terminal guard, EventStream, 80 ms animation clock, render | cli | |

## 5. Transitional items (removed by Gate 4)

- `robotrun` (CLI lib) re-exports `pub use robotrun_core::{model, discovery, filter, execution, config};`
  so `app.rs`/`ui/*`/examples keep compiling in Phase 1. Removed in Phase 4.
- Old `App` and the old loop coexist with `Session`/`Engine` during Phase 3.

Both were removed in Phase 4 (§12).

## 6. Test plan

Inventory: `docs/adr/test-inventory.md` lists every test (from `cargo test -- --list`)
at each gate with its new path. The count only goes up. Baseline: 97 tests, all
passing with Robot Framework 7.5.1 (`ROBOTRUN_TEST_PYTHON` set; nothing skipped).

- **Phase 0** — characterization tests against the untouched code: `characterize_*` in
  `src/app.rs` (refresh, R gating, finish notices, cancel prompt, review/scope cycling,
  exec-pane rerun, rerun-failed edge cases, filter editing, output bounds, progress,
  ambiguity, start_state reset, tree navigation, initial filter); PTY tests for quit
  during a run (child reaped, termios restored), cancel during launch (probe killed,
  no run started), and `--list` fixture tests.
- **Phase 1/2** — integration tests move with their crate (`discovery`, `filtering`,
  `planning`, `execution` → core; `terminal`, `list_output` → cli); dependency-isolation
  test in core (`tests/dependencies.rs` runs `cargo tree -p robotrun-core -e normal`
  and fails on ratatui|crossterm|clap|gpui); workspace smoke; config tests in core
  (TOML parse, relative paths, overrides precedence, `robotrun.example.toml`,
  unknown keys, missing explicit config) and CLI tests (flags → `ConfigOverrides`,
  `--icons`/`--accent` parsing).
- **Phase 3** — `tests/session.rs` (pure, no Tokio): every `Command` variant, every
  `CoreEvent` variant, every `App` behaviour test and `characterize_*` test ported with
  a recognisable name; `tree` unit tests (codes/columns/rails/refocus/parent/root);
  `tests/engine.rs` (Tokio, fake child scripts): start → Launched → Finished; start
  failure; cancel during launch (probe killed, `StartCancelled`); launch-vs-cancel race
  (handle that won is cancelled → `Finished{cancelled}`); cancel during run;
  refresh ok/failure; shutdown reaps a running child; shutdown waits for a pending
  launch; unit tests in `engine.rs` with an injected launcher for `StartLost`/`RunLost`;
  one core end-to-end on `examples/demo` (discover → select → plan → run → associated).
  Race/shutdown tests run 20× in a loop at the gate.
- **Phase 4** — CLI: key → `Command` mapping tests per documented shortcut; TestBackend
  render tests (all views/panes/overlays/dialogs; 120×35, 70×20, 38×12, 15×5); PTY
  tests incl. quit during run; e2e with real robot on `examples/demo` (filter, select,
  review, run, cancel, rerun failed) asserting screen + output dir; snapshot SVG diff.
- **Phase 5** — GUI view-model unit tests; headless GPUI tests if supported (§9);
  runtime-bridge test; TUI↔GUI parity test (same scenario → same `Command` sequence,
  consecutive `SetFilterField` on one field collapsed to the last value, and same final
  session state).

## 7. Runtime bridge (GUI)

The GUI builds a multi-threaded Tokio runtime on a background thread at startup and
spawns the engine with `Engine::spawn_on(runtime.handle())`. `Engine::execute` is
non-blocking and thread-safe, so the GPUI foreground calls it directly after
`session.apply`. The `mpsc::Receiver<CoreEvent>` is drained from a `cx.spawn` task on
GPUI's foreground executor (Tokio channels are runtime-agnostic for `recv().await`);
each event is applied to the `Session` inside the root `Entity` and triggers
`cx.notify()`. `Session` is touched only on the GPUI foreground. On window close /
app quit (after confirmation if a run is active) the GUI blocks on
`runtime.block_on(engine.shutdown())` from the main thread (outside the runtime), then
drops the runtime.

## 8. Risks

1. Engine race semantics drift (cancel during launch, shutdown) — mitigated by
   characterization PTY tests on the old loop and engine tests run 20×.
2. Hidden coupling of renderers to `App` fields — Phase 4 keeps render assertions
   unchanged; snapshot SVG diff.
3. Notice wording drift — the TUI formats `Notice` with the exact old strings;
   characterization tests assert those strings and are ported to CLI notice tests.
4. GPUI churn / toolchain — pinned exactly, GUI excluded from default-members and
   built in its own CI job.
5. Event channel backpressure — bounded (256) like the runner's channel; requests are
   unbounded so the front-end never blocks on `execute`.

## 9. GPUI decision

**Pin `gpui = { version = "=0.2.2", features = ["runtime_shaders"] }`** (dev:
`features = ["test-support", "runtime_shaders"]`).

- `0.2.2` (crates.io, 2025-10-22) is the only GPUI release published by Zed's own
  publisher; `repository = zed-industries/zed`, homepage gpui.rs. API:
  `Application::new().run(|cx: &mut App| …)`.
- Zed `main` has moved on (split `gpui_platform`/`gpui_macos`/… crates, `gpui_tokio`),
  but the workspace is `publish = false`; using it means a Zed git rev, and Zed builds
  with toolchain 1.100 — newer than ours. Rejected.
- `gpui-ce`, `gpui-pre`, `gpui-component` are unofficial forks/snapshots. Rejected (the
  brief forbids widget kits without justification; none is needed for the minimal GUI).
- **MSRV**: `gpui 0.2.2` declares no `rust-version`, edition 2024 (≥ 1.85). The GUI
  crate declares `rust-version = "1.88"` like the rest of the workspace; verified to
  build on 1.93.1. No toolchain bump for anyone.
- **`runtime_shaders`**: Xcode 26 no longer ships the Metal Toolchain by default
  (`xcodebuild -downloadComponent MetalToolchain` is needed for build-time shader
  compilation). With `runtime_shaders`, shaders compile at app start and the crate
  builds on a stock Xcode. Verified locally.
- **Headless tests**: `test-support` gives `TestAppContext` (in-process test platform,
  no display). Verified locally on macOS: `TestAppContext::single()` and
  `#[gpui::test]` both open a window and update it. Gotcha: `use gpui::*` imports
  gpui's `test` attribute macro, which shadows `#[test]` and makes `#[gpui::test]`
  recurse until rustc overflows; test modules must import gpui items explicitly.
- **Linux deps** (CI `gui` job, Ubuntu): `libxkbcommon-x11-dev libwayland-dev
  libx11-xcb-dev libxcb1-dev libfontconfig-dev libvulkan1 libvulkan-dev clang cmake`
  (subset of Zed's `script/linux`); tests run under `xvfb-run` only if needed.
- **Windows**: 0.2.2's README targets macOS and Linux; the GUI CI job covers ubuntu +
  macos only.
- **Lockfile pin (Linux)**: gpui 0.2.2 → `gpui_http_client` → `zed-async-tar` →
  `xattr 0.2.3` uses `libc::ENOATTR`, which libc removed for Linux in 0.2.190. Cargo.lock
  keeps `libc 0.2.189` and `mio 1.2.4` (mio 1.2.5 needs libc ≥ 0.2.190). A plain
  `cargo update` undoes this and breaks the Linux GUI build; keep both until GPUI moves
  off `xattr 0.2`.
- No built-in text input: the GUI implements a minimal input element following
  gpui's `examples/input.rs`.
- Async: GPUI runs on its own executors (not Tokio); see §7 for the bridge.

## 9a. Phase 0 findings

**Unreachable path.** crossterm 0.29's `EventStream` never yields `None` (EOF and
non-WouldBlock errors are swallowed by its reader), so `Update::Terminal(None)` is dead
code today. The TUI keeps the arm (on stream end → `engine.shutdown()`), but no test can
exercise it; the PTY suite covers quit-during-run and cancel-during-launch instead.

**Pre-existing behaviours the port must preserve exactly** (pinned by `characterize_*`
tests; "fixing" any of them is a behaviour change and out of scope):

1. `AddTag` decides the separator by raw, case-sensitive `ends_with("AND"|"OR"|"NOT"|"(")`
   (`BRAND` + tag → `BRAND "tag"`).
2. `RemoveLastTerm` drops the last space-separated word, even inside a quoted tag.
3. `ToggleSelection` on a group and `ReviewNode` use all of the node's tests, including
   ones hidden by filters (a target runs with `Scope::Selected`).
4. `ReviewLastRun` leaves the previous notice (no `Notice::Review`), overwrites `scope`
   with the last plan's scope; a scope chosen inside any review persists after Esc.
5. `Ctrl+C` is ignored inside a text field; in the Filters view (outside a field) it quits.
6. `Finished` closes the cancel prompt but not an open review.
7. `append_output` removes control characters (escape sequences are already stripped
   upstream by `runner::sanitize_output`) and truncates at 4096 chars.
8. `--list` stderr counts all discovered tests/suites, not the filtered ones.
9. With duplicate planned names in one suite, `running_test()` points at the first.

**Pre-existing defect, out of scope (follow-up):** on SIGHUP (terminal closed) robotrun
dies without its reap sequence, and the engine — in its own process group — survives.
Recorded for a separate change; this refactor must not make it worse (the engine's
`Drop`/process-group guards stay as they are).

## 11. Phase 3 record (Gate 3)

`tree`, `session` (3a) and `engine` (3b) were built in parallel worktrees on the frozen
`protocol` module and merged without conflicts. Additions within the frozen API:
`TestTree::find(key)` (pub(crate), any node by key), derives `Debug` on `Session`/
`RunState` and `Clone, Debug` on `TestTree`, a private result→test reverse index
(`result_test_id` in O(1)), and `ShutdownReport` field docs. `tests/end_to_end.rs`
wires `Session` + `Engine` like a front-end (refresh round trip; demo T01 run against
real Robot with every result associated).

Notes for Phase 4 (the TUI must compensate, so screens stay identical):
- Tree expansion commands rebuild rows only when the expanded set changes
  (`generation()` unchanged otherwise). Old `l`/Right/Enter always rebuilt and thereby
  reset `inspector_scroll`; the TUI resets `inspector_scroll` itself on those keys.
- `StatusChanged` effects from `Finished` come in result order (old: HashMap order);
  flashes are a set, so nothing visible changes.
- `Launched` may now also arrive in the cancel race (the engine reports the handle it
  kept); the session ignores it unless launching.
- `CancelFailed` is mapped but unreachable (`RunHandle::request_cancel` never fails).
- Hardening, no visible change: a refresh during a filter edit re-indexes the snapshot's
  matches against the new project; `root_row` on an empty tree is `None` (old `-` on an
  empty tree panicked); a panicked refresh reports `RefreshFailed("discovery task failed: …")`.

## 12. Phase 4 record (Gate 4)

The TUI (`robotrun-cli`) owns only view state: `App { session: Session, view, pane,
cursor, scrolls, input, notice, flashes, … }`. `App::map_key` turns keys into `Command`s
(and view-state changes); `App::apply`/`App::handle` feed the session and return only
engine effects and `Exit` to the loop, which hands them to `Engine::execute`. Notices
are worded by `notice_text` (strings identical to the pre-core TUI). The §5 transitional
re-exports are gone; `robotrun-cli/src` calls no `filter::parse`, `planner::plan` or
`runner` (only `Filter::compile` for `--list`). The loop shuts the engine down on every
exit path, error paths included, before the terminal is restored.

Evidence: 253 tests outside the GUI (236 Gate 3 names all present, 17 new, none skipped;
see test-inventory.md); a keymap table (163 cases, 13 contexts) cross-checked against the
help screen and every shortcut bar; a render matrix (13 states × 4 sizes); end-to-end
tests through the keymap against real Robot (filter → select → review → run → rerun
failures; cancel of a `Sleep 60s` test, reaped well under 30 s); PTY tests 10/10; the
snapshot SVGs regenerate identically except the elapsed time in `execution.svg`. A
differential driver (not committed) ran the pre-Phase-4 and new `App` through the same
64-step scenario at 7 sizes: 311/329 frames identical cell for cell (text, colour,
modifiers), the other 18 differ only in the timestamped `run-<nanos>` output path.
Release benchmark within noise of the baseline (10 000 tests: first frame 1.40 vs
1.33 ms, startup 46.9 vs 48.8 ms, peak RSS 32.4 vs 32.5 MB).

Invisible behaviour changes: `R` and `c` always send `Refresh`/`RequestCancel` (the
session ignores them when they don't apply); `-` on an empty tree no longer panics;
`dialog_scroll` resets whenever a review opens; the old transient "Running · live
output…" notice (overwritten in the same step, never displayed) is gone. Not compared by
the differential check: flash/verdict fade timing, wall-clock elapsed and spinner frames,
refresh completion, `StartFailed`, very deep trees.

## 13. Phase 5 record (Gate 5)

`robotrun-gui` (GPUI 0.2.2, §9) holds only view state (`GuiState`: tab, focused key, text
of its inputs) and maps clicks and edits to `Command`s in `view_model::map_action`; the
engine runs on a background Tokio runtime (§7). 25 tests: 11 view-model unit tests, 1 CLI
test, 3 bridge tests, 8 headless `TestAppContext` tests and 2 parity tests.

`tests/parity.rs` plays one scenario through both front-ends (TUI keys through
`App::map_key`, GUI actions through `map_action`) on examples/demo with simulated engine
events: tag filter `smoke OR unstable`, select two tests, review and run, one failure,
rerun the failure. After collapsing consecutive `SetFilterField` edits of one field (the
TUI types per key), the command sequences are identical, the `Start` plans are equal
except the timestamped output directory, and a projection of the whole observable
session state is equal after every step. A deliberately wrong GUI edit made it fail with
both command lists printed.

Manual smoke on macOS 26: `robotrun-gui examples/demo` opens a 1280×832 window with the
header, filters, actions, the three-suite tree, the inspector tabs and the status bar; no
stderr output. Not verified locally: Linux (CI `gui` job only) and Windows (unsupported
by GPUI 0.2.2, no CI job).

## 14. Phase 6 record (Gate 6): independent review

A reviewer with no part in the implementation read this ADR and `develop...refactor/core-engine`
(it ran the suites, looped the engine tests 60× and probed the crates). No orphaned
processes or process-group regressions; `runner.rs` is unchanged apart from a test
constructor. Findings and what was done:

1. **Flaky assertion** (confirmed, 1 in 40): `cancelling_during_launch_kills_the_version_probe`
   checked the probe's process group right after the probe died; SIGKILL to the group is
   asynchronous. Fixed: wait for the group to disappear (also in the matching PTY test).
2. **Verdict computed only in the TUI** (contract mismatch with §4): the header's
   "EXECUTION ERROR" for an exit code that is missing or above 250 lived in
   `ui/execution.rs`, so the GUI could call such a run "passed". The rule predates the
   refactor. **API amendment:** `session::Verdict` and `RunState::verdict()` (additive)
   now hold the rule; the TUI header maps it to the same labels (no visible change) and
   the GUI status bar shows it once a run is idle (GUI change: "Failed"/"Passed"/… instead
   of "Idle"). `RunOutcome` and every notice are unchanged.
3. **Stale cancel prompt** (confirmed at Session level): a prompt reopened by Quit while
   a cancelled launch was still unwinding survived `StartCancelled`, and confirming it
   waited for an event that never came. Fixed: `StartCancelled`, `StartLost` and
   `RunLost` close the prompt, as `StartFailed` and `Finished` already did.
4. **Risk, accepted**: if the engine actor ever died, its event channel would close and
   the session would stay Launching/Running. No panic path was found in the actor; a
   follow-up could report `RunLost` when the event stream ends.
5. **Possible timing flake** (not reproduced): `shutdown_waits_for_a_pending_launch_then_reaps_its_run`
   assumed `shutdown()` starts within a 1 s probe. The probe now sleeps 3 s.

## 10. Deviations from the brief

- D2: Phase 1 and Phase 2 merged.
- D4: `Effect` includes front-end directives.
- D10: panic paths in launch/refresh workers report instead of stalling.
- §14: `session::Verdict` added to the frozen API after review (the run verdict moves
  into core); the GUI status bar shows it.
