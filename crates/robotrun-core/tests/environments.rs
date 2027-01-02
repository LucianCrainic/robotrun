//! Environment discovery, probing, selection and runs in an environment
//! (ADR 0002 D4), against fake home trees. Probes and runs use shell
//! scripts as interpreters; the real probe needs ROBOTRUN_TEST_PYTHON.
mod common;

use robotrun_core::engine::Engine;
use robotrun_core::{
    config::Config,
    discovery,
    environments::{
        self, ActiveEnvironment, DiscoveryInput, EnvReason, EnvSource, Environment, Probe,
    },
    protocol::{Command, CoreEvent, Effect, Notice},
    session::{Restore, Session},
    state::ProjectState,
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use tempfile::TempDir;

const ALL: [EnvSource; 9] = [
    EnvSource::Project,
    EnvSource::Active,
    EnvSource::Virtualenvwrapper,
    EnvSource::Pyenv,
    EnvSource::Poetry,
    EnvSource::Pipenv,
    EnvSource::Conda,
    EnvSource::Hatch,
    EnvSource::Configured,
];

// ---- fixtures ----

/// Where pyenv is below the home directory.
const PYENV: &str = if cfg!(windows) {
    ".pyenv/pyenv-win"
} else {
    ".pyenv"
};

/// A temporary directory with `project/suite.robot` and an empty `home/`.
struct Fixture {
    _temp: TempDir,
    project: PathBuf,
    home: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = robotrun_core::dirs::canonicalize(temp.path()).unwrap();
        let project = root.join("project");
        let home = root.join("home");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::write(
            project.join("suite.robot"),
            "*** Test Cases ***\nOne\n    No Operation\n",
        )
        .unwrap();
        Self {
            _temp: temp,
            project,
            home,
        }
    }
    fn input(&self, vars: &[(&str, &Path)], include: &[EnvSource]) -> DiscoveryInput {
        DiscoveryInput {
            project: self.project.clone(),
            home: self.home.clone(),
            vars: vars
                .iter()
                .map(|(name, value)| (name.to_string(), value.display().to_string()))
                .collect::<BTreeMap<_, _>>(),
            search_paths: vec![],
            include: include.to_vec(),
        }
    }
}

/// An empty file at `path` (parents created): an interpreter nobody runs.
fn file(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "").unwrap();
}
/// A venv: `pyvenv.cfg` and an interpreter.
fn venv(root: &Path) -> PathBuf {
    // With one kind of separator, as RobotRun finds it.
    let root = &root.components().collect::<PathBuf>();
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    let interpreter = environments::interpreter(root);
    file(&interpreter);
    interpreter
}
/// A conda environment: `conda-meta/` and an interpreter.
fn conda(root: &Path) {
    fs::create_dir_all(root.join("conda-meta")).unwrap();
    file(&environments::interpreter(root));
}
/// A Python installation: only an interpreter.
fn installation(root: &Path) {
    file(&environments::interpreter(root));
}

fn names(found: &[Environment]) -> Vec<(EnvSource, &str)> {
    found
        .iter()
        .map(|environment| (environment.source, environment.name.as_str()))
        .collect()
}

/// Every source kind below `fixture`, with a few traps.
fn every_source(fixture: &Fixture) -> Vec<PathBuf> {
    let (project, home) = (&fixture.project, &fixture.home);
    venv(&project.join(".venv"));
    venv(&project.join("tools"));
    venv(&project.join("api/.venv"));
    fs::write(project.join(".env"), "SECRET=1\n").unwrap();
    fs::create_dir_all(project.join("docs")).unwrap();
    venv(&project.join("node_modules/.venv"));
    venv(&project.join(".git/.venv"));
    fs::create_dir_all(project.join("broken")).unwrap();
    fs::write(project.join("broken/pyvenv.cfg"), "").unwrap();

    venv(&home.join(".virtualenvs/wrap1"));
    venv(&home.join(".venvs/wrap2"));
    venv(&home.join("venvs/wrap3"));
    installation(&home.join(PYENV).join("versions/3.12.3"));
    venv(&home.join(PYENV).join("versions/3.12.3/envs/tools-3.12"));
    venv(&home.join(".cache/pypoetry/virtualenvs/proj-a1b2-py3.12"));
    venv(&home.join(".local/share/virtualenvs/pipenv-x9y8"));
    conda(&home.join("miniconda3"));
    conda(&home.join("miniconda3/envs/data"));
    conda(&home.join("miniconda3/envs/science"));
    fs::create_dir_all(home.join("miniconda3/envs/empty/conda-meta")).unwrap();
    venv(&home.join(".local/share/hatch/env/virtual/proj/Xy12/default"));
    venv(&home.join("custom/single"));
    venv(&home.join("custom/many/b"));
    venv(&home.join("custom/many/a"));
    vec![home.join("custom/single"), home.join("custom/many")]
}

// ---- discovery ----

#[test]
fn every_source_is_found_in_display_order_and_deduplicated() {
    let fixture = Fixture::new();
    let search_paths = every_source(&fixture);
    let mut input = fixture.input(
        &[
            ("VIRTUAL_ENV", &fixture.project.join(".venv")),
            ("CONDA_PREFIX", &fixture.home.join("miniconda3/envs/data")),
        ],
        &ALL,
    );
    input.search_paths = search_paths;
    let found = environments::discover(&input);
    assert_eq!(
        names(&found),
        [
            (EnvSource::Project, ".venv"),
            (EnvSource::Project, "api/.venv"),
            (EnvSource::Project, "tools"),
            // VIRTUAL_ENV is the project's .venv: listed once, under Project.
            (EnvSource::Active, "data"),
            (EnvSource::Virtualenvwrapper, "wrap1"),
            (EnvSource::Virtualenvwrapper, "wrap2"),
            (EnvSource::Virtualenvwrapper, "wrap3"),
            (EnvSource::Pyenv, "3.12.3"),
            (EnvSource::Pyenv, "tools-3.12"),
            (EnvSource::Poetry, "proj-a1b2-py3.12"),
            (EnvSource::Pipenv, "pipenv-x9y8"),
            (EnvSource::Conda, "miniconda3"),
            (EnvSource::Conda, "science"),
            (EnvSource::Hatch, "proj/Xy12/default"),
            (EnvSource::Configured, "a"),
            (EnvSource::Configured, "b"),
            (EnvSource::Configured, "single"),
        ]
    );
    let venv = &found[0];
    assert_eq!(venv.root, fixture.project.join(".venv"));
    assert_eq!(
        venv.interpreter,
        environments::interpreter(&fixture.project.join(".venv"))
    );
    assert!(
        found
            .iter()
            .all(|environment| environment.probe == Probe::Pending)
    );
    assert_eq!(environments::discover(&input), found, "deterministic");
}

#[test]
fn only_included_sources_are_searched_and_display_order_is_kept() {
    let fixture = Fixture::new();
    every_source(&fixture);
    let input = fixture.input(&[], &[EnvSource::Pipenv, EnvSource::Project]);
    assert_eq!(
        names(&environments::discover(&input)),
        [
            (EnvSource::Project, ".venv"),
            (EnvSource::Project, "api/.venv"),
            (EnvSource::Project, "tools"),
            (EnvSource::Pipenv, "pipenv-x9y8"),
        ]
    );
    assert!(environments::discover(&fixture.input(&[], &[])).is_empty());
}

#[test]
fn missing_directories_find_nothing_and_variables_redirect_sources() {
    let fixture = Fixture::new();
    assert!(environments::discover(&fixture.input(&[], &ALL)).is_empty());
    let workon = fixture.home.join("elsewhere/workon");
    let pyenv = fixture.home.join("elsewhere/pyenv");
    venv(&workon.join("wrapped"));
    installation(&pyenv.join("versions/3.11.9"));
    venv(&fixture.home.join(".virtualenvs/ignored"));
    let input = fixture.input(&[("WORKON_HOME", &workon), ("PYENV_ROOT", &pyenv)], &ALL);
    assert_eq!(
        names(&environments::discover(&input)),
        [
            (EnvSource::Virtualenvwrapper, "wrapped"),
            (EnvSource::Pyenv, "3.11.9"),
        ]
    );
}

#[test]
fn a_dotenv_file_is_not_an_environment_but_a_venv_named_env_is() {
    let fixture = Fixture::new();
    fs::write(fixture.project.join(".env"), "TOKEN=x\n").unwrap();
    let input = fixture.input(&[], &[EnvSource::Project]);
    assert!(environments::discover(&input).is_empty());
    fs::remove_file(fixture.project.join(".env")).unwrap();
    venv(&fixture.project.join(".env"));
    assert_eq!(
        names(&environments::discover(&input)),
        [(EnvSource::Project, ".env")]
    );
}

#[test]
fn configured_search_paths_are_venvs_or_directories_of_venvs() {
    let fixture = Fixture::new();
    let single = fixture.home.join("single");
    let many = fixture.home.join("many");
    venv(&single);
    venv(&many.join("one"));
    conda(&many.join("two"));
    fs::create_dir_all(many.join("not-an-env")).unwrap();
    let mut input = fixture.input(&[], &[EnvSource::Configured]);
    input.search_paths = vec![single.clone(), many.clone(), fixture.home.join("missing")];
    let found = environments::discover(&input);
    assert_eq!(
        names(&found),
        [
            (EnvSource::Configured, "one"),
            (EnvSource::Configured, "single"),
            (EnvSource::Configured, "two"),
        ]
    );
    assert_eq!(found[1].root, single);
}

#[test]
fn the_same_environment_reached_twice_is_listed_once_by_its_first_source() {
    let fixture = Fixture::new();
    let shared = fixture.home.join(".virtualenvs/shared");
    venv(&shared);
    let mut input = fixture.input(&[("VIRTUAL_ENV", &shared)], &ALL);
    input.search_paths = vec![shared.clone(), fixture.home.join(".virtualenvs")];
    assert_eq!(
        names(&environments::discover(&input)),
        [(EnvSource::Active, "shared")]
    );
}

#[test]
fn venvs_sharing_a_base_interpreter_stay_distinct_and_symlinked_roots_merge() {
    let fixture = Fixture::new();
    let pyenv = fixture.home.join(PYENV);
    let base = pyenv.join("versions/3.12.3");
    installation(&base);
    let real = base.join("envs/api");
    venv(&real);
    // pyenv-virtualenv links `versions/<env>` to `versions/<base>/envs/<env>`.
    common::symlink(&real, &pyenv.join("versions/api"));
    for name in ["one", "two"] {
        let root = fixture.home.join(".virtualenvs").join(name);
        venv(&root);
        fs::remove_file(environments::interpreter(&root)).unwrap();
        common::symlink(
            &environments::interpreter(&base),
            &environments::interpreter(&root),
        );
    }
    let found = environments::discover(&fixture.input(&[], &ALL));
    assert_eq!(
        names(&found),
        [
            (EnvSource::Virtualenvwrapper, "one"),
            (EnvSource::Virtualenvwrapper, "two"),
            (EnvSource::Pyenv, "3.12.3"),
            (EnvSource::Pyenv, "api"),
        ]
    );
    assert_eq!(found[3].root, real, "the first path to the venv wins");
}

// ---- probing ----

mod probing {
    use super::*;

    fn interpreter(dir: &Path, script: &str) -> PathBuf {
        common::program(&dir.join("python"), script)
    }

    #[tokio::test]
    async fn the_probe_runs_in_the_interpreters_directory() {
        let temp = tempfile::tempdir().unwrap();
        let dir = robotrun_core::dirs::canonicalize(temp.path()).unwrap();
        let python = interpreter(
            &dir,
            "(pwd -W 2>/dev/null || pwd -P) > \"$(dirname \"$0\")/cwd\"\necho 3.12.3\necho 7.1.1",
        );
        assert!(matches!(
            environments::probe(&python, environments::PROBE_TIMEOUT).await,
            Probe::Ready { .. }
        ));
        let cwd = fs::read_to_string(dir.join("cwd")).unwrap();
        assert_eq!(Path::new(cwd.trim()), dir);
    }

    #[tokio::test]
    async fn a_robot_module_where_the_probe_runs_is_not_imported() {
        let Ok(real) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
            eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
            return;
        };
        // A planted `robot.py` beside the interpreter, which is where the
        // probe runs: `python -c` would import it from the current directory.
        let temp = tempfile::tempdir().unwrap();
        let planted = temp.path().join("robot.py");
        fs::write(
            &planted,
            "open(__file__ + '.imported', 'w').close()\n__version__ = '0.0.0'\n",
        )
        .unwrap();
        let python = interpreter(temp.path(), &format!("exec '{real}' \"$@\""));
        match environments::probe(&python, TEST_PROBE_TIMEOUT).await {
            Probe::Ready {
                robot: Some(robot), ..
            } => assert!(robot.starts_with("7."), "{robot}"),
            other => panic!("unexpected {other:?}"),
        }
        assert!(!temp.path().join("robot.py.imported").exists());
    }

    #[tokio::test]
    async fn an_interpreter_with_robot_reports_both_versions() {
        let temp = tempfile::tempdir().unwrap();
        let python = interpreter(temp.path(), "echo 3.12.3\necho 7.1.1");
        assert_eq!(
            environments::probe(&python, environments::PROBE_TIMEOUT).await,
            Probe::Ready {
                python: "3.12.3".into(),
                robot: Some("7.1.1".into())
            }
        );
    }

    #[tokio::test]
    async fn an_interpreter_without_robot_reports_its_python() {
        let temp = tempfile::tempdir().unwrap();
        let python = interpreter(
            temp.path(),
            "echo 3.11.9\necho \"ModuleNotFoundError: No module named 'robot'\" >&2\nexit 1",
        );
        assert_eq!(
            environments::probe(&python, environments::PROBE_TIMEOUT).await,
            Probe::Ready {
                python: "3.11.9".into(),
                robot: None
            }
        );
    }

    #[tokio::test]
    async fn garbage_output_fails_the_probe() {
        let temp = tempfile::tempdir().unwrap();
        let python = interpreter(temp.path(), "echo hello world");
        let Probe::Failed(reason) = environments::probe(&python, environments::PROBE_TIMEOUT).await
        else {
            panic!("expected a failure");
        };
        assert!(reason.contains("hello world"), "{reason}");
    }

    #[tokio::test]
    async fn a_hanging_probe_times_out_and_is_killed() {
        let temp = tempfile::tempdir().unwrap();
        let pid_file = temp.path().join("pid");
        let python = interpreter(
            temp.path(),
            &format!("pid $$ > '{}'\nexec sleep 30", pid_file.display()),
        );
        let started = Instant::now();
        let probe = environments::probe(&python, std::time::Duration::from_millis(1500)).await;
        assert!(matches!(&probe, Probe::Failed(reason) if reason.contains("no answer")));
        assert!(started.elapsed() < std::time::Duration::from_secs(6));
        // Under heavy load the shell may be killed before it writes its pid: then
        // there is no process left to check.
        let Some(pid) = fs::read_to_string(&pid_file)
            .ok()
            .and_then(|pid| pid.trim().parse::<u32>().ok())
        else {
            return;
        };
        // The system takes a moment to end a killed process.
        for _ in 0..100 {
            if !common::alive(pid) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("the probe process {pid} was not killed");
    }

    #[tokio::test]
    async fn the_engine_discovers_and_probes_each_interpreter() {
        let fixture = Fixture::new();
        let with_robot = fixture.project.join(".venv");
        let without = fixture.home.join(".virtualenvs/bare");
        for (root, script) in [
            (&with_robot, "echo 3.12.3\necho 7.1.1"),
            (&without, "echo 3.12.3\nexit 1"),
        ] {
            fs::create_dir_all(root).unwrap();
            fs::write(root.join("pyvenv.cfg"), "").unwrap();
            common::program(&environments::interpreter(root), script);
        }
        let (engine, mut events) = Engine::spawn();
        engine.execute(Effect::DiscoverEnvironments(Box::new(
            fixture.input(&[], &ALL),
        )));
        let found = match next(&mut events).await {
            CoreEvent::EnvironmentsDiscovered(found) => found,
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(
            names(&found),
            [
                (EnvSource::Project, ".venv"),
                (EnvSource::Virtualenvwrapper, "bare")
            ]
        );
        engine.execute(Effect::ProbeEnvironments(
            found.iter().map(|e| e.interpreter.clone()).collect(),
        ));
        let mut probes = BTreeMap::new();
        for _ in 0..2 {
            match next(&mut events).await {
                CoreEvent::EnvironmentProbed { interpreter, probe } => {
                    probes.insert(interpreter, probe);
                }
                other => panic!("unexpected {other:?}"),
            }
        }
        let robot = |interpreter: &Path| match &probes[interpreter] {
            Probe::Ready { robot, .. } => robot.clone(),
            other => panic!("unexpected {other:?}"),
        };
        assert_eq!(robot(&found[0].interpreter), Some("7.1.1".into()));
        assert_eq!(robot(&found[1].interpreter), None);
        engine.shutdown().await;
    }
}

/// The real probe's timeout in tests: a cold `import robot` on a loaded CI
/// machine can take longer than the product's `PROBE_TIMEOUT`.
const TEST_PROBE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

#[tokio::test]
async fn the_test_python_reports_robot_framework() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
        return;
    };
    match environments::probe(Path::new(&python), TEST_PROBE_TIMEOUT).await {
        Probe::Ready {
            python,
            robot: Some(robot),
        } => {
            assert!(python.starts_with("3."), "{python}");
            assert!(robot.starts_with("7."), "{robot}");
        }
        other => panic!("unexpected {other:?}"),
    }
}

async fn next(events: &mut tokio::sync::mpsc::Receiver<CoreEvent>) -> CoreEvent {
    tokio::time::timeout(std::time::Duration::from_secs(30), events.recv())
        .await
        .expect("timed out waiting for an engine event")
        .expect("the engine stopped")
}

// ---- session ----

/// An effect by kind, comparable.
#[derive(Debug, PartialEq)]
enum E {
    Discover,
    Probe(Vec<PathBuf>),
    Check(String, bool),
    Prompt,
    Save,
    Notify(Notice),
    Other(String),
}
fn e(effects: Vec<Effect>) -> Vec<E> {
    effects
        .into_iter()
        // The history scan `restore` asks for is not about environments.
        .filter(|effect| !matches!(effect, Effect::ScanHistory { .. }))
        .map(|effect| match effect {
            Effect::DiscoverEnvironments(_) => E::Discover,
            Effect::ProbeEnvironments(paths) => E::Probe(paths),
            Effect::CheckEnvironment { program, python } => E::Check(program, python),
            Effect::PromptEnvironment => E::Prompt,
            Effect::SaveState { .. } => E::Save,
            Effect::Notify(notice) => E::Notify(notice),
            other => E::Other(format!("{other:?}")),
        })
        .collect()
}

fn ready(robot: Option<&str>) -> Probe {
    Probe::Ready {
        python: "3.12.3".into(),
        robot: robot.map(Into::into),
    }
}

/// A session on `fixture.project` with `config`, restored with `state` and
/// discovery of every source (`VIRTUAL_ENV` = `active`).
fn restored(
    fixture: &Fixture,
    config: Config,
    state: ProjectState,
    active: Option<&Path>,
) -> (Session, Vec<E>) {
    let project = discovery::discover(&fixture.project, true).unwrap();
    let mut session = Session::new(project, config, true);
    let vars: Vec<_> = active
        .map(|root| ("VIRTUAL_ENV", root))
        .into_iter()
        .collect();
    let effects = session.restore(
        Restore {
            state_path: Some(fixture.home.join("state.toml")),
            state,
            discovery: Some(fixture.input(&vars, &ALL)),
            ..Restore::default()
        },
        Instant::now(),
    );
    (session, e(effects))
}
fn ev(session: &mut Session, event: CoreEvent) -> Vec<E> {
    e(session.handle(event, Instant::now()))
}
fn cmd(session: &mut Session, command: Command) -> Vec<E> {
    e(session.apply(command, Instant::now()))
}
/// Discover for real and hand the list to the session.
fn discovered(fixture: &Fixture, session: &mut Session) -> Vec<E> {
    let found = environments::discover(&fixture.input(&[], &ALL));
    ev(session, CoreEvent::EnvironmentsDiscovered(found))
}
fn probed(session: &mut Session, interpreter: &Path, probe: Probe) -> Vec<E> {
    ev(
        session,
        CoreEvent::EnvironmentProbed {
            interpreter: interpreter.into(),
            probe,
        },
    )
}
fn interpreters(session: &Session) -> Vec<PathBuf> {
    session
        .environments()
        .iter()
        .map(|environment| environment.interpreter.clone())
        .collect()
}
fn picked(interpreter: &Path, reason: EnvReason) -> ActiveEnvironment {
    ActiveEnvironment::Environment {
        interpreter: interpreter.into(),
        reason,
    }
}
fn path_command(reason: EnvReason) -> ActiveEnvironment {
    ActiveEnvironment::Command {
        program: "robot".into(),
        python: false,
        reason,
    }
}
fn check(interpreter: &Path) -> E {
    E::Check(interpreter.to_string_lossy().into_owned(), true)
}
/// The plan a review of every test would run.
fn reviewed(session: &mut Session) -> robotrun_core::execution::ExecutionPlan {
    cmd(session, Command::SelectAllMatching);
    cmd(session, Command::ReviewSelection);
    let plan = session.review().unwrap().plan.clone().unwrap();
    cmd(session, Command::CloseReview);
    plan
}

/// Project `.venv` and `api/.venv`, home `wrap1` and `wrap2`.
fn four_venvs(fixture: &Fixture) -> [PathBuf; 4] {
    [
        venv(&fixture.project.join(".venv")),
        venv(&fixture.project.join("api/.venv")),
        venv(&fixture.home.join(".virtualenvs/wrap1")),
        venv(&fixture.home.join(".virtualenvs/wrap2")),
    ]
}

#[test]
fn without_restore_or_discovery_the_configured_command_is_used() {
    let fixture = Fixture::new();
    let project = discovery::discover(&fixture.project, true).unwrap();
    let mut session = Session::new(project, Config::default(), true);
    assert_eq!(session.environment(), &path_command(EnvReason::Path));
    assert!(cmd(&mut session, Command::RefreshEnvironments).is_empty());
    assert!(session.environments().is_empty());
    let plan = reviewed(&mut session);
    assert_eq!((plan.program.as_str(), plan.virtual_env), ("robot", None));

    let mut session = Session::new(
        discovery::discover(&fixture.project, true).unwrap(),
        Config::default(),
        true,
    );
    assert!(e(session.restore(Restore::default(), Instant::now())).is_empty());
    assert_eq!(session.environment(), &path_command(EnvReason::Path));
}

#[test]
fn a_cli_executable_wins_and_never_prompts() {
    let fixture = Fixture::new();
    let venvs = four_venvs(&fixture);
    let config = Config {
        robot: "/opt/robot".into(),
        executable_override: true,
        ..Config::default()
    };
    let (mut session, effects) = restored(&fixture, config, ProjectState::default(), None);
    assert_eq!(effects, [E::Discover]);
    let cli = ActiveEnvironment::Command {
        program: "/opt/robot".into(),
        python: false,
        reason: EnvReason::Cli,
    };
    assert_eq!(session.environment(), &cli);
    assert_eq!(
        discovered(&fixture, &mut session),
        [E::Probe(venvs.to_vec())]
    );
    for interpreter in &venvs {
        assert!(probed(&mut session, interpreter, ready(Some("7.1.1"))).is_empty());
    }
    assert_eq!(session.environment(), &cli);
}

#[test]
fn the_remembered_environment_resolves_once_discovered() {
    let fixture = Fixture::new();
    let [_, _, wrap1, _] = four_venvs(&fixture);
    let state = ProjectState {
        environment: Some(wrap1.clone()),
        ..ProjectState::default()
    };
    let (mut session, effects) = restored(&fixture, Config::default(), state, None);
    assert_eq!(effects, [E::Discover]);
    assert_eq!(session.environment(), &ActiveEnvironment::Resolving);
    let effects = discovered(&fixture, &mut session);
    assert_eq!(effects[1..], [check(&wrap1)]);
    assert_eq!(
        session.environment(),
        &picked(&wrap1, EnvReason::Remembered)
    );
    assert_eq!(session.active_environment().unwrap().name, "wrap1");
}

#[test]
fn a_remembered_environment_that_is_gone_falls_through_and_is_kept() {
    let fixture = Fixture::new();
    let gone = fixture.home.join("gone/bin/python");
    let state = ProjectState {
        environment: Some(gone.clone()),
        ..ProjectState::default()
    };
    let (mut session, _) = restored(&fixture, Config::default(), state, None);
    assert!(discovered(&fixture, &mut session).is_empty());
    assert_eq!(session.environment(), &path_command(EnvReason::Path));
    assert_eq!(session.state().environment, Some(gone));
}

#[test]
fn the_configured_default_matches_by_name_or_by_path() {
    let fixture = Fixture::new();
    let [_, _, wrap1, wrap2] = four_venvs(&fixture);
    for (default, expected) in [
        ("wrap2", &wrap2),
        ("~/.virtualenvs/wrap1", &wrap1),
        (&*wrap2.to_string_lossy(), &wrap2),
    ] {
        let mut config = Config::default();
        config.environments.default = default.into();
        let (mut session, _) = restored(&fixture, config, ProjectState::default(), None);
        discovered(&fixture, &mut session);
        assert_eq!(
            session.environment(),
            &picked(expected, EnvReason::Default),
            "{default}"
        );
    }
}

#[test]
fn the_first_project_venv_with_robot_wins_after_its_probes() {
    let fixture = Fixture::new();
    let [dot_venv, api, wrap1, wrap2] = four_venvs(&fixture);
    let (mut session, _) = restored(
        &fixture,
        Config::default(),
        ProjectState::default(),
        Some(&fixture.home.join(".virtualenvs/wrap1")),
    );
    assert_eq!(
        discovered(&fixture, &mut session),
        [E::Probe(vec![
            dot_venv.clone(),
            api.clone(),
            wrap1.clone(),
            wrap2.clone()
        ])]
    );
    assert_eq!(session.environment(), &ActiveEnvironment::Resolving);
    // While resolving, runs use the chain without the waiting step: $VIRTUAL_ENV.
    let plan = reviewed(&mut session);
    assert_eq!(plan.program, wrap1.to_string_lossy());
    assert_eq!(plan.args[..2], ["-m", "robot"]);
    assert_eq!(
        plan.virtual_env,
        Some(fixture.home.join(".virtualenvs/wrap1"))
    );

    assert!(probed(&mut session, &api, ready(Some("7.1.1"))).is_empty());
    assert_eq!(
        session.environment(),
        &ActiveEnvironment::Resolving,
        "the earlier .venv is still pending"
    );
    assert_eq!(probed(&mut session, &dot_venv, ready(None)), [check(&api)]);
    assert_eq!(session.environment(), &picked(&api, EnvReason::Project));
    assert_eq!(session.environment_warning(), None, "nothing checked yet");
    ev(
        &mut session,
        CoreEvent::EnvironmentChecked {
            warning: Some("Supported execution engine is Robot Framework 7.x".into()),
        },
    );
    assert_eq!(
        session.environment_warning(),
        Some("Supported execution engine is Robot Framework 7.x")
    );
}

#[test]
fn without_a_project_venv_with_robot_the_active_one_then_path_is_used() {
    let fixture = Fixture::new();
    let [dot_venv, api, wrap1, _] = four_venvs(&fixture);
    let (mut session, _) = restored(
        &fixture,
        Config::default(),
        ProjectState::default(),
        Some(&fixture.home.join(".virtualenvs/wrap1")),
    );
    discovered(&fixture, &mut session);
    probed(&mut session, &dot_venv, ready(None));
    assert_eq!(
        probed(&mut session, &api, Probe::Failed("boom".into())),
        [check(&wrap1)]
    );
    assert_eq!(session.environment(), &picked(&wrap1, EnvReason::Active));

    let (mut session, _) = restored(&fixture, Config::default(), ProjectState::default(), None);
    discovered(&fixture, &mut session);
    probed(&mut session, &dot_venv, ready(None));
    assert!(probed(&mut session, &api, ready(None)).is_empty());
    assert_eq!(session.environment(), &path_command(EnvReason::Path));
}

#[test]
fn several_environments_with_robot_prompt_exactly_once() {
    let fixture = Fixture::new();
    let venvs = four_venvs(&fixture);
    let (mut session, _) = restored(&fixture, Config::default(), ProjectState::default(), None);
    discovered(&fixture, &mut session);
    let mut prompts = 0;
    for (i, interpreter) in venvs.iter().enumerate() {
        let robot = (i % 2 == 1).then_some("7.1.1");
        let effects = probed(&mut session, interpreter, ready(robot));
        prompts += effects.iter().filter(|e| **e == E::Prompt).count();
        if i < venvs.len() - 1 {
            assert_eq!(prompts, 0, "probes are still pending");
        }
    }
    assert_eq!(prompts, 1);
    // A refresh re-probes everything; the prompt is not repeated.
    assert_eq!(
        cmd(&mut session, Command::RefreshEnvironments),
        [E::Discover]
    );
    let effects = discovered(&fixture, &mut session);
    assert_eq!(
        effects[..2],
        [
            E::Probe(venvs.to_vec()),
            E::Notify(Notice::EnvironmentsRefreshed { found: 4 })
        ]
    );
    for interpreter in &venvs {
        let effects = probed(&mut session, interpreter, ready(Some("7.1.1")));
        assert!(!effects.contains(&E::Prompt));
    }
}

#[test]
fn a_default_or_remembered_choice_that_matches_nothing_does_not_stop_the_prompt() {
    let fixture = Fixture::new();
    let venvs = four_venvs(&fixture);
    // Every environment has Robot: the prompt is due unless something decides.
    let settle = |session: &mut Session| -> Vec<E> {
        discovered(&fixture, session);
        (venvs.iter())
            .flat_map(|interpreter| probed(session, interpreter, ready(Some("7.1.1"))))
            .filter(|effect| matches!(effect, E::Prompt | E::Notify(_)))
            .collect()
    };
    // A default naming no discovered environment is unset, and reported once.
    let mut config = Config::default();
    config.environments.default = "py312".into();
    let (mut session, _) = restored(&fixture, config, ProjectState::default(), None);
    assert_eq!(
        settle(&mut session),
        [
            E::Notify(Notice::EnvironmentDefaultNotFound {
                default: "py312".into()
            }),
            E::Prompt
        ]
    );
    assert_eq!(
        session.environment(),
        &picked(&venvs[0], EnvReason::Project),
        "resolved as if no default were set"
    );
    // A remembered environment that is gone: it falls through (and is kept)
    // and no longer stops the prompt.
    let gone = fixture.home.join("gone/bin/python");
    let state = ProjectState {
        environment: Some(gone.clone()),
        ..ProjectState::default()
    };
    let (mut session, _) = restored(&fixture, Config::default(), state, None);
    assert_eq!(settle(&mut session), [E::Prompt]);
    assert_eq!(session.state().environment, Some(gone));
    // A default that matches still decides, silently.
    let mut config = Config::default();
    config.environments.default = "wrap2".into();
    let (mut session, _) = restored(&fixture, config, ProjectState::default(), None);
    assert!(settle(&mut session).is_empty());
    // `--python`/`--robot` decide before any default: nothing is reported.
    let mut config = Config::default();
    config.environments.default = "py312".into();
    config.executable_override = true;
    let (mut session, _) = restored(&fixture, config, ProjectState::default(), None);
    assert!(settle(&mut session).is_empty());
}
#[test]
fn a_remembered_choice_a_default_or_one_candidate_does_not_prompt() {
    let fixture = Fixture::new();
    let venvs = four_venvs(&fixture);
    let settle = |session: &mut Session, robots: usize| -> usize {
        discovered(&fixture, session);
        venvs
            .iter()
            .enumerate()
            .map(|(i, interpreter)| {
                let robot = (i < robots).then_some("7.1.1");
                let effects = probed(session, interpreter, ready(robot));
                effects.iter().filter(|e| **e == E::Prompt).count()
            })
            .sum()
    };
    let remembered = ProjectState {
        environment: Some(venvs[3].clone()),
        ..ProjectState::default()
    };
    let (mut session, _) = restored(&fixture, Config::default(), remembered, None);
    assert_eq!(settle(&mut session, 4), 0);
    let mut config = Config::default();
    config.environments.default = "wrap1".into();
    let (mut session, _) = restored(&fixture, config, ProjectState::default(), None);
    assert_eq!(settle(&mut session, 4), 0);
    let (mut session, _) = restored(&fixture, Config::default(), ProjectState::default(), None);
    assert_eq!(settle(&mut session, 1), 0);
}

#[test]
fn selecting_saves_notifies_checks_and_plans_in_the_environment() {
    let fixture = Fixture::new();
    let [dot_venv, _, wrap1, _] = four_venvs(&fixture);
    let (mut session, _) = restored(&fixture, Config::default(), ProjectState::default(), None);
    discovered(&fixture, &mut session);
    probed(&mut session, &wrap1, ready(Some("7.1.1")));
    probed(&mut session, &dot_venv, ready(None));
    ev(
        &mut session,
        CoreEvent::EnvironmentChecked {
            warning: Some("stale".into()),
        },
    );

    let effects = cmd(
        &mut session,
        Command::SelectEnvironment {
            interpreter: wrap1.clone(),
        },
    );
    assert_eq!(
        effects,
        [
            E::Save,
            E::Notify(Notice::EnvironmentSelected {
                name: "wrap1".into(),
                robot: Some("7.1.1".into())
            }),
            check(&wrap1),
        ]
    );
    assert_eq!(session.environment(), &picked(&wrap1, EnvReason::Picked));
    assert_eq!(session.state().environment, Some(wrap1.clone()));
    assert_eq!(session.environment_warning(), None);
    let plan = reviewed(&mut session);
    assert_eq!(plan.program, wrap1.to_string_lossy());
    assert_eq!(plan.args[..2], ["-m", "robot"]);
    assert_eq!(
        plan.virtual_env,
        Some(fixture.home.join(".virtualenvs/wrap1"))
    );

    // A later probe of the picked environment does not re-resolve it.
    probed(&mut session, &wrap1, ready(Some("7.2.0")));
    assert_eq!(session.environment(), &picked(&wrap1, EnvReason::Picked));

    let effects = cmd(
        &mut session,
        Command::SelectEnvironment {
            interpreter: dot_venv.clone(),
        },
    );
    assert_eq!(
        effects,
        [
            E::Save,
            E::Notify(Notice::EnvironmentWithoutRobot {
                name: ".venv".into()
            }),
            check(&dot_venv),
        ]
    );

    let effects = cmd(&mut session, Command::SelectRobotCommand);
    assert_eq!(
        effects,
        [
            E::Save,
            E::Notify(Notice::EnvironmentSelected {
                name: "robot".into(),
                robot: None
            }),
            E::Check("robot".into(), false),
        ]
    );
    assert_eq!(session.environment(), &path_command(EnvReason::Picked));
    assert!(
        session.state().robot_command_picked(),
        "the PATH pick is remembered"
    );
    let plan = reviewed(&mut session);
    assert_eq!((plan.program.as_str(), plan.virtual_env), ("robot", None));

    assert!(
        cmd(
            &mut session,
            Command::SelectEnvironment {
                interpreter: fixture.home.join("unknown/bin/python"),
            },
        )
        .is_empty()
    );
    assert_eq!(session.environment(), &path_command(EnvReason::Picked));
}

#[test]
fn a_pick_replaces_a_cli_override() {
    let fixture = Fixture::new();
    let [_, _, wrap1, _] = four_venvs(&fixture);
    let config = Config {
        python: Some("/opt/python".into()),
        executable_override: true,
        ..Config::default()
    };
    let (mut session, _) = restored(&fixture, config, ProjectState::default(), None);
    discovered(&fixture, &mut session);
    let plan = reviewed(&mut session);
    assert_eq!(plan.program, "/opt/python");
    cmd(
        &mut session,
        Command::SelectEnvironment {
            interpreter: wrap1.clone(),
        },
    );
    assert_eq!(session.environment(), &picked(&wrap1, EnvReason::Picked));
    assert_eq!(reviewed(&mut session).program, wrap1.to_string_lossy());
}

#[test]
fn selecting_during_a_run_is_refused() {
    let fixture = Fixture::new();
    let [_, _, wrap1, _] = four_venvs(&fixture);
    let (mut session, _) = restored(&fixture, Config::default(), ProjectState::default(), None);
    discovered(&fixture, &mut session);
    cmd(&mut session, Command::SelectAllMatching);
    cmd(&mut session, Command::ReviewSelection);
    let started = cmd(&mut session, Command::ConfirmRun);
    assert!(
        started
            .iter()
            .any(|e| matches!(e, E::Other(text) if text.starts_with("Start(")))
    );
    assert!(session.run().active());
    let before = session.environment().clone();
    for command in [
        Command::SelectEnvironment {
            interpreter: wrap1.clone(),
        },
        Command::SelectRobotCommand,
    ] {
        assert_eq!(
            cmd(&mut session, command),
            [E::Notify(Notice::EnvironmentLocked)]
        );
    }
    assert_eq!(session.environment(), &before);
    assert_eq!(session.state().environment, None);
}

#[test]
fn refreshing_keeps_probes_and_reports_what_was_found() {
    let fixture = Fixture::new();
    let [dot_venv, ..] = four_venvs(&fixture);
    let (mut session, _) = restored(&fixture, Config::default(), ProjectState::default(), None);
    discovered(&fixture, &mut session);
    probed(&mut session, &dot_venv, ready(Some("7.1.1")));
    venv(&fixture.home.join(".virtualenvs/wrap3"));
    assert_eq!(
        cmd(&mut session, Command::RefreshEnvironments),
        [E::Discover]
    );
    let effects = discovered(&fixture, &mut session);
    assert_eq!(
        effects[..2],
        [
            E::Probe(interpreters(&session)),
            E::Notify(Notice::EnvironmentsRefreshed { found: 5 })
        ]
    );
    assert_eq!(session.environments()[0].probe, ready(Some("7.1.1")));
    assert_eq!(session.environments()[4].probe, Probe::Pending);
    // Probes of interpreters no longer listed are ignored.
    assert!(
        probed(
            &mut session,
            &fixture.home.join("x/bin/python"),
            ready(None)
        )
        .is_empty()
    );
}

// ---- runs ----

#[tokio::test]
async fn a_run_in_an_environment_sees_its_virtual_env_and_scripts_first_on_path() {
    let fixture = Fixture::new();
    let root = fixture.project.join(".venv");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("pyvenv.cfg"), "").unwrap();
    let seen = fixture.home.join("seen");
    let interpreter = environments::interpreter(&root);
    common::program(
        &interpreter,
        &format!(
            "for arg; do [ \"$arg\" = --version ] && echo 'Robot Framework 7.5.1' && exit 251; done\n\
             echo \"$VIRTUAL_ENV\" > '{seen}'\necho \"${{FAKE_PATH-$PATH}}\" >> '{seen}'",
            seen = seen.display()
        ),
    );
    let config = Config {
        output_dir: fixture.home.join("out"),
        ..Config::default()
    };
    let (mut session, _) = restored(&fixture, config, ProjectState::default(), None);
    discovered(&fixture, &mut session);
    probed(&mut session, &interpreter, ready(Some("7.5.1")));
    assert_eq!(
        session.environment(),
        &picked(&interpreter, EnvReason::Project)
    );
    cmd(&mut session, Command::SelectAllMatching);
    cmd(&mut session, Command::ReviewSelection);
    let plan = session
        .apply(Command::ConfirmRun, Instant::now())
        .into_iter()
        .find_map(|effect| match effect {
            Effect::Start(plan) => Some(plan),
            _ => None,
        })
        .expect("a run starts");
    let (engine, mut events) = Engine::spawn();
    engine.execute(Effect::Start(plan));
    loop {
        match next(&mut events).await {
            CoreEvent::Finished { .. } => break,
            CoreEvent::StartFailed { error } => panic!("{error}"),
            _ => {}
        }
    }
    engine.shutdown().await;
    let seen = fs::read_to_string(seen).unwrap();
    let mut lines = seen.lines();
    assert_eq!(lines.next(), Some(&*root.to_string_lossy()));
    let path: Vec<_> = std::env::split_paths(lines.next().unwrap()).collect();
    let programs = if cfg!(windows) {
        vec![
            root.join("Scripts"),
            root.clone(),
            root.join("Library").join("bin"),
        ]
    } else {
        vec![root.join("bin")]
    };
    assert_eq!(path[..programs.len()], programs);
    if let Some(parent) = std::env::var_os("PATH") {
        assert_eq!(
            path[programs.len()..],
            std::env::split_paths(&parent).collect::<Vec<_>>()[..]
        );
    }
}
