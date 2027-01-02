//! Execution overrides (ADR 0003 D2) as the session plans them: layers,
//! precedence, the run layer's lifetime, validation and masking.
use robotrun_core::{
    config::Config,
    execution::{
        ExecutionPlan,
        results::{RunResults, Status, TestResult},
    },
    model::{Project, Suite, Test},
    overrides::{MASK, OverrideScope, Overrides},
    protocol::{Command, CoreEvent, Effect, Notice},
    robot_options,
    session::{Restore, Session},
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use tempfile::TempDir;

/// Tests `Smoke` (smoke), `Slow` (slow, api) and `Wip` (wip, api) of
/// `Project.Suite` in `sub/suite.robot`.
fn session() -> (TempDir, Session) {
    let directory = tempfile::tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(directory.path()).unwrap();
    let path = root.join("sub/suite.robot");
    let tests: Vec<Test> = [
        ("Smoke", &["smoke"][..]),
        ("Slow", &["slow", "api"][..]),
        ("Wip", &["WIP", "api"][..]),
    ]
    .iter()
    .enumerate()
    .map(|(i, (name, tags))| Test {
        id: format!("id{i}"),
        name: (*name).into(),
        suite_name: "Project.Suite".into(),
        path: path.clone(),
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        ..Test::default()
    })
    .collect();
    let project = Project {
        root: root.clone(),
        suites: vec![Suite {
            name: "Suite".into(),
            long_name: "Project.Suite".into(),
            path,
            tests: (0..tests.len()).collect(),
        }],
        tests,
        ..Project::default()
    };
    let config = Config {
        variables: vec!["ENV:file".into()],
        ..Config::default()
    };
    let mut s = Session::new(project, config, true);
    s.restore(
        Restore {
            state_path: Some(root.join("state.toml")),
            ..Restore::default()
        },
        Instant::now(),
    );
    (directory, s)
}

fn apply(s: &mut Session, command: Command) -> Vec<Effect> {
    s.apply(command, Instant::now())
}
fn notices(effects: &[Effect]) -> Vec<Notice> {
    (effects.iter())
        .filter_map(|effect| match effect {
            Effect::Notify(notice) => Some(notice.clone()),
            _ => None,
        })
        .collect()
}
fn saves(effects: &[Effect]) -> usize {
    (effects.iter())
        .filter(|effect| matches!(effect, Effect::SaveState { .. }))
        .count()
}
fn set(s: &mut Session, scope: OverrideScope, overrides: Overrides) -> Vec<Effect> {
    let overrides = Box::new(overrides);
    apply(s, Command::SetOverrides { scope, overrides })
}
/// Review the whole project and return its plan.
fn review(s: &mut Session) -> ExecutionPlan {
    apply(s, Command::ReviewProject);
    let review = s.review().expect("a review");
    review.plan.clone().expect("a runnable plan")
}
fn start(s: &mut Session) -> (ExecutionPlan, Vec<Effect>) {
    review(s);
    let effects = apply(s, Command::ConfirmRun);
    let plan = (effects.iter())
        .find_map(|effect| match effect {
            Effect::Start(plan) => Some((**plan).clone()),
            _ => None,
        })
        .expect("a started run");
    (plan, effects)
}
fn finish(s: &mut Session, failed: &[&str]) -> Vec<Effect> {
    let plan = s.run().last_plan.clone().unwrap();
    let tests = (plan.expected_tests.iter())
        .map(|(long_name, _)| TestResult {
            name: long_name.rsplit('.').next().unwrap().into(),
            long_name: long_name.clone(),
            source: None,
            line: None,
            status: if failed.iter().any(|name| long_name.ends_with(name)) {
                Status::Fail
            } else {
                Status::Pass
            },
            message: String::new(),
            start: None,
            elapsed: None,
        })
        .collect();
    s.handle(
        CoreEvent::Finished {
            code: Some(0),
            cancelled: false,
            elapsed: Duration::ZERO,
            results: Ok(RunResults {
                tests,
                ..Default::default()
            }),
        },
        Instant::now(),
    )
}
fn names(plan: &ExecutionPlan) -> Vec<&str> {
    (plan.expected_tests.iter())
        .map(|(name, _)| name.rsplit('.').next().unwrap())
        .collect()
}
fn option_values<'a>(plan: &'a ExecutionPlan, option: &str) -> Vec<&'a str> {
    (plan.args.windows(2))
        .filter(|pair| pair[0] == option)
        .map(|pair| pair[1].as_str())
        .collect()
}
fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    (pairs.iter())
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

#[test]
fn without_overrides_a_plan_is_as_before() {
    let (_directory, mut s) = session();
    let plan = review(&mut s);
    assert_eq!(names(&plan), ["Smoke", "Slow", "Wip"]);
    assert!(plan.env.is_empty());
    assert_eq!(option_values(&plan, "--variable"), ["ENV:file"]);
    assert!(option_values(&plan, "--listener").is_empty());
}

#[test]
fn persistent_and_run_layers_merge_in_precedence_order() {
    let (directory, mut s) = session();
    let persistent = Overrides {
        env: env(&[("BASE_URL", "http://persistent"), ("API_TOKEN", "s3cret")]),
        variables: env(&[("ENV", "persistent")]).into_iter().collect(),
        loglevel: Some("DEBUG".into()),
        pythonpath: vec!["libs".into()],
        exclude: vec!["wip".into()],
        ..Overrides::default()
    };
    let effects = set(&mut s, OverrideScope::Persistent, persistent.clone());
    assert_eq!(saves(&effects), 1, "the persistent layer is saved");
    assert_eq!(
        notices(&effects),
        [Notice::OverridesSet {
            scope: OverrideScope::Persistent
        }]
    );
    assert_eq!(s.state().overrides, persistent);
    let run = Overrides {
        env: env(&[("BASE_URL", "http://run")]),
        unset_env: ["HTTP_PROXY".to_string()].into(),
        variables: env(&[("ENV", "run")]).into_iter().collect(),
        listeners: vec!["Listener.py:arg".into()],
        ..Overrides::default()
    };
    assert_eq!(
        saves(&set(&mut s, OverrideScope::Run, run.clone())),
        0,
        "never saved"
    );
    let plan = review(&mut s);
    assert_eq!(
        names(&plan),
        ["Smoke", "Slow"],
        "exclude wip, case-insensitively"
    );
    // Robot takes the last value of a variable: the run layer's.
    assert_eq!(
        option_values(&plan, "--variable"),
        ["ENV:file", "ENV:persistent", "ENV:run"]
    );
    assert_eq!(option_values(&plan, "--loglevel"), ["DEBUG"]);
    assert_eq!(option_values(&plan, "--listener"), ["Listener.py:arg"]);
    let libs = robotrun_core::dirs::canonicalize(directory.path())
        .unwrap()
        .join("libs");
    assert_eq!(
        option_values(&plan, "--pythonpath"),
        [libs.to_str().unwrap()]
    );
    assert!(
        !plan.args.iter().any(|arg| arg == "--exclude"),
        "applied by the planner"
    );
    assert_eq!(
        plan.env,
        [
            ("API_TOKEN".to_string(), Some("s3cret".to_string())),
            ("BASE_URL".to_string(), Some("http://run".to_string())),
            ("HTTP_PROXY".to_string(), None),
        ]
    );
    let rows = s.override_settings();
    let variables = rows.iter().find(|row| row.key == "variables").unwrap();
    assert_eq!(variables.effective, ["ENV:run"]);
}

#[test]
fn the_run_layer_goes_to_the_next_run_and_its_reruns_only() {
    let (_directory, mut s) = session();
    apply(&mut s, Command::SetRerunFailed { attempts: 1 });
    let run = Overrides {
        env: env(&[("BASE_URL", "http://run")]),
        include: vec!["api".into()],
        ..Overrides::default()
    };
    set(&mut s, OverrideScope::Run, run.clone());
    let (plan, effects) = start(&mut s);
    assert_eq!(names(&plan), ["Slow", "Wip"], "include api");
    assert!(notices(&effects).contains(&Notice::RunOverridesApplied { count: 2 }));
    assert!(
        s.overrides(OverrideScope::Run).is_empty(),
        "taken by the run"
    );
    assert_eq!(s.active_run_overrides(), &run);
    // Its automatic rerun keeps them.
    let effects = finish(&mut s, &["Wip"]);
    let rerun = (effects.iter())
        .find_map(|effect| match effect {
            Effect::Start(plan) => Some(plan.clone()),
            _ => None,
        })
        .expect("a rerun");
    assert_eq!(names(&rerun), ["Wip"]);
    assert_eq!(
        rerun.env,
        [("BASE_URL".to_string(), Some("http://run".to_string()))]
    );
    // The merge, then the next run: no run overrides any more.
    finish(&mut s, &[]);
    finish(&mut s, &[]);
    assert!(!s.run().active());
    let (plan, effects) = start(&mut s);
    assert_eq!(names(&plan), ["Smoke", "Slow", "Wip"]);
    assert!(plan.env.is_empty());
    assert!(
        !notices(&effects)
            .iter()
            .any(|n| matches!(n, Notice::RunOverridesApplied { .. }))
    );
}

#[test]
fn an_open_review_follows_the_overrides() {
    let (_directory, mut s) = session();
    assert_eq!(names(&review(&mut s)), ["Smoke", "Slow", "Wip"]);
    let only_smoke = Overrides {
        include: vec!["smoke".into()],
        ..Overrides::default()
    };
    set(&mut s, OverrideScope::Run, only_smoke);
    let plan = s.review().unwrap().plan.clone().unwrap();
    assert_eq!(names(&plan), ["Smoke"]);
    let effects = apply(&mut s, Command::ResetOverrides { scope: None });
    assert_eq!(notices(&effects), [Notice::OverridesReset { scope: None }]);
    let plan = s.review().unwrap().plan.clone().unwrap();
    assert_eq!(names(&plan), ["Smoke", "Slow", "Wip"]);
    // Nothing to reset: nothing happens.
    assert!(apply(&mut s, Command::ResetOverrides { scope: None }).is_empty());
}

#[test]
fn tags_that_leave_no_test_block_the_run_with_a_reason() {
    let (_directory, mut s) = session();
    set(
        &mut s,
        OverrideScope::Run,
        Overrides {
            include: vec!["nothing-has-this".into()],
            ..Overrides::default()
        },
    );
    apply(&mut s, Command::ReviewProject);
    let review = s.review().unwrap();
    let error = format!("{:?}", review.plan.as_ref().unwrap_err());
    assert!(error.contains("include/exclude"), "{error}");
}

#[test]
fn invalid_overrides_change_nothing() {
    let (_directory, mut s) = session();
    let bad = Overrides {
        unset_env: ["ROBOT_OPTIONS".to_string()].into(),
        ..Overrides::default()
    };
    let effects = set(&mut s, OverrideScope::Persistent, bad);
    assert_eq!(saves(&effects), 0);
    assert!(matches!(
        notices(&effects).as_slice(),
        [Notice::OverridesInvalid { error }] if error.contains("ROBOT_OPTIONS")
    ));
    assert!(s.state().overrides.is_empty());
    let listener_in_extra = Overrides {
        extra_args: vec!["--listener".into(), "x".into()],
        ..Overrides::default()
    };
    let effects = set(&mut s, OverrideScope::Run, listener_in_extra);
    assert!(matches!(
        notices(&effects).as_slice(),
        [Notice::OverridesInvalid { .. }]
    ));
}

fn options(pairs: &[(&str, &[&str])]) -> Overrides {
    let mut layer = Overrides::default();
    for (key, values) in pairs {
        let option = robot_options::by_key(key).unwrap();
        layer.set_values(option, values.iter().map(|v| v.to_string()).collect());
    }
    layer
}

#[test]
fn any_robot_option_reaches_the_command() {
    let (_directory, mut s) = session();
    let every = options(&[
        ("dryrun", &["on"]),
        ("exitonfailure", &["on"]),
        ("consolewidth", &["100"]),
        ("tagdoc", &["smoke:Fast ones"]),
    ]);
    let next = options(&[
        ("dryrun", &["off"]),
        ("consolewidth", &["120"]),
        ("tagdoc", &["api:The API"]),
    ]);
    assert_eq!(saves(&set(&mut s, OverrideScope::Persistent, every)), 1);
    set(&mut s, OverrideScope::Run, next);
    let plan = review(&mut s);
    let has = |flag: &str| plan.args.iter().any(|arg| arg == flag);
    assert!(
        has("--exitonfailure") && !has("--dryrun"),
        "{:?}",
        plan.args
    );
    // The next run's single value wins; its lists add up.
    assert_eq!(option_values(&plan, "--consolewidth").last(), Some(&"120"));
    assert_eq!(
        option_values(&plan, "--tagdoc"),
        ["smoke:Fast ones", "api:The API"]
    );
    let rows = s.override_settings();
    let dryrun = rows.iter().find(|row| row.key == "dryrun").unwrap();
    assert_eq!(
        (&dryrun.persistent[..], &dryrun.run[..]),
        (&["on".into()][..], &["off".into()][..])
    );
    assert_eq!(dryrun.effective, ["off"]);
}

#[test]
fn values_that_would_break_the_plan_or_the_results_are_refused() {
    let (_directory, mut s) = session();
    for (key, value) in [
        ("console", "MyConsole.py"),
        ("consolewidth", "wide"),
        ("randomize", "sometimes"),
        ("maxerrorlines", "3"),
        ("xunit", "output.xml"),
        ("xunit", "LOG.HTML"),
        ("debugfile", "../sub/suite.robot"),
        ("debugfile", "robotrun-run"),
        ("dryrun", "maybe"),
    ] {
        let effects = set(&mut s, OverrideScope::Run, options(&[(key, &[value])]));
        assert!(
            matches!(
                notices(&effects).as_slice(),
                [Notice::OverridesInvalid { .. }]
            ),
            "{key}={value}: {effects:?}"
        );
    }
    // What RobotRun manages cannot come from an edited state file either.
    for key in ["prerunmodifier", "outputdir", "test", "no-such-option"] {
        let layer = Overrides {
            options: BTreeMap::from([(key.into(), vec!["x".into()])]),
            ..Overrides::default()
        };
        let effects = set(&mut s, OverrideScope::Run, layer);
        assert!(
            matches!(
                notices(&effects).as_slice(),
                [Notice::OverridesInvalid { .. }]
            ),
            "{key}: {effects:?}"
        );
    }
    assert!(s.overrides(OverrideScope::Run).is_empty());
}

#[test]
fn resets_clear_one_layer_or_both() {
    let (_directory, mut s) = session();
    let layer = Overrides {
        env: env(&[("A", "1")]),
        ..Overrides::default()
    };
    set(&mut s, OverrideScope::Persistent, layer.clone());
    set(&mut s, OverrideScope::Run, layer.clone());
    let effects = apply(
        &mut s,
        Command::ResetOverrides {
            scope: Some(OverrideScope::Run),
        },
    );
    assert_eq!(saves(&effects), 0);
    assert!(s.overrides(OverrideScope::Run).is_empty());
    assert_eq!(s.overrides(OverrideScope::Persistent), &layer);
    let effects = apply(
        &mut s,
        Command::ResetOverrides {
            scope: Some(OverrideScope::Persistent),
        },
    );
    assert_eq!(saves(&effects), 1);
    assert!(s.state().overrides.is_empty());
}

#[test]
fn secrets_are_masked_in_the_command_preview_and_the_settings() {
    let (_directory, mut s) = session();
    set(
        &mut s,
        OverrideScope::Run,
        Overrides {
            variables: env(&[("API_TOKEN", "s3cret"), ("USER", "me")])
                .into_iter()
                .collect(),
            ..Overrides::default()
        },
    );
    let plan = review(&mut s);
    assert!(
        plan.args.contains(&"API_TOKEN:s3cret".to_string()),
        "the child gets it"
    );
    let shown = plan.command_display();
    assert!(!shown.contains("s3cret"), "{shown}");
    assert!(shown.contains(&format!("API_TOKEN:{MASK}")), "{shown}");
    assert!(shown.contains("USER:me"), "{shown}");
    let rows = s.override_settings();
    let variables = rows.iter().find(|row| row.key == "variables").unwrap();
    assert!(variables.run.iter().all(|value| !value.contains("s3cret")));
}

#[test]
fn the_environment_view_shows_overrides_over_the_inherited_values() {
    let (_directory, mut s) = session();
    set(
        &mut s,
        OverrideScope::Persistent,
        Overrides {
            env: env(&[("ROBOTRUN_TEST_ONLY", "persistent")]),
            unset_env: ["HOME".to_string()].into(),
            ..Overrides::default()
        },
    );
    let view = s.run_environment_view();
    let entry = |name: &str| view.iter().find(|entry| entry.name == name).cloned();
    let added = entry("ROBOTRUN_TEST_ONLY").unwrap();
    assert_eq!(added.value.as_deref(), Some("persistent"));
    assert_eq!(added.inherited, None);
    if std::env::var_os("HOME").is_some() {
        let home = entry("HOME").unwrap();
        assert_eq!(home.value, None);
        assert!(home.inherited.is_some());
    }
    assert!(entry("PATH").is_some(), "inherited variables are listed");
}

#[cfg(unix)]
#[test]
fn the_state_file_is_private_to_its_owner() {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.toml");
    let mut state = robotrun_core::state::ProjectState::default();
    state
        .overrides
        .env
        .insert("API_TOKEN".into(), "s3cret".into());
    robotrun_core::state::StateStore::save(&path, &state).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}
