# Architecture

RobotRun is a Cargo workspace of three crates. Its only execution dependency is the user's Robot Framework installation. The design record is [ADR 0001](adr/0001-core-engine.md).

```text
crates/robotrun-core   (lib)  discovery, filter, planner, runner, results, config,
                              TestTree, Session (state machine), Engine (Tokio actor)
        ▲                              ▲
        │ Command → Effect             │ Command → Effect
        │ CoreEvent → Session          │ CoreEvent → Session
crates/robotrun-cli           crates/robotrun-gui
(package `robotrun`)          (experimental, publish = false)
Ratatui TUI + clap CLI        GPUI desktop window
```

`robotrun-core` depends on no UI crate (no ratatui, crossterm, clap or gpui); CI checks this. Front-ends translate input into `protocol::Command`s and render what `Session` exposes; product rules live in core.

## Data flow

```text
CLI/GUI args + TOML → Config → read-only discovery → Project + tag index
                                                        ↓
             front-end input → Command → Session (tree, selection, filters, review, run state)
                                                        ↓ Effect
                   front-end directives (notices, show output)   engine work (Start/Cancel/Refresh)
                                                                        ↓
                                                   Engine: Tokio child process + bounded output
                                                                        ↓ CoreEvent
                                                   Session: native output.xml → result mapping
```

## robotrun-core

`discovery` traverses with `ignore`, never imports libraries, and parses English plain-text source into tests and suites. Initialization settings apply only inside the original input root. Stable identities combine canonical source, suite/test names and duplicate occurrence; inserting unrelated lines preserves identities. Refresh caches parsed metadata by modification time and length. Every project includes source snapshots and directory signatures for freshness checks.

`filter` compiles Boolean expressions with bounded input/depth into an AST. Tag queries use the project's canonical index; name/suite/directory predicates combine independently. Invalid input cannot create a runnable plan. Browsing filters never mutate the selection set.

`execution::planner` resolves four scopes to concrete identities, validates safe engine options and checks native name-selector collisions. Literal wildcard escaping and `--parseinclude` preserve exact file/test selection while retaining the original root's initialization behavior. A targeted filesystem audit rejects case-insensitive inclusion aliases. Large selectors move into a native argument manifest to avoid command-length limits. Plans retain expected full names and sources for final reconciliation; fresh reruns preserve arguments/selection and allocate new artifacts.

`execution::runner` checks the engine version and source snapshot, creates a fresh output directory and launches through Tokio's process API. Arguments never pass through a shell. Two bounded stream pumps deliver output through a bounded channel. Cancellation terminates Unix process groups, escalates after two seconds, drains pipes and reaps the child. A drop guard covers interrupted task cleanup. Windows descendant termination uses the OS `taskkill` utility.

`execution::results` streams XML and reads each test's direct final status, ignoring keyword and aggregate statuses. Completion checks reported identities against the reviewed plan. Counts are authoritative only after this reconciliation. Cancellation, process errors, test failures and XML errors remain distinct. Native artifacts are never rewritten.

`config` merges defaults, the TOML file and front-end overrides (`ConfigOverrides`); `startup` discovers off the async runtime and checks the engine environment.

`tree::TestTree` builds the directory → suite → test rows, expansion state and visible rows. Rows rebuild only when relevant state changes; a `generation()` counter tells front-ends to re-focus their cursor (`refocus`). The cursor itself is front-end state.

`session::Session` is a synchronous, deterministic state machine: `apply(Command, now)` and `handle(CoreEvent, now)` return `Effect`s and perform no I/O. It owns the project, tree, selection, applied and draft filters (a draft can be previewed, applied or cancelled), the run review, the cancel prompt, the run state with a bounded 5,000-line output tail, and the result identity index. Messages are typed `Notice`s; each front-end words them.

`engine::Engine` is an actor on Tokio. Front-ends pass it engine effects (`Start`, `Cancel`, `Refresh`) and forward its `CoreEvent`s to the session. Events use a bounded 256-entry channel with an internal outbox, so a slow front-end never blocks the child's pipes. `shutdown()` waits for a pending launch, cancels and reaps any run, and reports what it found.

## Front-ends

`robotrun-cli` (`robotrun` binary) owns the CLI, terminal lifecycle and responsive views. `App` holds only view state (view, pane, cursor, scroll offsets, focused input field, flashes) plus the `Session`. `App::map_key` maps keys to commands; the async loop selects terminal input, engine events and an 80 ms animation clock that runs only while something animates, then hands engine effects to the `Engine`. Only visible tree/output rows are rendered and no source file is read during rendering. Ratatui's panic hook plus a terminal guard restore terminal state; the engine is shut down (and any run reaped) before the loop returns, on errors too.

`robotrun-gui` is an experimental GPUI window over the same `Session` and `Engine`. A Tokio runtime runs the engine on a background thread; GPUI's executor drains engine events into the view. `view_model::map_action` maps clicks and text edits to the same commands the TUI sends; a parity test drives both front-ends through one scenario and compares the commands and final session state.

## Tests

Core tests cover business logic without a terminal, compare static metadata with Robot's native model, and compare planned identities with real execution artifacts; `end_to_end` tests wire `Session` and `Engine` against a real Robot run. The TUI is tested through its keymap (a table per context, cross-checked against the help screen and shortcut bars), Ratatui's TestBackend at several sizes, and pseudo-terminal tests of the real binary. The GUI runs headless with GPUI's `TestAppContext`. `examples/benchmark.rs` (in `robotrun-cli`) generates fixed-size projects and measures discovery, cached refresh, filtering, first-frame construction, headless startup and peak process RSS.
