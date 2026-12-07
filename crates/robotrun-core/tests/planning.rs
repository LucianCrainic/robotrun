use robotrun_core::{
    config::Config,
    execution::planner::{PlanKind, Scope, escape_selector, plan, validate_extra_args},
    filter::Filter,
    model::{Project, Test},
};
use std::collections::HashSet;

fn fixture(names: &[(&str, &str, &[&str])]) -> (tempfile::TempDir, Project) {
    let directory = tempfile::tempdir().unwrap();
    let project = Project {
        root: directory.path().canonicalize().unwrap(),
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

#[test]
fn rejects_unicode_casefold_collisions_and_unknown_dynamic_names() {
    let (_directory, project) = fixture(&[("Root.A", "Straße", &[]), ("Root.A", "STRASSE", &[])]);
    let filter = Filter::default().compile().unwrap();
    assert!(
        plan(
            &project,
            &Config::default(),
            &HashSet::from(["test:0".into()]),
            &filter,
            Scope::Selected
        )
        .is_err()
    );
    let (_directory, project) =
        fixture(&[("Root.A", "Ordinary", &[]), ("Root.B", "${DYNAMIC}", &[])]);
    assert!(
        plan(
            &project,
            &Config::default(),
            &HashSet::from(["test:0".into()]),
            &filter,
            Scope::Selected
        )
        .is_err()
    );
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
    let plan = plan(
        &project,
        &config,
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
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
    assert_eq!(results.total(), 1000);
    assert_eq!(results.passed(), 1000);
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
