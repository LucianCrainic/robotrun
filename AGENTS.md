# Guide for coding agents

You are helping someone contribute to RobotRun. This file has the rules that code
review and CI hold you to. [CONTRIBUTING.md](CONTRIBUTING.md) has the setup, the
commit format and the full list of checks: read it before your first change.

## What RobotRun is

An interface to run and monitor Robot Framework tests: a terminal app
(`robotrun`) for Linux and macOS, and a desktop app (`robotrun-desktop`) for Linux,
macOS and Windows, over one engine.

The design goals, which decide most questions:

1. **Simple on purpose.** Make the smallest change that meets the need. Add no
   setting, abstraction or dependency "for later".
2. **Robot Framework decides.** RobotRun starts the user's own `robot` and reads what
   it writes. It never reimplements, patches or guesses Robot's results, and never
   rewrites `output.xml`, `log.html` or `report.html`.
3. **The user's project is read-only.** RobotRun reads test files, never writes them.
   Runs go to `~/.robotrun`, settings and state to the XDG directories.
4. **What you review is what runs.** The plan shown before a run is exactly the tests
   that run. If RobotRun cannot be sure, it says so instead of guessing.
5. **One engine, two apps.** They share behavior, run history and environments.

## Map

| Path | What it is |
| --- | --- |
| `crates/robotrun-core` | The engine: discovery, filters, planner, runner, results, history, `Session`, `Engine` |
| `crates/robotrun-cli` | The TUI and the command line (package `robotrun`, Ratatui) |
| `crates/robotrun-desktop/src` | The desktop app's local server (axum) and its window (Tauri) |
| `crates/robotrun-desktop/ui` | The desktop app's UI (React, TypeScript) |
| `website` | The website (Astro) |

Before you change how parts work together, read
[docs/architecture.md](docs/architecture.md) and the decision records it links in
`docs/adr/`. The records explain why; `docs/architecture.md` describes the code today.

```text
input → Command → Session::apply → Effect → Engine (processes, files)
                  Session::handle ← CoreEvent ←┘
screen ← what Session exposes
```

## Architecture rules

1. **Product logic lives in `robotrun-core`.** The apps turn input into `Command`s and
   draw what `Session` exposes. If both apps need it, it belongs in core.
   *CI fails if a front-end mentions `planner::`, `runner::` or `filter::parse`.*
2. **Core has no UI crate**: no ratatui, crossterm, clap, axum or tauri. *CI and
   `tests/dependencies.rs` check it.*
3. **`Session` is pure.** No files, processes, async or clock in
   `crates/robotrun-core/src/session/`: time comes in as `now`, and work goes out as an
   `Effect`. This keeps it testable. *Only review catches this.*
4. **`Engine` does the work** and always answers with a `CoreEvent`, also when a job
   fails. Keep queues and output buffers bounded.
5. **Wording and looks stay out of core.** It sends typed `Notice`s, and each app
   words them. Cursor, scrolling, panes and animations belong to the app.
6. **Errors**: `anyhow` at the boundaries, a typed variant for anything an app acts on.
7. **No shell strings.** Arguments go to a process as arguments, never pasted into a
   script.
8. **State, history and run manifests are written atomically** (temporary file, then
   rename), and those that can hold secrets have mode 0600 (on Windows, the
   profile's own protection). Mask a value when `overrides::is_sensitive` says so.
9. **The desktop server is local only.** Keep it on `127.0.0.1` with its `Host` and
   `Origin` checks, and serve only files of a known run.
10. **Large projects stay fast.** Draw only what is visible, read no file while
    drawing, and send the browser only what changed.

If a change needs to break one of these, stop and tell the person you work for. It
needs a discussion and an ADR, not a workaround.

## Where a change goes

| To | Edit |
| --- | --- |
| Add something a user can do | `Command` in core's `protocol.rs`, its handling in `session/`, then both apps |
| ...in the TUI | A row in `BINDINGS` in `ui/keymap.rs`. The help and the footer come from it, and `keymap_tests.rs` needs a case for every key |
| ...in the desktop app | `src/wire.rs` and its twin `ui/src/protocol.ts` |
| Show new state in the desktop app | A section in `src/view.rs`, and `ui/src/protocol.ts` |
| Add a desktop setting | One entry in `ui/src/components/settings/registry.tsx` |
| Add a native window command | `src/main.rs`, and `permissions/desktop-commands.toml`, or the app refuses it |
| Add a configuration key | core's `config.rs` with `DEFAULT_FILE` (`[tui]` keys: the CLI's `config.rs`), and `docs/configuration.md` |
| Add or change a flag | the CLI's `cli.rs`, `tests/fixtures/help.stdout` and `docs/configuration.md` |
| Change a TUI screen | [docs/design/tui-v2.md](docs/design/tui-v2.md): only the terminal's own colors, and each fact in one place on the screen |

If only one app gets a feature, say so in the pull request.

## Limits

- **Linux, macOS and Windows.** The terminal app runs on Linux and macOS only. What
  differs between systems is in `crates/robotrun-core/src/sys`, and nothing else in core
  calls the system directly ([ADR 0004](docs/adr/0004-windows-desktop.md)). You can check
  most of it without Windows: see [CONTRIBUTING.md](CONTRIBUTING.md#check-your-change).
- **Robot Framework 7**: CI tests 7.0.1 and 7.5.1.
- **Rust 1.88** is the oldest supported version. Use nothing newer.
- **No new dependency** without the maintainer's agreement. The code writes small
  things by hand on purpose.
- **Not a CI runner, an editor or a results server.** RobotRun shows runs it started.
- **Leave alone** unless the task is about them: version numbers, `install.sh` (its URL
  is public), `packaging/`, the release workflows, the recordings on the website, and
  generated icons.
- Files people already have must keep working: the configuration, project state and run
  history. If a change breaks one, say it first in the pull request.

## Run it

```sh
demo=crates/robotrun-core/tests/fixtures/demo   # one test fails on purpose
tmp=$(mktemp -d)
export XDG_CONFIG_HOME=$tmp/config XDG_STATE_HOME=$tmp/state

cargo run -- --list "$demo"                                        # no terminal needed
cargo run -- --python .venv/bin/python --output-dir "$tmp/runs" "$demo"      # the TUI
cargo run -p robotrun-desktop --no-default-features --features web --bin robotrun-web -- \
  --python .venv/bin/python --output-dir "$tmp/runs" --port 7878 "$demo"     # the desktop UI, in a browser
```

The two `XDG_*` variables and `--output-dir` keep you out of the person's own settings
and run history: always set them. The TUI needs a real terminal. Without one, test it
the way `crates/robotrun-cli/tests/flows.rs` does. The browser needs `pnpm build` first,
and a new `cargo` build after it: the UI is compiled into the program.

## Test it

```sh
export ROBOTRUN_TEST_PYTHON="$PWD/.venv/bin/python"
cargo test -p robotrun-core --test planning     # one file
cargo test -p robotrun keymap                   # by name
```

- **Skipped looks like passed.** Without `ROBOTRUN_TEST_PYTHON`, every test that runs
  real Robot Framework prints `skipped` and passes. Never report the tests as passing
  if you did not set it.
- A plain `cargo test` leaves out the desktop app. After a change in core, test the
  whole workspace.
- The first workspace build and test run can take over ten minutes. Run it in the
  background, and don't take a slow run for a stuck one.
- Fix a bug by first writing a test that fails, then fixing it.
- Tests use temporary directories for `HOME` and `XDG_*`. Yours must too.
- `help.stdout` and the other files in `crates/robotrun-cli/tests/fixtures` pin exact
  output. Update one only when the new output is what you want, never to make a test
  pass.
- Don't delete, skip or loosen a test to get past it. If you think it is wrong, say so.

## Style

Write like the code around you: comments say why, not what; names are short and plain;
`cargo fmt` and `clippy` leave nothing. Avoid `unwrap` outside tests unless it cannot
fail. Use short sentences and common words in messages and docs. Many readers are
testers, not Rust developers.

## Before a pull request

1. Run [every check for what you changed](CONTRIBUTING.md#check-your-change). Report
   what failed or what you could not run, in those words.
2. Read your whole diff. Remove leftovers, unrelated edits and formatting changes.
3. Update the docs the change makes wrong.
4. Commit as [CONTRIBUTING.md](CONTRIBUTING.md#commits) says, on a branch from
   `develop`. Add no `Co-Authored-By` or "generated with" line for yourself.
5. **Ask the person before you push, open a pull request or post anything.** They must
   have read the diff and run the change: they answer for it.
6. Fill in [the template](.github/PULL_REQUEST_TEMPLATE.md) with what you really did,
   and name yourself in its last line. Tick no box for something you did not do. Leave
   "I ran the app" and "I read every line" to the person.

To open an issue from the command line, answer the same questions as the form in
`.github/ISSUE_TEMPLATE/`, and look for an existing one first. Remove secrets, private
names and paths from logs and screenshots.

Never push to `develop` or `main`, force-push a shared branch, create a tag (a tag
starts a release) or run `scripts/release.sh`.

## Stop and ask

Ask the person when the task would change what RobotRun is, break an architecture rule,
add a dependency, change a file format, or touch far more code than they expect. Ask
too when the code and the docs disagree and you can't tell which is right.
