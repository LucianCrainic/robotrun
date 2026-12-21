//! User flows of TUI v2 through the real binary on a pseudo-terminal, with a
//! real Robot Framework (`ROBOTRUN_TEST_PYTHON`; the flows that run tests are
//! skipped without it). Each flow has its own home, XDG directories and
//! project copy. Assertions rest on durable effects (files, the state file,
//! run directories and their sidecars, `output.xml`, the exit status); the
//! screen is read only for stable anchors such as the footer's mode pill.
mod common;
use common::{ChildGuard, Pty, assert_restored, demo};
use robotrun_core::{
    config::{Config, ConfigOverrides},
    dirs::Dirs,
    history::{self, RunMeta},
    state::{ProjectState, StateStore},
};
use std::{
    collections::BTreeMap,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

const UP: &[u8] = b"\x1b[A";
const ESC: &[u8] = b"\x1b";
const ENTER: &[u8] = b"\r";
/// A run of the small fixture takes a second or two; Robot's start-up
/// dominates. Generous for a loaded machine, still bounded.
const RUN_TIMEOUT: Duration = Duration::from_secs(20);
/// Longer than the delete confirmation ignores keys after it opens (150 ms).
const DELETE_PAUSE: Duration = Duration::from_millis(300);

/// The Robot Python as an absolute path (`common::python`).
fn python() -> Option<PathBuf> {
    let python = common::python();
    if python.is_none() {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
    }
    python
}

/// One user: a home (with the XDG directories inside, as `isolate` sets
/// them) and a project, in one temporary directory.
struct Flow {
    _temp: tempfile::TempDir,
    root: PathBuf,
}
impl Flow {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        // Canonical, so paths compare with what the binary records.
        let root = temp.path().canonicalize().unwrap();
        for dir in ["home", "project"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        Self { _temp: temp, root }
    }
    fn home(&self) -> PathBuf {
        self.root.join("home")
    }
    fn project(&self) -> PathBuf {
        self.root.join("project")
    }
    fn dirs(&self) -> Dirs {
        Dirs {
            home: self.home(),
            config_home: self.home().join("config"),
            state_home: self.home().join("state"),
        }
    }
    fn state_file(&self) -> PathBuf {
        StateStore::for_project(&self.dirs(), &self.project())
            .path()
            .to_path_buf()
    }
    /// The saved project state; panics when the file is missing or unreadable.
    fn state(&self) -> ProjectState {
        let text = std::fs::read_to_string(self.state_file())
            .unwrap_or_else(|error| panic!("{}: {error}", self.state_file().display()));
        toml::from_str(&text).unwrap()
    }
    /// Where the binary keeps this project's runs (`history.dir`, by
    /// default `~/.robotrun/{project}` in the flow's home), resolved by the
    /// same configuration loader so the flows follow the default.
    fn results(&self) -> PathBuf {
        Config::load_with(
            &self.project(),
            None,
            &self.dirs(),
            &ConfigOverrides::default(),
        )
        .unwrap()
        .output_dir
    }
    /// Run directories, oldest first (their names sort by start).
    fn runs(&self) -> Vec<PathBuf> {
        let Ok(entries) = std::fs::read_dir(self.results()) else {
            return vec![];
        };
        let mut runs: Vec<PathBuf> = entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect();
        runs.sort();
        runs
    }
    /// Launch on the project; `args` go before the project path.
    fn launch(&self, pty: &Pty, args: &[&str]) -> ChildGuard {
        let mut all: Vec<PathBuf> = args.iter().map(PathBuf::from).collect();
        all.push(self.project());
        pty.spawn(&self.home(), all)
    }
    /// Wait for the `index`-th run directory (from 0, oldest first) to be
    /// recorded, i.e. its sidecar has a verdict.
    fn wait_run(&self, pty: &mut Pty, index: usize) -> (PathBuf, RunMeta) {
        pty.wait_until(RUN_TIMEOUT, &format!("run {}", index + 1), || {
            let dir = self.runs().get(index)?.clone();
            let meta = recorded(&dir)?;
            Some((dir, meta))
        })
    }
}

/// The sidecar of a finished run (its verdict is set once recorded).
fn recorded(dir: &Path) -> Option<RunMeta> {
    history::read_meta(dir)
        .ok()
        .flatten()
        .filter(|meta| !meta.verdict.is_empty())
}

fn id(dir: &Path) -> String {
    dir.file_name().unwrap().to_string_lossy().into_owned()
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The demo's sources (a local run may have left an ignored `.robotrun/`).
fn copy_demo(project: &Path) {
    for entry in std::fs::read_dir(demo()).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() {
            std::fs::copy(&path, project.join(path.file_name().unwrap())).unwrap();
        }
    }
}

/// Two tests; `Flaky Once` fails the first time it runs in this project and
/// passes after, through a marker file beside the suite.
fn flaky_project(project: &Path) {
    write(
        &project.join("Flaky.robot"),
        "*** Settings ***\n\
         Library    OperatingSystem\n\
         \n\
         *** Test Cases ***\n\
         Steady\n\
         \x20   No Operation\n\
         \n\
         Flaky Once\n\
         \x20   ${seen}=    Run Keyword And Return Status    File Should Exist    ${CURDIR}${/}flaky.marker\n\
         \x20   Create File    ${CURDIR}${/}flaky.marker\n\
         \x20   Should Be True    ${seen}    the first attempt fails\n",
    );
}

/// One passing test.
fn steady_project(project: &Path) {
    write(
        &project.join("Steady.robot"),
        "*** Test Cases ***\nSteady\n    No Operation\n",
    );
}

/// A virtual environment whose interpreter is the test's Robot Python: a
/// `pyvenv.cfg` and a `bin/python` script.
fn fake_venv(root: &Path, python: &Path) {
    write(
        &root.join("pyvenv.cfg"),
        "home = /usr/bin\ninclude-system-site-packages = false\n",
    );
    let interpreter = root.join("bin").join("python");
    write(
        &interpreter,
        &format!("#!/bin/sh\nexec '{}' \"$@\"\n", python.display()),
    );
    std::fs::set_permissions(&interpreter, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Every file below `dir` with its bytes.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(&path).unwrap());
            }
        }
    }
    files
}

/// The final status of test `name` in an `output.xml`: the last `<status>`
/// inside its `<test>` element.
fn test_status(output: &str, name: &str) -> String {
    let attribute = format!("name=\"{name}\"");
    let start = output
        .match_indices("<test ")
        .map(|(at, _)| at)
        .find(|&at| output[at..].split('>').next().unwrap().contains(&attribute))
        .unwrap_or_else(|| panic!("no test {name:?} in output.xml"));
    let body = &output[start..];
    let body = &body[..body.find("</test>").unwrap()];
    let status = body.rfind("<status status=\"").unwrap() + "<status status=\"".len();
    body[status..].split('"').next().unwrap().to_owned()
}

/// Quit from an idle screen and check the terminal is back as it was.
fn quit(pty: &mut Pty, child: &mut ChildGuard, before: &libc::termios) {
    pty.send(b"q");
    let status = pty.wait_exit(child, Duration::from_secs(10));
    assert!(status.success(), "{status:?}");
    assert_restored(before, &pty.termios());
}

#[test]
fn first_launch_opens_the_explorer_and_quitting_saves_state_only_in_the_isolated_home() {
    let flow = Flow::new();
    copy_demo(&flow.project());
    let real_state = StateStore::for_project(&Dirs::from_env(), &flow.project())
        .path()
        .to_path_buf();
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &[]);
    pty.wait_pill("EXPLORER");
    assert!(
        !flow.state_file().exists(),
        "nothing is saved before quitting"
    );
    quit(&mut pty, &mut child, &before);
    // Quitting saves the state (Command::Quit → SaveState, Exit), here only.
    let state = flow.state();
    assert_eq!(state.environment, None);
    assert!(!state.results_reset);
    assert!(!real_state.exists(), "{} was written", real_state.display());
    assert!(
        !flow.dirs().config_file().exists(),
        "a first launch writes no configuration"
    );
    assert!(
        !flow.project().join(".robotrun").exists(),
        "opening a project writes nothing into it"
    );
}

/// `~/.virtualenvs/<WRAPPED>` (virtualenvwrapper) and the project's `.venv`,
/// both with Robot.
const WRAPPED: &str = "wrapped-rf";
fn two_environments(flow: &Flow, python: &Path) {
    fake_venv(&flow.home().join(".virtualenvs").join(WRAPPED), python);
    fake_venv(&flow.project().join(".venv"), python);
}
/// The picker is open and lists both environments, probed with Robot.
fn picker_lists_both(pty: &mut Pty) {
    pty.wait_screen(
        Duration::from_secs(10),
        "both environments probed in the picker",
        |screen| {
            screen.footer().contains("ENVIRONMENT")
                && screen.has_row_with(&[WRAPPED, "RF 7."])
                && screen.has_row_with(&["./.venv", "RF 7."])
        },
    );
}

#[test]
fn the_picker_lists_project_and_virtualenvwrapper_environments_of_the_home() {
    let Some(python) = python() else { return };
    let flow = Flow::new();
    steady_project(&flow.project());
    two_environments(&flow, &python);
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &[]);
    // Two environments with Robot and no choice yet: once the probes settle,
    // the first-run prompt opens the picker by itself (ADR 0002 D4).
    picker_lists_both(&mut pty);
    pty.send(ESC);
    pty.wait_pill("EXPLORER");
    pty.send(b"e");
    picker_lists_both(&mut pty);
    pty.send(ESC);
    pty.wait_pill("EXPLORER");
    quit(&mut pty, &mut child, &before);
    // Closing the picker chose nothing.
    assert_eq!(flow.state().environment, None);
}

#[test]
fn a_picked_environment_is_remembered_across_launches_and_recorded_by_its_runs() {
    let Some(python) = python() else { return };
    let flow = Flow::new();
    steady_project(&flow.project());
    two_environments(&flow, &python);
    // A default keeps the first-run prompt away; picking overrides it.
    write(
        &flow.dirs().config_file(),
        &format!("[environments]\ndefault = \"{WRAPPED}\"\n"),
    );
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &[]);
    pty.wait_screen(
        Duration::from_secs(10),
        "the default environment in the header",
        |screen| screen.footer().contains("EXPLORER") && screen.header().contains(WRAPPED),
    );
    pty.send(b"e");
    picker_lists_both(&mut pty);
    // Rows in source order: project (.venv), virtualenvwrapper (the cursor,
    // on the environment in use), PATH.
    pty.send(UP);
    pty.send(ENTER);
    pty.wait_screen(
        Duration::from_secs(10),
        "the picked environment in the header",
        |screen| screen.footer().contains("EXPLORER") && screen.header().contains(".venv"),
    );
    quit(&mut pty, &mut child, &before);
    let interpreter = flow.project().join(".venv").join("bin").join("python");
    assert_eq!(flow.state().environment, Some(interpreter));

    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &[]);
    pty.wait_screen(
        Duration::from_secs(10),
        "the remembered environment in the header",
        |screen| {
            let header = screen.header();
            screen.footer().contains("EXPLORER")
                && header.contains(".venv")
                && !header.contains(WRAPPED)
        },
    );
    pty.send(b"t");
    pty.wait_pill("REVIEW");
    pty.send(ENTER);
    let (_, meta) = flow.wait_run(&mut pty, 0);
    assert_eq!(meta.verdict, "passed", "{meta:?}");
    let environment = meta.environment.expect("the run records its environment");
    assert_eq!(environment.name, ".venv");
    assert_eq!(environment.path, flow.project().join(".venv"));
    assert!(
        environment
            .robot
            .as_deref()
            .is_some_and(|v| v.starts_with("7.")),
        "{environment:?}"
    );
    quit(&mut pty, &mut child, &before);
}

/// Start a run of everything: select all, review, run.
fn run_all(pty: &mut Pty) {
    pty.send(b"a");
    pty.send(b"r");
    pty.wait_pill("REVIEW");
    pty.send(ENTER);
}

#[test]
fn rerunning_failures_then_merging_replaces_the_failure_and_keeps_native_artifacts() {
    let Some(python) = python() else { return };
    let flow = Flow::new();
    flaky_project(&flow.project());
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &["--python", python.to_str().unwrap()]);
    pty.wait_pill("EXPLORER");
    run_all(&mut pty);
    let (first, meta) = flow.wait_run(&mut pty, 0);
    assert_eq!(meta.verdict, "failed", "{meta:?}");
    assert_eq!(meta.planned.len(), 2);
    let output = std::fs::read_to_string(first.join("output.xml")).unwrap();
    assert_eq!(test_status(&output, "Flaky Once"), "FAIL");
    // Rerun the viewed run's failures: a review with a fixed target.
    pty.send(b"F");
    pty.wait_pill("REVIEW");
    pty.send(ENTER);
    let (second, meta) = flow.wait_run(&mut pty, 1);
    assert_eq!(meta.verdict, "passed", "{meta:?}");
    assert_eq!(meta.planned.len(), 1, "only the failure reruns");
    let sources: Vec<(PathBuf, Vec<u8>)> = [&first, &second]
        .map(|dir| dir.join("output.xml"))
        .into_iter()
        .map(|path| (path.clone(), std::fs::read(&path).unwrap()))
        .collect();
    // History: mark both runs (newest first), merge them.
    pty.send(b"H");
    pty.wait_pill("HISTORY");
    for key in [b"g", b" ", b"j", b" "] {
        pty.send(key);
    }
    pty.send(b"m");
    pty.wait_pill("REVIEW");
    pty.send(ENTER);
    let (merged, meta) = flow.wait_run(&mut pty, 2);
    assert_eq!(meta.merged_from, [id(&first), id(&second)], "oldest first");
    assert_eq!(meta.verdict, "passed", "{meta:?}");
    let output = std::fs::read_to_string(merged.join("output.xml")).unwrap();
    assert_eq!(test_status(&output, "Flaky Once"), "PASS", "{output}");
    assert_eq!(test_status(&output, "Steady"), "PASS");
    for file in ["log.html", "report.html"] {
        assert!(merged.join(file).is_file(), "{file}");
    }
    for (path, bytes) in sources {
        assert!(
            std::fs::read(&path).unwrap() == bytes,
            "{} was rewritten",
            path.display()
        );
    }
    quit(&mut pty, &mut child, &before);
}

#[test]
fn reset_is_remembered_and_deletes_nothing() {
    let Some(python) = python() else { return };
    let flow = Flow::new();
    flaky_project(&flow.project());
    let python = python.to_str().unwrap();
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &["--python", python]);
    pty.wait_pill("EXPLORER");
    run_all(&mut pty);
    flow.wait_run(&mut pty, 0);
    let kept = snapshot(&flow.project());
    pty.send(b"X");
    let store = StateStore::at(flow.state_file());
    pty.wait_until(Duration::from_secs(5), "the reset to be saved", || {
        store.load().0.results_reset.then_some(())
    });
    assert!(
        snapshot(&flow.project()) == kept,
        "reset deleted or changed files"
    );
    quit(&mut pty, &mut child, &before);
    assert!(flow.state().results_reset);
    // Still reset on the next launch: restoring keeps the flag.
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &["--python", python]);
    pty.wait_pill("EXPLORER");
    quit(&mut pty, &mut child, &before);
    assert!(flow.state().results_reset);
    assert!(
        snapshot(&flow.project()) == kept,
        "relaunching changed files"
    );
}

#[test]
fn deleting_a_run_asks_first_and_removes_exactly_that_directory() {
    let Some(python) = python() else { return };
    let flow = Flow::new();
    steady_project(&flow.project());
    let mut pty = Pty::open();
    let before = pty.termios();
    let mut child = flow.launch(&pty, &["--python", python.to_str().unwrap()]);
    pty.wait_pill("EXPLORER");
    for index in 0..2 {
        pty.send(b"t");
        pty.wait_pill("REVIEW");
        pty.send(ENTER);
        flow.wait_run(&mut pty, index);
    }
    let runs = flow.runs();
    let newest = runs[1].clone();
    let all = snapshot(&flow.project());
    pty.send(b"H");
    pty.wait_pill("HISTORY");
    pty.send(b"g");
    // Declined twice: `n`, then Esc. The dialog ignores keys for a moment
    // after it opens (typed ahead, they must not answer it): wait it out.
    for keep in [b"n".as_slice(), ESC] {
        pty.send(b"d");
        pty.wait_pill("DELETE");
        pty.pump(DELETE_PAUSE);
        pty.send(keep);
        pty.wait_pill("HISTORY");
        assert!(snapshot(&flow.project()) == all, "keeping deleted files");
    }
    // Typed ahead with the key that opens it, `y` deletes nothing, nor does Enter.
    pty.send(b"dy");
    pty.wait_pill("DELETE");
    pty.pump(DELETE_PAUSE);
    pty.send(ENTER);
    pty.pump(Duration::from_millis(300));
    assert!(pty.screen.footer().contains("DELETE"));
    assert!(snapshot(&flow.project()) == all, "typeahead deleted files");
    pty.send(b"y");
    pty.wait_until(Duration::from_secs(5), "the run to be deleted", || {
        (!newest.exists()).then_some(())
    });
    let expected: BTreeMap<_, _> = all
        .into_iter()
        .filter(|(path, _)| !path.starts_with(&newest))
        .collect();
    assert!(
        snapshot(&flow.project()) == expected,
        "more than {} changed",
        newest.display()
    );
    assert_eq!(flow.runs(), [runs[0].clone()]);
    pty.wait_pill("HISTORY");
    quit(&mut pty, &mut child, &before);
}
