# Architecture

RobotRun is one Rust executable and library. Its only execution dependency is the user's Robot Framework installation.

```text
CLI + TOML → read-only discovery → Project metadata + tag index
                                      ↓
                              App state ↔ Ratatui
                                      ↓
                         filter AST + explicit selection
                                      ↓
                        confirmed immutable ExecutionPlan
                                      ↓
                       Tokio child process + bounded output
                                      ↓
                         native output.xml → result mapping
```

`discovery` traverses with `ignore`, never imports libraries, and parses English plain-text source into tests and suites. Initialization settings apply only inside the original input root. Stable identities combine canonical source, suite/test names and duplicate occurrence; inserting unrelated lines preserves identities. Refresh caches parsed metadata by modification time and length. Every project includes source snapshots and directory signatures for freshness checks.

`filter` compiles Boolean expressions with bounded input/depth into an AST. Tag queries use the project's canonical index; name/suite/directory predicates combine independently. Invalid input cannot create a runnable plan. Browsing filters never mutate the selection set.

`execution::planner` resolves four scopes to concrete identities, validates safe engine options and checks native name-selector collisions. Literal wildcard escaping and `--parseinclude` preserve exact file/test selection while retaining the original root's initialization behavior. A targeted filesystem audit rejects case-insensitive inclusion aliases. Large selectors move into a native argument manifest to avoid command-length limits. Plans retain expected full names and sources for final reconciliation; fresh reruns preserve arguments/selection and allocate new artifacts.

`execution::runner` checks the engine version and source snapshot, creates a fresh output directory and launches through Tokio's process API. Arguments never pass through a shell. Two bounded stream pumps deliver output through a bounded channel; `App` retains a bounded tail. Child execution and startup run independently of terminal input. Cancellation terminates Unix process groups, escalates after two seconds, drains pipes and reaps the child. A drop guard covers interrupted task cleanup. Windows descendant termination uses the OS `taskkill` utility.

`execution::results` streams XML and reads each test's direct final status, ignoring keyword and aggregate statuses. Completion checks reported identities against the reviewed plan. Counts are authoritative only after this reconciliation. Cancellation, process errors, test failures and XML errors remain distinct. Native artifacts are never rewritten.

`app` owns navigation, expanded nodes, selection, compiled filters, modal confirmation and execution state. The tree remains the workspace while Source, Output and Results share its right pane. Filter and help popups retain this context; filters snapshot their prior state so a draft can be previewed, applied or cancelled without losing selections or cursor position. The tree and visible-node list rebuild only when relevant state changes. Results use an identity index. No source file is read during rendering.

`ui` owns terminal lifecycle and responsive views. The async event loop selects input, startup, subprocess, refresh and execution-clock events; idle views do not poll or render continuously. Only visible tree/output rows are rendered. Refresh uses a blocking worker and the parser cache. Ratatui's panic hook plus a terminal guard restore terminal state; execution cleanup runs before returning on terminal errors.

Tests cover core business logic without a terminal, render views with Ratatui's TestBackend, compare static metadata with Robot's native model, and compare planned identities with real execution artifacts. `examples/benchmark.rs` generates fixed-size projects and measures discovery, cached refresh, filtering, first-frame construction, headless startup and peak process RSS.
