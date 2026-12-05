# RobotRun

A fast, terminal-native Robot Framework test explorer and interactive runner built in Rust.

![RobotRun explorer, rendered from the actual Ratatui buffer](docs/explorer.svg)

Explore suites, inspect source, compose Boolean tag filters and review an exact execution plan before running it. RobotRun uses your installed Robot Framework as its execution engine. Discovery, parsing, selection, planning, process management, results and the terminal interface are Rust.

## Install and start

Requires stable Rust (1.88+) to build and **Robot Framework 7.x** to execute tests. Linux and macOS are the primary platforms; Windows builds and integration tests are included in CI.

```sh
cargo install --path .
cd /path/to/robot-project
robotrun
```

Activate your existing virtual environment first, or choose its executable:

```sh
robotrun ./tests
robotrun ./tests/network.robot
robotrun ./tests --python .venv/bin/python
robotrun ./tests --robot /path/to/robot
```

No Python helper, backend or service is required. RobotRun never installs the engine into your environment. Missing or unsupported engines produce an actionable warning; browsing still works. `cargo install robotrun` will require a future crates.io publication; this repository does not claim that the package is published.

Try the included demonstration:

```sh
robotrun examples/demo
```

It is organised the way many teams number their cases: three test families, `T01 Authentication`, `T02 Data Validation` and `T03 System Integration`, each a suite of cases named `T01-TC01`, `T01-TC02` and so on. Its eleven tests include a deliberate failure, a skip, a template, a literal wildcard name, a shared resource keyword and inherited settings. Press `a`, `r`, then Enter to run the discovered project; press `3` for results, `t` to rerun the highlighted test, and `F` to review a rerun of the failures.

For discovery without a terminal or engine:

```sh
robotrun examples/demo --list
robotrun examples/demo --list --tags '(smoke OR regression) AND NOT unstable'
robotrun examples/demo --list --search Login
robotrun examples/demo --list --search T02-TC
```

## Explore and filter

The explorer card stays on the left. The right card has **Source**, **Output** and **Results** tabs in its top border: press `1`, `2` or `3`, or cycle with `[` and `]`. Tab switches focus between the two cards; the focused card has a heavy, bright border (the other is thin and dim), and the shortcut bar's mode badge names it. The header is the one place a run's state lives: its counts and elapsed time stay there whichever card or tab is open, and a verdict is spelled out only when the counts cannot say it (cancelled, engine error). Output and Results show a progress bar only while running; the exit code sits in the Output title. In the console, Robot's suite verdicts and totals are muted so each test's own `| PASS |`, `| FAIL |` or `| SKIP |` stands out. Every result colors its test in the tree and the Results list: green passes, red fails, yellow skips. Expanded suites leave their tests' statuses to speak; collapsed ones summarize them. When `r` runs the selection, tests outside it are drawn faint, so the chosen ones read as the run. Starting a run automatically opens Output. At narrower widths, Tab switches between the tree and detail card.

The tree draws branch rails (`├ └ │`) from each suite to its tests and names suites the way Robot does (`T01_Authentication.robot` is `T01 Authentication`). A leading test-case code such as `T01-TC03`, `TC-001` or `JIRA-1234` gets its own aligned column; the part a case repeats from its family (`T01-`) is dimmed so the distinguishing `TC03` stands out, and the Source tab shows the code as a badge. Matches of the name search are underlined in place. Long trees show a scrollbar on the card's edge, and the bottom border names the cursor's parents. Press `-` to collapse every group onto the cursor's family and `+` to expand them all.

Selection uses `■` for selected and `◧` for partially selected groups. Tests show `✓` pass, `✗` fail and `↷` skip; every directory and suite sums its last run as `✓9 ✗1 ↷1`, so a collapsed group still shows how it went; a group that has not run shows its size. During a run, a spinner marks the test Robot is executing and `◦` marks queued tests; each test lights up briefly in its result color as it finishes. Those live statuses are read from Robot's console and are provisional: final statuses and counts always come from `output.xml`, which replaces them when the run ends. The Output tab shows a stacked pass/fail/skip progress bar, and Robot's status markers stay on the test's own line in a narrow pane.

Press `t` to run the test, suite or directory under the cursor, or the highlighted result in Results, without changing your selection. It opens the same execution review as `r`, fixed to that target.

Glyphs are standard Unicode by default. With a [Nerd Font](https://www.nerdfonts.com), use `--icons nerd` or `icons = "nerd"` in `robotrun.toml` for folder, file and status icons. The shortcut bar shows the keys for the focused card; `?` lists them all.

RobotRun draws only with your terminal's own palette: its default foreground and background plus the 16 ANSI colors. It follows your theme, light or dark, without configuration. Hues are reserved for meaning (green passes, red fails, yellow skips), so focus, the cursor row and keys use your terminal's foreground by default; pick a palette slot instead with `--accent` or `accent = "yellow"` (`red`, `green`, `yellow`, `blue`, `magenta`, `cyan`). Badges and the cursor row use reverse video, so their text is drawn in your background color. Terminal colors honor `NO_COLOR`; unset that environment variable to enable them.

Press `f` to open a filter popup over the workspace. It lists tags with matching/total counts and a live matching-test preview; name, suite and directory fields combine independently. Choose a tag with `j`/`k` and Space. `&`, `|`, `!`, `(` and `)` build expressions; `e` opens direct expression entry:

```text
smoke AND regression
smoke OR integration
regression AND NOT unstable
(smoke OR integration) AND NOT unstable
"tag containing spaces" AND NOT "OR"
```

Enter finishes a text edit; Enter again applies the popup draft. Esc finishes an edit; Esc again cancels the draft and restores the previous filters and cursor. Tab cycles fields and the tag list. Terminals that report Ctrl+Enter can apply directly from a text field. Invalid drafts cannot be applied.

![Filter popup with live matching preview](docs/filters.svg)

Precedence is NOT, AND, OR. Operators are case-insensitive; quoted tags are literals. Tags match exactly after Unicode case folding and removal of spaces/underscores. Wildcard characters in a filter tag are literal. Malformed input shows an error, retains the previous valid preview, and blocks execution until corrected.

Selection persists across browsing filters. The default run scope is **selected matching tests**. Press `s` in the explorer, or Left/Right in confirmation, to choose:

| Scope | Tests executed |
|---|---|
| Selected matching | Explicit selections that match every active browsing filter |
| Selected | Every explicitly selected test, including selections hidden by filters |
| Matching | All tests matching every active browsing filter |
| Project | Every discovered test, including those hidden by browsing filters |

Every run requires confirmation showing scope, count, suites, execution tag expression, working directory, engine, output directory and command arguments. Long previews scroll. Empty scopes always fail; they never fall back to a project run.

## Keys

| Key | Action |
|---|---|
| `j`/Down, `k`/Up | Navigate the focused tree or pane |
| `h`/Left, `l`/Right | Collapse/expand |
| Space | Toggle test or all descendants in the focused tree; add a tag in the popup |
| `a`, `u` | Select all matching / clear selection in explorer |
| `/` | Edit test-name search |
| Tab, Enter | Change tree/detail focus / inspect, edit or confirm |
| `f` | Filter popup (`s` suite, `d` directory, `e` expression) |
| `r` | Review selection; with Output focused, review an identical rerun |
| `s` | Cycle execution scope in explorer |
| `R` | Refresh source metadata and retain stable selections |
| `1`, `2`, `3` | Source, Output and Results in the right pane |
| `[`, `]` | Previous / next right-pane tab |
| `t` | Run the test, suite or directory under the cursor; in Results, rerun the highlighted test (also Enter) |
| `?` | Help popup |
| `F` | Review rerun of associated failures |
| PgUp/PgDn | Scroll inspector, output, confirmation or help |
| `G` | Follow execution output |
| `c` | Request cancellation of the active execution |
| Esc | Finish text entry, cancel/close popup, or focus the explorer |
| `q`, Ctrl+C | Quit; active execution requires cancellation confirmation |

![Execution output beside the persistent explorer, from an actual demo run](docs/execution.svg)

During text entry, ordinary shortcuts insert text. Enter/Esc finish entry; Ctrl+U clears the active field. Every core action is keyboard accessible; mouse navigation is outside this MVP.

## Configuration

Copy [robotrun.example.toml](robotrun.example.toml) to `robotrun.toml` in the opened project, or pass `--config FILE`.

```toml
robot = "robot"
# python = ".venv/bin/python" # invokes Python with -m robot
# working_dir = "."
output_dir = ".robotrun/results"
python_paths = ["libraries"]
variables = ["ENV:local"]
extra_args = ["--loglevel", "DEBUG"]
```

Relative configuration paths are anchored to the opened directory (or an opened suite's parent). Each run receives a unique directory under `output_dir`. CLI options override TOML; an explicit `--robot` clears configured Python invocation. `--pythonpath`, `--variable` and `--robot-arg` are repeatable. For option values beginning with `-`, use `--robot-arg=--loglevel --robot-arg=DEBUG`. Run `robotrun --help` for all options.

Additional arguments accept complete safe long options for console/log/report formatting and keyword-log reduction. Selection, argument files, input roots, output paths, listeners, custom consoles, parsers and model modifiers are managed or rejected. `ROBOT_OPTIONS` must be unset before planning: implicit engine options could change the reviewed selection. Unsupported options fail explicitly, including abbreviations and `--dryrun`.

Discovery respects `.gitignore` even outside Git repositories. `--no-gitignore` overrides ignore rules, but built-in environment/artifact exclusions remain: `.git`, `.venv`, `venv`, `__pycache__`, `node_modules`, `target`, `.robotrun`, `results`, `robot-results`, `robot_results`. Native Robot rules also exclude dot/underscore-prefixed children and `CVS`. Explicitly opening a suite preserves Robot's file-root behavior: ancestor initialization above that root does not apply.

## Compatibility and limits

- English plain-text `.robot` suites: spaces, tabs, pipes, Test Cases/Tasks and Settings sections, comments, continuation rows, documentation, tags, setup/teardown, timeout and templates. `.resource` and initialization files are distinguished from executable suites.
- Static `Test Tags`/`Force Tags`, `Default Tags`, initialization defaults, explicit tags and RF7 tag removal are inspected without imports or variable evaluation. Source remains read-only. Inherited static metadata is shown; keyword bodies are displayed, not interpreted.
- Localized sections, Markdown/reStructuredText suites, JSON suites, custom parsers and runtime metadata changes are unsupported. Dynamic variables in tags are marked approximate in browsing and rejected when needed to resolve a tag-based execution scope. Escaped or dynamic test/suite identities and ambiguous normalized selectors are rejected for execution.
- Plans preserve the original root and use native file-inclusion plus literal full-name selectors. Boolean expressions resolve against static metadata rather than translating into Robot CLI tag patterns. Large plans use a Rust-generated native argument file. Source snapshots are checked at planning and launch; refresh after edits. These checks use file metadata and directory signatures, not a transactional filesystem snapshot.
- Execution is sequential. Unix cancellation terminates the process group, then escalates after a grace period; Windows uses `taskkill /T /F` for descendant cleanup. Terminal restoration is guarded on exit/error/panic. Windows behavior is prepared for CI but has not been exercised on this development machine.
- Live output is bounded to 5,000 lines with bounded line lengths. Test counters remain unknown during execution; final counts come from `output.xml`. Cancellation may leave incomplete native artifacts. Final results are checked against the confirmed identities before associating status indicators.
- Robot Framework **7.0.1 and 7.5.1** have been exercised locally, including current and legacy XML. Other 7.x releases are accepted; 6.x/8.x execution is rejected until compatibility is validated. Runtime libraries can still modify test behavior or metadata; native artifacts remain the source of truth.

## Development

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
cargo build --release
```

Enable real-engine integration contracts with an existing installation:

```sh
ROBOTRUN_TEST_PYTHON=/path/to/python cargo test --all-features
```

Without that variable, engine integration tests return early; the remaining Rust tests still run. CI installs a supported Robot version and always enables them. It checks Linux, macOS and Windows. Packaging is prepared with MIT licensing, Cargo metadata and a committed lockfile; publication and releases are not performed automatically.

See [architecture](docs/architecture.md) and [measured performance](docs/performance.md). Reproduce documentation renders with `cargo run --example snapshot -- docs/explorer.svg` or append `filters` for the popup. The `output` and `results` snapshot modes execute the demo using `ROBOTRUN_TEST_PYTHON`; artifacts live in a temporary directory. Set `ROBOTRUN_SNAPSHOT_PALETTE` to `gruvbox` or `solarized-light` to review a render through another theme (default `tokyonight`).
