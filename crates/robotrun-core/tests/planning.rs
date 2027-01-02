use robotrun_core::{
    config::Config,
    execution::planner::{
        ExecutionPlan, PlanKind, Scope, escape_selector, plan, validate_extra_args,
    },
    filter::Filter,
    model::{Project, Test},
};
use std::collections::HashSet;

fn fixture(names: &[(&str, &str, &[&str])]) -> (tempfile::TempDir, Project) {
    let directory = tempfile::tempdir().unwrap();
    let project = Project {
        root: robotrun_core::dirs::canonicalize(directory.path()).unwrap(),
        tests: names
            .iter()
            .enumerate()
            .map(|(i, (suite, name, tags))| Test {
                id: format!("test:{i}"),
                name: (*name).into(),
                suite_name: (*suite).into(),
                path: directory.path().join(format!("suite{i}.robot")),
                start_line: 2,
                tags: tags.iter().map(|t| (*t).into()).collect(),
                ..Test::default()
            })
            .collect(),
        ..Project::default()
    };
    (directory, project)
}

#[test]
fn resolves_each_scope_without_zero_test_fallback() {
    let (_dir, project) = fixture(&[
        ("Root.A", "Same", &["smoke"]),
        ("Root.B", "Same", &["slow"]),
        ("Root.B", "Other", &["smoke"]),
    ]);
    let filter = Filter {
        expression: "smoke".into(),
        ..Filter::default()
    }
    .compile()
    .unwrap();
    let selected = HashSet::from(["test:0".into(), "test:1".into()]);
    for (scope, ids) in [
        (Scope::Selected, vec!["test:0", "test:1"]),
        (Scope::Matching, vec!["test:0", "test:2"]),
        (Scope::SelectedMatching, vec!["test:0"]),
        (Scope::Project, vec!["test:0", "test:1", "test:2"]),
    ] {
        let plan = plan(&project, &Config::default(), &selected, &filter, scope).unwrap();
        assert_eq!(plan.test_ids, ids);
        assert_eq!(plan.args.last().unwrap(), project.root.to_str().unwrap());
        assert_eq!(
            plan.args.iter().filter(|a| a.as_str() == "--test").count(),
            ids.len()
        );
    }
    let filter = Filter {
        expression: "absent".into(),
        ..Filter::default()
    }
    .compile()
    .unwrap();
    assert!(
        plan(
            &project,
            &Config::default(),
            &selected,
            &filter,
            Scope::Matching
        )
        .is_err()
    );
    assert!(
        plan(
            &project,
            &Config::default(),
            &HashSet::new(),
            &filter,
            Scope::Selected
        )
        .is_err()
    );
}

#[test]
fn refuses_normalized_and_short_full_name_collisions() {
    for names in [
        vec![
            ("Root.A", "Same Test", &[][..]),
            ("Root.A", "same_test", &[][..]),
        ],
        vec![
            ("Root.A", "Same", &[][..]),
            ("Root.B", "Root.A.Same", &[][..]),
        ],
    ] {
        let (_dir, project) = fixture(&names);
        assert!(
            plan(
                &project,
                &Config::default(),
                &HashSet::from(["test:0".into()]),
                &Filter::default().compile().unwrap(),
                Scope::Selected
            )
            .is_err()
        );
    }
}

#[test]
fn literal_wildcards_spaces_and_python_are_separate_arguments() {
    assert_eq!(escape_selector("Root.a*[b]?"), "Root.a[*][[]b[]][?]");
    let (_dir, project) = fixture(&[("Root.With Spaces", "a*[b]?", &[])]);
    let config = Config {
        python: Some("/path with spaces/python".into()),
        output_dir: "results with spaces".into(),
        variables: vec!["ARG:hello world".into()],
        python_paths: vec!["custom modules".into()],
        ..Config::default()
    };
    let plan = plan(
        &project,
        &config,
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    )
    .unwrap();
    assert_eq!(plan.program, "/path with spaces/python");
    assert_eq!(&plan.args[..2], &["-m", "robot"]);
    assert!(
        plan.args
            .contains(&"Root.With Spaces.a[*][[]b[]][?]".into())
    );
    assert!(
        plan.output_dir
            .to_str()
            .unwrap()
            .contains("results with spaces")
    );
    assert!(
        plan.command_display()
            .contains("'/path with spaces/python'")
    );
}

#[test]
fn test_plans_are_runs_without_a_virtual_environment() {
    let (_dir, project) = fixture(&[("Root", "One", &[])]);
    let plan = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    )
    .unwrap();
    assert_eq!(plan.kind, PlanKind::Run);
    assert_eq!(PlanKind::default(), PlanKind::Run);
    assert_eq!(plan.virtual_env, None);
}

#[test]
fn additional_args_cannot_override_selection_or_artifacts() {
    for args in [
        vec!["--test", "hidden"],
        vec!["-tbad"],
        vec!["--tes=x"],
        vec!["--include", "smoke"],
        vec!["--argumentfile", "args"],
        vec!["--name", "Other"],
        vec!["--prerunmodifier", "Danger"],
        vec!["--outputdir", "elsewhere"],
        vec!["unexpected.robot"],
        vec!["--loglevel"],
    ] {
        assert!(
            validate_extra_args(&args.into_iter().map(str::to_owned).collect::<Vec<_>>()).is_err()
        );
    }
    assert!(
        validate_extra_args(&[
            "--loglevel".into(),
            "DEBUG".into(),
            "--consolecolors=off".into(),
            "--splitlog".into()
        ])
        .is_ok()
    );
}

#[test]
fn dynamic_tags_cannot_decide_boolean_execution_scopes() {
    let (_dir, mut project) = fixture(&[("Root.A", "One", &["${DYNAMIC}"])]);
    project.tests[0].dynamic_metadata = true;
    let filter = Filter {
        expression: "smoke".into(),
        ..Filter::default()
    }
    .compile()
    .unwrap();
    assert!(
        plan(
            &project,
            &Config::default(),
            &HashSet::new(),
            &filter,
            Scope::Matching
        )
        .is_err()
    );
    assert!(
        plan(
            &project,
            &Config::default(),
            &HashSet::from(["test:0".into()]),
            &filter,
            Scope::Selected
        )
        .is_ok()
    );
}

#[test]
fn run_directories_are_unique_and_stale_selection_is_rejected() {
    let (_dir, project) = fixture(&[("Root.A", "One", &[])]);
    let filter = Filter::default().compile().unwrap();
    let first = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &filter,
        Scope::Project,
    )
    .unwrap();
    let second = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &filter,
        Scope::Project,
    )
    .unwrap();
    assert_ne!(first.output_dir, second.output_dir);
    assert!(
        plan(
            &project,
            &Config::default(),
            &HashSet::from(["gone".into()]),
            &filter,
            Scope::Selected
        )
        .is_err()
    );
}

fn select(project: &Project, ids: &[&str]) -> anyhow::Result<ExecutionPlan> {
    plan(
        project,
        &Config::default(),
        &ids.iter().map(|id| (*id).into()).collect(),
        &Filter::default().compile().unwrap(),
        Scope::Selected,
    )
}
fn tests_named(plan: &ExecutionPlan) -> Vec<&str> {
    (plan.args.windows(2))
        .filter(|pair| pair[0] == "--test")
        .map(|pair| pair[1].as_str())
        .collect()
}

#[test]
fn an_ambiguous_name_is_refused_only_when_it_would_run_an_unselected_test() {
    let (_directory, mut project) = fixture(&[
        ("Root.A", "Straße", &[]),
        ("Root.A", "STRASSE", &[]),
        ("Root.A", "Ordinary", &[]),
    ]);
    let file = project.tests[0].path.clone();
    for test in &mut project.tests {
        test.path = file.clone();
    }
    // Alone, either twin would bring in the other.
    for twin in ["test:0", "test:1"] {
        let error = select(&project, &[twin, "test:2"]).unwrap_err();
        assert!(error.to_string().contains("Ambiguous"), "{error}");
    }
    // The test beside them, both together and the whole project all run.
    let ordinary = select(&project, &["test:2"]).unwrap();
    assert_eq!(tests_named(&ordinary), ["Root.A.Ordinary"]);
    assert_eq!(
        select(&project, &["test:0", "test:1"])
            .unwrap()
            .test_ids
            .len(),
        2
    );
    project.exact_files.insert(file);
    let whole = select(&project, &["test:0", "test:1", "test:2"]).unwrap();
    assert!(tests_named(&whole).is_empty());
}

#[test]
fn names_robot_resolves_are_selected_as_written_and_block_nothing() {
    let (_directory, project) = fixture(&[
        ("Root.A", "Ordinary", &[]),
        ("Root.A", "Price ${1+1}", &[]),
        ("Root.A", r"C:\\temp", &[]),
    ]);
    let named = |id| {
        let plan = select(&project, &[id]).unwrap();
        tests_named(&plan)[0].to_owned()
    };
    assert_eq!(named("test:0"), "Root.A.Ordinary");
    assert_eq!(named("test:1"), "Root.A.Price ${1+1}");
    assert_eq!(named("test:2"), r"Root.A.C:\\temp");
}

#[test]
fn fresh_reruns_preserve_selection_and_artifacts() {
    let (_directory, project) = fixture(&[("Root.A", "One", &[])]);
    let first = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    )
    .unwrap();
    let second = first.fresh_run().unwrap();
    assert_ne!(first.output_dir, second.output_dir);
    assert_eq!(first.test_ids, second.test_ids);
    assert_eq!(first.scope, second.scope);
    assert!(
        second
            .args
            .contains(&second.output_dir.to_str().unwrap().to_owned())
    );
    assert!(
        !second
            .args
            .contains(&first.output_dir.to_str().unwrap().to_owned())
    );
}

#[test]
#[cfg(target_os = "linux")]
fn omitted_case_alias_cannot_bypass_parseinclude() {
    let (_directory, mut project) = fixture(&[("Root.Suite", "One", &[])]);
    project.tests[0].path = project.root.join("Suite.robot");
    std::fs::write(
        &project.tests[0].path,
        "*** Test Cases ***\nOne\n    No Operation\n",
    )
    .unwrap();
    std::fs::write(
        project.root.join("suite.robot"),
        "*** Test Cases ***\nOne\n    Fail    Hidden\n",
    )
    .unwrap();
    let error = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    )
    .unwrap_err();
    assert!(error.to_string().contains("undiscovered file"));
}

#[test]
fn native_selection_handles_literal_pattern_characters_in_paths() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project [literal] with spaces");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("suite [one].robot"),
        "*** Test Cases ***\nLiteral * [?]\n    No Operation\nOther\n    Fail    Must never run\n",
    )
    .unwrap();
    std::fs::write(root.join(".gitignore"), "ignored.robot\n").unwrap();
    std::fs::write(
        root.join("ignored.robot"),
        "*** Test Cases ***\nLiteral * [?]\n    Fail    Hidden\n",
    )
    .unwrap();
    let project = robotrun_core::discovery::discover(&root, true).unwrap();
    let selected = project
        .tests
        .iter()
        .filter(|test| test.name.starts_with("Literal"))
        .map(|test| test.id.clone())
        .collect();
    let config = Config {
        python: Some(python),
        output_dir: temp.path().join("results"),
        ..Config::default()
    };
    let plan = plan(
        &project,
        &config,
        &selected,
        &Filter::default().compile().unwrap(),
        Scope::Selected,
    )
    .unwrap();
    let output = std::process::Command::new(&plan.program)
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .env_remove("ROBOT_OPTIONS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let results =
        robotrun_core::execution::results::parse_file(&plan.output_dir.join("output.xml")).unwrap();
    assert_eq!(results.total(), 1);
    assert_eq!(results.tests[0].name, "Literal * [?]");
}

#[test]
fn large_selections_use_native_argument_files_and_fresh_reruns() {
    let (_directory, mut project) = fixture(&[("Root.Suite", "One", &[])]);
    let prototype = project.tests[0].clone();
    project.tests = (0..1500)
        .map(|i| Test {
            id: format!("test:{i}"),
            name: format!("Test {i:04} with a sufficiently long name for argument limits"),
            ..prototype.clone()
        })
        .collect();
    let plan = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    )
    .unwrap();
    assert!(plan.args.iter().map(|arg| arg.len() + 1).sum::<usize>() < 48 * 1024);
    let (path, content) = plan.selection_file.as_ref().unwrap();
    assert_eq!(
        content
            .lines()
            .filter(|line| line.starts_with("--test="))
            .count(),
        1500
    );
    assert!(plan.args.contains(&path.to_str().unwrap().to_owned()));
    let rerun = plan.fresh_run().unwrap();
    let (next_path, next_content) = rerun.selection_file.as_ref().unwrap();
    assert_ne!(path, next_path);
    assert_eq!(content, next_content);
    assert!(rerun.args.contains(&next_path.to_str().unwrap().to_owned()));
    assert!(!rerun.args.contains(&path.to_str().unwrap().to_owned()));
}

#[test]
fn native_argument_file_selects_exact_large_project() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let suite = directory.path().join("suite with spaces.robot");
    let mut source = String::from("*** Test Cases ***\n");
    for i in 0..1000 {
        source.push_str(&format!(
            "Test {i:04} with a sufficiently long name * [?]\n    No Operation\n"
        ));
    }
    std::fs::write(&suite, source).unwrap();
    let project = robotrun_core::discovery::discover(&suite, true).unwrap();
    let config = Config {
        python: Some(python),
        output_dir: directory.path().join("output"),
        ..Config::default()
    };
    // A complete suite needs no selectors, so leave one test out.
    let selected = project.tests[1..]
        .iter()
        .map(|test| test.id.clone())
        .collect();
    let plan = plan(
        &project,
        &config,
        &selected,
        &Filter::default().compile().unwrap(),
        Scope::Selected,
    )
    .unwrap();
    let (path, content) = plan
        .selection_file
        .as_ref()
        .expect("large selection should use native argument file");
    std::fs::create_dir_all(&plan.output_dir).unwrap();
    std::fs::write(path, content).unwrap();
    let output = std::process::Command::new(&plan.program)
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .env_remove("ROBOT_OPTIONS")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let results =
        robotrun_core::execution::results::parse_file(&plan.output_dir.join("output.xml")).unwrap();
    assert_eq!(results.total(), 999);
    assert_eq!(results.passed(), 999);
}

#[test]
fn custom_console_modules_cannot_change_selection() {
    assert!(
        validate_extra_args(&["--console".into(), "my_python_module.CustomConsole".into()])
            .is_err()
    );
    assert!(validate_extra_args(&["--console=my_python_module.CustomConsole".into()]).is_err());
    for console in ["verbose", "dotted", "quiet", "none"] {
        assert!(validate_extra_args(&[format!("--console={console}")]).is_ok());
    }
}

#[test]
fn discovery_and_confirmation_snapshots_detect_source_changes() {
    let directory = tempfile::tempdir().unwrap();
    let suite = directory.path().join("suite.robot");
    std::fs::write(&suite, "*** Test Cases ***\nOne\n    No Operation\n").unwrap();
    let project = robotrun_core::discovery::discover(directory.path(), true).unwrap();
    let filter = Filter::default().compile().unwrap();
    std::fs::write(
        &suite,
        "*** Test Cases ***\nOne\n    Fail    Changed after discovery\n",
    )
    .unwrap();
    let error = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &filter,
        Scope::Project,
    )
    .unwrap_err();
    assert!(error.to_string().contains("changed since discovery"));
    let project = robotrun_core::discovery::discover(directory.path(), true).unwrap();
    let plan = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &filter,
        Scope::Project,
    )
    .unwrap();
    std::fs::write(
        directory.path().join("__init__.robot"),
        "*** Settings ***\nName    Changed Root\n",
    )
    .unwrap();
    let error = robotrun_core::execution::planner::validate_plan(&plan).unwrap_err();
    assert!(error.to_string().contains("changed since discovery"));
}

#[test]
fn generated_output_directories_do_not_invalidate_source_snapshot() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("suite.robot"),
        "*** Test Cases ***\nOne\n    No Operation\n",
    )
    .unwrap();
    let project = robotrun_core::discovery::discover(directory.path(), true).unwrap();
    let filter = Filter::default().compile().unwrap();
    let plan = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &filter,
        Scope::Project,
    )
    .unwrap();
    std::fs::create_dir_all(&plan.output_dir).unwrap();
    std::fs::write(
        plan.output_dir.join("output.xml"),
        "Generated Robot artifacts",
    )
    .unwrap();
    robotrun_core::execution::planner::validate_plan(&plan).unwrap();
    robotrun_core::execution::planner::validate_plan(&plan.fresh_run().unwrap()).unwrap();
}

#[test]
fn robot_starts_where_the_suites_are_under_the_long_name_it_has_at_the_root() {
    let (_dir, mut project) = fixture(&[("Root.Tests.Suite0", "One", &[])]);
    let filter = Filter::default().compile().unwrap();
    let run = |project: &Project| {
        plan(
            project,
            &Config::default(),
            &HashSet::new(),
            &filter,
            Scope::Project,
        )
        .unwrap()
        .args
    };
    let args = run(&project);
    assert_eq!(
        args[args.len() - 2..],
        ["--", project.root.to_str().unwrap()]
    );
    assert!(!args.contains(&"--name".to_owned()));

    let tests = project.root.join("tests");
    project.robot_root = Some((tests.clone(), "Root.Tests".into()));
    let args = run(&project);
    assert_eq!(
        args[args.len() - 4..],
        ["--name", "Root.Tests", "--", tests.to_str().unwrap()]
    );
    // Selection still uses the full names discovery gave the tests.
    assert!(args.contains(&"Root.Tests.Suite0.One".to_owned()));
}

/// A project on disk, each file a path under the root and its test names.
fn on_disk(files: &[(&str, &[&str])]) -> (tempfile::TempDir, Project) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("root");
    for (path, tests) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut source = "*** Test Cases ***\n".to_owned();
        for test in *tests {
            source.push_str(&format!("{test}\n    No Operation\n"));
        }
        std::fs::write(path, source).unwrap();
    }
    let project = robotrun_core::discovery::discover(&root, true).unwrap();
    (directory, project)
}

/// Plan every test but those named, then return the `--test` patterns. With
/// `ROBOTRUN_TEST_PYTHON`, also check that Robot runs exactly the selection.
fn patterns_without(directory: &tempfile::TempDir, project: &Project, out: &[&str]) -> Vec<String> {
    let python = std::env::var("ROBOTRUN_TEST_PYTHON").ok();
    let full_name = |test: &Test| format!("{}.{}", test.suite_name, test.name);
    for name in out {
        assert!(project.tests.iter().any(|test| full_name(test) == *name));
    }
    let selected = project
        .tests
        .iter()
        .filter(|test| !out.contains(&full_name(test).as_str()))
        .map(|test| test.id.clone())
        .collect();
    let config = Config {
        python: python.clone(),
        output_dir: directory.path().join("results"),
        ..Config::default()
    };
    let plan = plan(
        project,
        &config,
        &selected,
        &Filter::default().compile().unwrap(),
        Scope::Selected,
    )
    .unwrap();
    assert!(plan.selection_file.is_none());
    if python.is_some() {
        let output = std::process::Command::new(&plan.program)
            .args(&plan.args)
            .current_dir(&plan.cwd)
            .env_remove("ROBOT_OPTIONS")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let results =
            robotrun_core::execution::results::parse_file(&plan.output_dir.join("output.xml"))
                .unwrap();
        let mut ran: Vec<_> = results
            .tests
            .iter()
            .map(|test| test.long_name.clone())
            .collect();
        let mut planned: Vec<_> = plan
            .expected_tests
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        ran.sort();
        planned.sort();
        assert_eq!(ran, planned);
    }
    plan.args
        .windows(2)
        .filter(|pair| pair[0] == "--test")
        .map(|pair| pair[1].clone())
        .collect()
}

#[test]
fn complete_files_need_no_test_selectors() {
    let (directory, project) = on_disk(&[
        ("a.robot", &["One", "Two"]),
        ("b.robot", &["One", "Two"]),
        ("c.robot", &["One"]),
    ]);
    assert!(patterns_without(&directory, &project, &[]).is_empty());
    // A file with nothing selected is not included at all.
    assert!(patterns_without(&directory, &project, &["Root.C.One"]).is_empty());
    // Starting below the root changes the input, not the selection.
    let (directory, project) = on_disk(&[("tests/deep/a.robot", &["One", "Two"])]);
    assert!(project.robot_root.is_some());
    assert!(patterns_without(&directory, &project, &[]).is_empty());
}

#[test]
fn a_partial_file_names_its_tests_and_complete_ones_use_one_pattern() {
    let (directory, project) = on_disk(&[
        ("a [x].robot", &["One", "Two"]),
        ("b.robot", &["One", "Two", "Three"]),
        ("c.robot", &["One", "Two"]),
    ]);
    assert_eq!(
        patterns_without(&directory, &project, &["Root.B.Two"]),
        ["Root.A [[]X[]].*", "Root.B.One", "Root.B.Three", "Root.C.*"]
    );
}

#[test]
fn a_suite_pattern_never_reaches_an_unselected_test() {
    // `Root.A.*` would also match the tests of the suites in directory `a`.
    let (directory, project) = on_disk(&[
        ("a.robot", &["One", "Two"]),
        ("a/sub.robot", &["Three", "Four"]),
    ]);
    assert_eq!(
        patterns_without(&directory, &project, &["Root.A.Sub.Four"]),
        ["Root.A.Sub.Three", "Root.A.One", "Root.A.Two"]
    );
    // Robot matches short names too, ignoring case, spaces and underscores.
    let (directory, project) = on_disk(&[
        ("a.robot", &["One", "Two"]),
        ("b.robot", &["Three", "root. a.four"]),
    ]);
    assert_eq!(
        patterns_without(&directory, &project, &["Root.B.root. a.four"]),
        ["Root.A.One", "Root.A.Two", "Root.B.Three"]
    );
}

#[test]
fn tests_discovery_cannot_see_keep_every_selector() {
    let (directory, _) = on_disk(&[("a.robot", &["One", "Two"]), ("b.robot", &["One"])]);
    let root = directory.path().join("root");
    // To Robot a line separator starts a new line, and `Hidden` is a test.
    std::fs::write(
        root.join("b.robot"),
        "*** Test Cases ***\nOne\n    No Operation\u{2028}Hidden\n    Fail\n",
    )
    .unwrap();
    let project = robotrun_core::discovery::discover(&root, true).unwrap();
    assert_eq!(
        patterns_without(&directory, &project, &[]),
        ["Root.A.One", "Root.A.Two", "Root.B.One"]
    );
    // One file's language applies to the files read after it.
    std::fs::write(
        root.join("b.robot"),
        "Language: fi\n\n*** Test Cases ***\nOne\n    No Operation\n",
    )
    .unwrap();
    let project = robotrun_core::discovery::discover(&root, true).unwrap();
    assert_eq!(patterns_without(&directory, &project, &[]).len(), 3);
}

#[test]
fn a_test_added_after_planning_stops_a_run_without_selectors() {
    let (_directory, project) = on_disk(&[("a.robot", &["One"])]);
    let plan = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    )
    .unwrap();
    assert!(!plan.args.contains(&"--test".to_owned()));
    let rerun = plan.fresh_run().unwrap();
    std::fs::write(
        project.root.join("a.robot"),
        "*** Test Cases ***\nOne\n    No Operation\nNew\n    Fail\n",
    )
    .unwrap();
    for plan in [plan, rerun] {
        let error = robotrun_core::execution::planner::validate_plan(&plan).unwrap_err();
        assert!(error.to_string().contains("changed since discovery"));
    }
}

#[test]
fn tests_robot_always_excludes_are_not_planned() {
    let (_dir, project) = fixture(&[
        ("Root.A", "Runs", &["smoke"]),
        ("Root.A", "Never", &["Robot:Exclude"]),
    ]);
    let filter = Filter::default().compile().unwrap();
    let plan_of = |ids: &[&str], scope| {
        let selected = ids.iter().map(|id| (*id).to_owned()).collect();
        plan(&project, &Config::default(), &selected, &filter, scope)
    };
    let all = plan_of(&[], Scope::Project).unwrap();
    assert_eq!(all.test_ids, ["test:0"]);
    let error = plan_of(&["test:1"], Scope::Selected).unwrap_err();
    assert!(error.to_string().contains("robot:exclude"), "{error}");
}

#[test]
fn a_file_with_an_excluded_test_runs_as_planned() {
    let (directory, project) = on_disk(&[
        ("a.robot", &["Runs"]),
        ("b.robot", &["Too", "Never\n    [Tags]    robot:exclude"]),
    ]);
    patterns_without(&directory, &project, &[]);
}

#[test]
fn robot_options_of_the_shell_do_not_block_a_run() {
    // ADR 0003: runs start without the variable, so it cannot change the plan.
    // Set for a process of its own: the tests here run in parallel.
    if std::env::var_os("ROBOT_OPTIONS").is_none() {
        let test = "robot_options_of_the_shell_do_not_block_a_run";
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test])
            .env("ROBOT_OPTIONS", "--dryrun")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        return;
    }
    let (_directory, project) = fixture(&[("Root.Suite", "One", &[])]);
    let plan = plan(
        &project,
        &Config::default(),
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    );
    assert!(plan.is_ok(), "{plan:?}");
}
