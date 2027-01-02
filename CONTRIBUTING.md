# Contributing to RobotRun

Thank you for helping. You don't need to know Rust: trying RobotRun on your
system and telling us how it went is what we need most right now.

| You want to | Go to |
| --- | --- |
| Report a bug, suggest a small improvement or fix the docs | [Open an issue](https://github.com/LucianCrainic/robotrun/issues/new/choose) |
| Ask a question | [Q&A](https://github.com/LucianCrainic/robotrun/discussions/categories/q-a) |
| Propose something big | [Ideas](https://github.com/LucianCrainic/robotrun/discussions/categories/ideas) |
| Say how RobotRun works on your system | [Discussions](https://github.com/LucianCrainic/robotrun/discussions/categories/general) |
| Change the code | Read on |

Working with a coding agent? It must follow [AGENTS.md](AGENTS.md), and
[you answer for what it writes](#working-with-a-coding-agent).

## What fits RobotRun

RobotRun is an interface to run and monitor Robot Framework tests, and it stays
simple on purpose. Every feature makes the app a little less simple for everyone.

- **Small changes walk in.** A bug fix, a missing shortcut, a clearer message:
  open a pull request. For a small feature, open an issue first.
- **Big changes talk first.** If it changes what RobotRun is, adds a dependency
  or changes a decision in [`docs/adr/`](docs/adr), start a discussion before
  you write code. The answer can be no, and your time matters.

Fixing what exists comes before adding to it.

## Set up

You need [Rust](https://rustup.rs) 1.88 or later and Python 3. For the desktop
app you also need [pnpm](https://pnpm.io/installation) with Node 20 or later, and
Chrome for its tests. RobotRun builds on Linux and macOS. On Windows only the engine
and the desktop app build, with Visual Studio's C++ build tools and
[Git](https://git-scm.com), whose `bash` runs the scripts and the tests' fake programs.

Fork the repository on GitHub, then:

```sh
git clone https://github.com/<you>/robotrun.git
cd robotrun
git switch -c fix/short-name        # from develop, the default branch

# Robot Framework, for the tests that run it
python3 -m venv .venv
.venv/bin/pip install robotframework
export ROBOTRUN_TEST_PYTHON="$PWD/.venv/bin/python"
```

On Linux, `scripts/desktop.sh deps` installs the system libraries the desktop app
needs (it uses sudo). On Windows, use `.venv\Scripts\python.exe` where this guide says
`.venv/bin/python`, and add `-p robotrun-core -p robotrun-desktop` to the `cargo`
commands in place of `--workspace`.

> [!IMPORTANT]
> Without `ROBOTRUN_TEST_PYTHON`, every test that runs the real Robot Framework is
> skipped, and still counts as passed. Set it in each new terminal.

The README shows how to run your changes: [the TUI](README.md#develop-the-tui)
and [the GUI](README.md#develop-the-gui).

## Make the change

[Architecture](docs/architecture.md) explains how the parts fit together. The one
rule to know first: **product logic lives in `robotrun-core`**, and the two apps
only send it commands and draw what it says. The other rules are in
[AGENTS.md](AGENTS.md#architecture-rules); they hold for people too.

- Fix a bug together with a test that fails without the fix.
- Update the docs in the same pull request: `docs/configuration.md` for a setting
  or a flag, `docs/architecture.md` when parts move, the README when a command
  changes.
- Keep to one subject. Formatting or renaming other code makes a change hard to
  review.

### Commits

Write [Conventional Commits](https://www.conventionalcommits.org), with the part
you changed in parentheses:

```text
fix(cli): keep the cursor on the test after a refresh
```

Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`.
Usual scopes: `core`, `cli`, `desktop`, `website`, `readme`, `adr`. If the reason is
not obvious, explain it in the body.

Pull requests are merged with a merge commit, so your commits stay in the history:
each one should make sense alone. Name the branch after the work: `feature/…`,
`fix/…`, `docs/…`.

## Check your change

CI runs all of this on Linux and macOS, and the checks of the engine and the desktop app
on Windows. Run what your change touches before you open a pull request, from the root
of the repository.

**Always**

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
```

A plain `cargo` command covers the engine and the TUI only.

**If you changed `robotrun-core` or `robotrun-desktop`**, check the whole workspace
and the desktop app's UI too, because a change in core can break the desktop app. The
UI's tests use the built UI and `target/debug/robotrun-web`, so build both first, and
again after each change:

```sh
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --all-features --locked

(cd crates/robotrun-desktop && pnpm install --frozen-lockfile && pnpm build)
cargo build --locked -p robotrun-desktop --no-default-features --features web --bin robotrun-web
(cd crates/robotrun-desktop && pnpm test)
```

**If you changed how the engine uses the system** (processes, paths, files), check that it
still compiles for Windows. This needs no Windows:

```sh
rustup target add x86_64-pc-windows-msvc
cargo clippy --locked --target x86_64-pc-windows-msvc -p robotrun-core -p robotrun-desktop \
    --no-default-features --features web --all-targets -- -D warnings
```

**If you changed a front-end**, this must print nothing:

```sh
grep -rnE 'planner::|runner::|filter::parse' crates/robotrun-cli/src crates/robotrun-desktop/src
```

**If you changed a script**, with [ShellCheck](https://www.shellcheck.net):

```sh
shellcheck -S warning install.sh scripts/*.sh packaging/*/*.sh
```

**If you changed the website**, `docs/configuration.md` or the app's colors or logo
(Node 22 or later):

```sh
(cd website && pnpm install --frozen-lockfile && pnpm build)
```

CI tests Robot Framework 7.0.1 and 7.5.1. If your change depends on what Robot
prints or writes, try both: install the other one in a second environment and point
`ROBOTRUN_TEST_PYTHON` at it.

Then **use the app**: run your change on the demo project,
`crates/robotrun-core/tests/fixtures/demo` (one of its tests fails on purpose), or on
your own. Tests don't see a crooked layout.

## Open the pull request

Open it against `develop` and fill in the template. A draft is fine if you want an
opinion early. A good pull request:

- says what was wrong or missing, and links the issue;
- says how you checked it, and on which system;
- shows a screenshot or a recording if anything on the screen changed;
- passes CI. Say so if you need help with a failure.

Version numbers, tags and releases are the maintainer's
([Releasing](docs/releasing.md)): leave them alone.

Your contribution is published under the [MIT License](LICENSE).

## Working with a coding agent

Agents are welcome here, and part of RobotRun is written with them.
[AGENTS.md](AGENTS.md) gives yours the rules, the limits and the checks. Most agents
read it on their own; [CLAUDE.md](CLAUDE.md) points Claude Code to it. If yours does
not, tell it to.

The pull request is still yours:

- Read every line before you open it, and be ready to explain it.
- Run the app yourself and look at the change.
- Answer the review in your own words.
- Say in the pull request that you used an agent. It is not a mark against you; it
  tells the reviewer where to look.

A pull request that nobody read or ran before opening it will be closed.
