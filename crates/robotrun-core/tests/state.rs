//! Per-project state (ADR 0002 D3): the state file, what `Session` remembers
//! and when it saves, and the engine's ordered atomic writes.
use robotrun_core::{
    config::Config,
    dirs::Dirs,
    engine::Engine,
    model::{Project, Suite, Test},
    protocol::{Command, CoreEvent, Effect, Notice},
    session::{Restore, Session},
    startup,
    state::{FrontendState, ProjectState, StateStore},
    tree::NodeKind,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn dirs(temp: &Path) -> Dirs {
    Dirs {
        home: temp.join("home"),
        config_home: temp.join("config"),
        state_home: temp.join("state"),
    }
}
fn tui_table(layout: &str) -> toml::Table {
    toml::Table::from_iter([("layout".to_owned(), toml::Value::from(layout))])
}
fn sample_state() -> ProjectState {
    ProjectState {
        version: 1,
        environment: Some(PathBuf::from("/p/.venv/bin/python")),
        results_reset: true,
        collapsed: vec!["dir:tests/api".into()],
        rerun_failed: 1,
        results_dir: None,
        overrides: Default::default(),
        frontends: BTreeMap::from([("tui".into(), tui_table("stacked"))]),
    }
}
/// Every file name in `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

// ---- the state file ----

#[test]
fn a_missing_state_file_is_the_default_without_a_warning() {
    let temp = tempfile::tempdir().unwrap();
    let store = StateStore::at(temp.path().join("absent").join("state.toml"));
    assert_eq!(store.load(), (ProjectState::default(), None));
}
#[test]
fn a_corrupt_or_unreadable_state_file_is_the_default_with_a_warning() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.toml");
    for text in ["collapsed = [", "collapsed = 3", "\u{0}\u{1}binary"] {
        std::fs::write(&path, text).unwrap();
        let (state, warning) = StateStore::at(path.clone()).load();
        assert_eq!(state, ProjectState::default(), "{text:?}");
        let warning = warning.unwrap_or_else(|| panic!("no warning for {text:?}"));
        assert!(
            warning.starts_with(&format!("{}: ", path.display())),
            "{warning}"
        );
    }
    // A directory where the file should be cannot be read.
    let directory = temp.path().join("dir.toml");
    std::fs::create_dir(&directory).unwrap();
    let (state, warning) = StateStore::at(directory.clone()).load();
    assert_eq!(state, ProjectState::default());
    assert!(
        warning
            .unwrap()
            .starts_with(&format!("{}: ", directory.display()))
    );
}
#[test]
fn unknown_state_keys_are_ignored() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("state.toml");
    std::fs::write(
        &path,
        "version = 9\nfuture = true\ncollapsed = [\"dir:a\"]\n[frontends.tui]\nlayout = \"detail\"\n",
    )
    .unwrap();
    let (state, warning) = StateStore::at(path).load();
    assert_eq!(warning, None);
    assert_eq!(state.version, 9);
    assert_eq!(state.collapsed, ["dir:a"]);
    assert_eq!(state.frontends["tui"], tui_table("detail"));
}
#[test]
fn save_creates_directories_writes_atomically_and_round_trips() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("state").join("robotrun").join("projects");
    let path = dir.join("project-0123abcd.toml");
    let state = sample_state();
    StateStore::save(&path, &state).unwrap();
    assert_eq!(StateStore::at(path.clone()).load(), (state.clone(), None));
    // A later save replaces the file; no temporary file is left behind.
    let mut next = state.clone();
    next.collapsed.clear();
    next.version = 0;
    StateStore::save(&path, &next).unwrap();
    assert_eq!(names(&dir), ["project-0123abcd.toml"]);
    let (loaded, warning) = StateStore::at(path.clone()).load();
    assert_eq!(warning, None);
    // `save` stamps the current format version.
    assert_eq!(loaded.version, 1);
    assert_eq!(loaded, ProjectState { version: 1, ..next });
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("version = 1\n"), "{text}");
}
#[test]
fn a_failed_save_leaves_no_temporary_file() {
    let temp = tempfile::tempdir().unwrap();
    // The target is a non-empty directory, so the final rename fails.
    let path = temp.path().join("state.toml");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("keep"), "").unwrap();
    let error = StateStore::save(&path, &sample_state()).unwrap_err();
    assert!(
        format!("{error:#}").starts_with(&format!("Cannot write {}: ", path.display())),
        "{error:#}"
    );
    assert_eq!(names(temp.path()), ["state.toml"]);
}
#[test]
fn state_file_names_are_stable() {
    let dirs = Dirs {
        home: PathBuf::from("/home/me"),
        config_home: PathBuf::from("/home/me/.config"),
        state_home: PathBuf::from("/state"),
    };
    // A root that does not exist is hashed as given; the FNV-1a digits never change.
    let store = StateStore::for_project(&dirs, Path::new("/nonexistent-robotrun/My Project"));
    assert_eq!(
        store.path(),
        Path::new("/state/robotrun/projects/My_Project-29dab994.toml")
    );
    assert_eq!(
        StateStore::for_project(&dirs, Path::new("/nonexistent-robotrun/My Project")),
        store
    );
    assert_ne!(
        StateStore::for_project(&dirs, Path::new("/nonexistent-robotrun/other/My Project")),
        store
    );
}

// ---- startup ----

fn project(root: &Path) -> Project {
    let path = root.join("sub/suite.robot");
    let names = ["Test 0", "Test 1"];
    Project {
        root: root.to_owned(),
        tests: (names.iter().enumerate())
            .map(|(i, name)| Test {
                id: format!("id{i}"),
                name: (*name).into(),
                suite_name: "Project.Suite".into(),
                path: path.clone(),
                ..Test::default()
            })
            .collect(),
        suites: vec![Suite {
            name: "Suite".into(),
            long_name: "Project.Suite".into(),
            path,
            tests: (0..names.len()).collect(),
        }],
        ..Project::default()
    }
}

#[test]
fn startup_restore_reads_the_project_state_and_notices_an_ignored_project_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(temp.path())
        .unwrap()
        .join("project");
    std::fs::create_dir(&root).unwrap();
    let dirs = dirs(&robotrun_core::dirs::canonicalize(temp.path()).unwrap());
    let project = project(&root);
    let store = StateStore::for_project(&dirs, &root);
    StateStore::save(store.path(), &sample_state()).unwrap();

    let restore = startup::restore(&project, &Config::default(), &dirs);
    assert_eq!(restore.state_path.as_deref(), Some(store.path()));
    assert_eq!(restore.state, sample_state());
    assert_eq!(restore.state_warning, None);
    assert!(restore.notices.is_empty());
    assert!(restore.discovery.is_some(), "auto_detect is on by default");

    let old = root.join("robotrun.toml");
    std::fs::write(&old, "robot = 'old'\n").unwrap();
    let restore = startup::restore(&project, &Config::default(), &dirs);
    assert_eq!(
        restore.notices,
        [Notice::ProjectConfigIgnored { path: old.clone() }]
    );
    // Not ignored when it is the file that was loaded (`--config robotrun.toml`).
    let config = Config {
        file: Some(robotrun_core::config::ConfigFile {
            path: old.clone(),
            text: String::new(),
        }),
        ..Config::default()
    };
    assert_eq!(startup::ignored_project_config(&root, &config), None);
    // A suite file opened directly looks in its directory.
    assert_eq!(
        startup::ignored_project_config(&root.join("sub/suite.robot"), &Config::default()),
        None
    );
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("sub/suite.robot"), "").unwrap();
    std::fs::write(root.join("sub/robotrun.toml"), "").unwrap();
    assert_eq!(
        startup::ignored_project_config(&root.join("sub/suite.robot"), &Config::default()),
        Some(Notice::ProjectConfigIgnored {
            path: root.join("sub/robotrun.toml")
        })
    );

    // Without auto-detection and search paths nothing is discovered; a corrupt
    // state file becomes a warning.
    std::fs::write(store.path(), "collapsed = [").unwrap();
    let mut config = Config::default();
    config.environments.auto_detect = false;
    let restore = startup::restore(&project, &config, &dirs);
    assert!(restore.discovery.is_none());
    assert_eq!(restore.state, ProjectState::default());
    assert!(restore.state_warning.is_some());
    config.environments.search_paths = vec!["/opt/venvs".into()];
    assert!(
        startup::restore(&project, &config, &dirs)
            .discovery
            .is_some()
    );
}

#[test]
fn without_a_known_home_the_project_state_is_neither_read_nor_saved() {
    let temp = tempfile::tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(temp.path())
        .unwrap()
        .join("project");
    std::fs::create_dir(&root).unwrap();
    let project = project(&root);
    // `HOME` unset and no account home: relative paths would be below the
    // current directory, where an untrusted checkout could plant a state file.
    let unknown = Dirs {
        home: PathBuf::new(),
        config_home: PathBuf::new(),
        state_home: PathBuf::new(),
    };
    let restore = startup::restore(&project, &Config::default(), &unknown);
    assert_eq!(restore.state_path, None, "nothing is saved");
    assert_eq!(restore.state, ProjectState::default());
    let warning = restore.state_warning.unwrap();
    assert!(
        warning.contains("no home directory is known")
            && warning.contains("the configuration file is not read"),
        "{warning}"
    );
    // An absolute `XDG_CONFIG_HOME` still finds the configuration file.
    let partial = Dirs {
        config_home: temp.path().join("config"),
        ..unknown
    };
    let warning = startup::restore(&project, &Config::default(), &partial)
        .state_warning
        .unwrap();
    assert!(!warning.contains("configuration file"), "{warning}");
}

// ---- Session ----

fn session() -> Session {
    Session::new(project(Path::new("/project")), Config::default(), true)
}
fn restored(state: ProjectState) -> (Session, Vec<Effect>) {
    let mut s = session();
    let effects = s.restore(
        Restore {
            state_path: Some(PathBuf::from("/state/project.toml")),
            state,
            ..Restore::default()
        },
        Instant::now(),
    );
    (s, effects)
}
fn group_keys(s: &Session) -> Vec<String> {
    (s.tree().nodes().iter())
        .filter(|node| node.kind != NodeKind::Test)
        .map(|node| node.key.clone())
        .collect()
}
/// The states of the `SaveState` effects, and the effects' kinds in order.
fn saves(effects: &[Effect]) -> Vec<ProjectState> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::SaveState { path, state } => {
                assert_eq!(path, Path::new("/state/project.toml"));
                Some((**state).clone())
            }
            _ => None,
        })
        .collect()
}
fn apply(s: &mut Session, command: Command) -> Vec<Effect> {
    s.apply(command, Instant::now())
}

#[test]
fn restore_reports_the_state_warning_and_startup_notices_in_order() {
    let mut s = session();
    let notice = Notice::ProjectConfigIgnored {
        path: PathBuf::from("/project/robotrun.toml"),
    };
    let effects = s.restore(
        Restore {
            state_path: Some(PathBuf::from("/state/project.toml")),
            state_warning: Some("bad file".into()),
            notices: vec![notice.clone()],
            ..Restore::default()
        },
        Instant::now(),
    );
    let notices: Vec<_> = effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Notify(notice) => Some(notice),
            _ => None,
        })
        .collect();
    assert_eq!(
        notices,
        [
            Notice::StateUnreadable {
                error: "bad file".into()
            },
            notice
        ]
    );
}
#[test]
fn restore_collapses_the_remembered_groups_that_still_exist() {
    let keys = group_keys(&session());
    assert_eq!(keys.len(), 2, "sub/ and the suite: {keys:?}");
    let state = ProjectState {
        collapsed: vec![keys[1].clone(), "dir:gone".into(), "id0".into()],
        ..ProjectState::default()
    };
    let (s, effects) = restored(state.clone());
    assert!(saves(&effects).is_empty(), "restoring saves nothing");
    assert!(s.tree().expanded().contains(&keys[0]));
    assert!(!s.tree().expanded().contains(&keys[1]));
    // The suite's tests are hidden; unknown keys are kept until the next save.
    assert_eq!(s.tree().visible().len(), 2);
    assert_eq!(s.state(), &state);
}
#[test]
fn expansion_changes_save_the_collapsed_groups() {
    let (mut s, _) = restored(ProjectState::default());
    let keys = group_keys(&s);
    let effects = apply(
        &mut s,
        Command::ToggleExpanded {
            key: keys[1].clone(),
        },
    );
    let saved = saves(&effects);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].collapsed, [keys[1].clone()]);
    assert_eq!(s.state().collapsed, [keys[1].clone()]);
    // An unchanged expansion saves nothing.
    let effects = apply(
        &mut s,
        Command::SetExpanded {
            key: keys[1].clone(),
            expanded: false,
        },
    );
    assert!(saves(&effects).is_empty());
    // Collapse all, then expand all: in tree order, then nothing.
    let effects = apply(&mut s, Command::CollapseAll);
    assert_eq!(saves(&effects)[0].collapsed, keys);
    assert!(matches!(effects[0], Effect::Notify(Notice::CollapsedAll)));
    let effects = apply(&mut s, Command::ExpandAll);
    assert_eq!(saves(&effects)[0].collapsed, Vec::<String>::new());
    assert!(
        apply(&mut s, Command::ExpandAll).len() == 1,
        "only the notice"
    );
}
#[test]
fn without_a_state_path_nothing_is_saved() {
    let mut s = session();
    let keys = group_keys(&s);
    let effects = apply(
        &mut s,
        Command::ToggleExpanded {
            key: keys[0].clone(),
        },
    );
    assert!(saves(&effects).is_empty());
    let effects = apply(
        &mut s,
        Command::SetFrontendState {
            frontend: "tui".into(),
            state: FrontendState(tui_table("split")),
        },
    );
    assert!(saves(&effects).is_empty());
    assert_eq!(s.state().frontends["tui"], tui_table("split"));
    assert!(matches!(apply(&mut s, Command::Quit)[..], [Effect::Exit]));
}
#[test]
fn set_frontend_state_saves_once_per_change() {
    let (mut s, _) = restored(sample_state());
    let set = |s: &mut Session, frontend: &str, layout: &str| {
        apply(
            s,
            Command::SetFrontendState {
                frontend: frontend.into(),
                state: FrontendState(tui_table(layout)),
            },
        )
    };
    // The same table as restored: nothing to save.
    assert!(set(&mut s, "tui", "stacked").is_empty());
    let saved = saves(&set(&mut s, "tui", "detail"));
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].frontends["tui"], tui_table("detail"));
    assert_eq!(saved[0].collapsed, sample_state().collapsed);
    let saved = saves(&set(&mut s, "gui", "detail"));
    assert_eq!(
        saved[0].frontends.keys().collect::<Vec<_>>(),
        ["gui", "tui"]
    );
    assert_eq!(s.state(), &saved[0]);
}
#[test]
fn quit_saves_the_state_before_exit() {
    let (mut s, _) = restored(sample_state());
    let effects = apply(&mut s, Command::Quit);
    assert_eq!(effects.len(), 2, "{effects:?}");
    assert_eq!(saves(&effects), [sample_state()]);
    assert!(matches!(effects[1], Effect::Exit));
}
#[test]
fn state_save_failures_are_reported() {
    let (mut s, _) = restored(ProjectState::default());
    let effects = s.handle(
        CoreEvent::StateSaved {
            result: Err("disk full".into()),
        },
        Instant::now(),
    );
    assert!(matches!(
        &effects[..],
        [Effect::Notify(Notice::StateSaveFailed { error })] if error == "disk full"
    ));
    let effects = s.handle(CoreEvent::StateSaved { result: Ok(()) }, Instant::now());
    assert!(effects.is_empty());
}

// ---- Engine ----

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn engine_saves_land_in_request_order() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("nested").join("state.toml");
    let (engine, mut events) = Engine::spawn();
    let count = 40;
    for index in 0..count {
        let state = ProjectState {
            collapsed: vec![format!("dir:{index}")],
            ..ProjectState::default()
        };
        engine.execute(Effect::SaveState {
            path: path.clone(),
            state: Box::new(state),
        });
    }
    for _ in 0..count {
        let event = tokio::time::timeout(Duration::from_secs(10), events.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(event, CoreEvent::StateSaved { result: Ok(()) }),
            "{event:?}"
        );
    }
    let (state, warning) = StateStore::at(path.clone()).load();
    assert_eq!(warning, None);
    assert_eq!(state.collapsed, [format!("dir:{}", count - 1)]);
    assert_eq!(names(path.parent().unwrap()), ["state.toml"]);
    // A failing save answers with its error.
    let blocked = temp.path().join("blocked");
    std::fs::create_dir_all(blocked.join("state.toml").join("inner")).unwrap();
    engine.execute(Effect::SaveState {
        path: blocked.join("state.toml"),
        state: Box::default(),
    });
    let event = tokio::time::timeout(Duration::from_secs(10), events.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(&event, CoreEvent::StateSaved { result: Err(error) } if error.starts_with("Cannot write")),
        "{event:?}"
    );
    engine.shutdown().await;
}
