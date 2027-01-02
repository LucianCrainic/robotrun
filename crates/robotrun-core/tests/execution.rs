//! Real-engine contracts are enabled with ROBOTRUN_TEST_PYTHON (CI always sets it).
mod common;

use robotrun_core::{
    config::Config,
    discovery,
    execution::{
        planner::{Scope, plan},
        results::{self, Status},
        runner::{self, RunEvent},
    },
    filter::Filter,
};
use std::{collections::HashSet, fs, time::Duration};

fn python() -> Option<String> {
    std::env::var("ROBOTRUN_TEST_PYTHON").ok()
}
async fn execute(
    project: &robotrun_core::model::Project,
    config: &Config,
    selected: &HashSet<String>,
    filter: &Filter,
    scope: Scope,
) -> (
    robotrun_core::execution::planner::ExecutionPlan,
    Option<i32>,
    results::RunResults,
) {
    let plan = plan(project, config, selected, &filter.compile().unwrap(), scope).unwrap();
    let mut handle = runner::start(plan.clone()).await.unwrap();
    loop {
        match tokio::time::timeout(Duration::from_secs(30), handle.events.recv())
            .await
            .unwrap()
            .unwrap()
        {
            RunEvent::Output { .. } | RunEvent::Partial { .. } | RunEvent::Ownership { .. } => {}
            RunEvent::Finished {
                code,
                cancelled,
                results,
                ..
            } => {
                assert!(!cancelled);
                return (plan, code, results.unwrap());
            }
        }
    }
}
#[tokio::test]
async fn exact_selection_retains_root_context_wildcards_duplicates_and_paths_with_spaces() {
    let Some(python) = python() else {
        eprintln!("Set ROBOTRUN_TEST_PYTHON to run engine integration tests");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project with spaces");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("__init__.robot"),"*** Settings ***\nTest Tags    inherited\nTest Setup    Fail    Root initialization preserved\n").unwrap();
    fs::write(
        root.join("one.robot"),
        "*** Test Cases ***\nSame\n    No Operation\nLiteral * [?]\n    No Operation\n",
    )
    .unwrap();
    fs::write(
        root.join("two.robot"),
        "*** Test Cases ***\nSame\n    Fail    Must never run\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "ignored.robot\n").unwrap();
    fs::write(
        root.join("ignored.robot"),
        "*** Test Cases ***\nHidden\n    Fail    Must not run\n",
    )
    .unwrap();
    let project = discovery::discover(&root, true).unwrap();
    let chosen: HashSet<_> = project
        .tests
        .iter()
        .filter(|test| test.path.ends_with("one.robot"))
        .map(|test| test.id.clone())
        .collect();
    assert_eq!(chosen.len(), 2);
    let config = Config {
        python: Some(python),
        working_dir: Some(root.clone()),
        output_dir: temp.path().join("results"),
        ..Default::default()
    };
    let (plan, code, results) = execute(
        &project,
        &config,
        &chosen,
        &Filter::default(),
        Scope::Selected,
    )
    .await;
    assert_eq!(code, Some(2));
    assert_eq!(results.total(), 2);
    assert!(
        results
            .tests
            .iter()
            .all(|test| test.message.contains("Root initialization preserved"))
    );
    assert_eq!(
        results
            .tests
            .iter()
            .map(|t| t.name.as_str())
            .collect::<HashSet<_>>(),
        ["Same", "Literal * [?]"].into_iter().collect()
    );
    assert!(plan.output_dir.join("log.html").exists());
    assert!(plan.output_dir.join("report.html").exists());
    assert_eq!(
        results::parse_file(&plan.output_dir.join("output.xml"))
            .unwrap()
            .failed(),
        2
    );
}
#[tokio::test]
async fn demo_boolean_plan_matches_actual_results_and_legacy_xml() {
    let Some(python) = python() else {
        return;
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo");
    let project = discovery::discover(&root, true).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mut config = Config {
        python: Some(python),
        working_dir: Some(root.clone()),
        output_dir: temp.path().join("results"),
        ..Default::default()
    };
    let filter = Filter {
        expression: "(smoke OR regression) AND NOT unstable".into(),
        ..Default::default()
    };
    let expected: HashSet<_> = filter
        .compile()
        .unwrap()
        .matching(&project)
        .into_iter()
        .map(|i| format!("{}.{}", project.tests[i].suite_name, project.tests[i].name))
        .collect();
    let (_, code, results) =
        execute(&project, &config, &HashSet::new(), &filter, Scope::Matching).await;
    assert_eq!(code, Some(0));
    assert_eq!(
        results
            .tests
            .iter()
            .map(|test| test.long_name.clone())
            .collect::<HashSet<_>>(),
        expected
    );
    assert_eq!(results.skipped(), 1);
    config.extra_args = vec!["--legacyoutput".into()];
    // Legacy output may be intentionally disallowed in extra_args: parse actual fixture independently below.
    let output = tokio::process::Command::new(config.python.as_ref().unwrap())
        .args(["-m", "robot", "--legacyoutput", "--outputdir"])
        .arg(temp.path().join("legacy"))
        .args(["--test", "*Session Expired"])
        .arg(&root)
        .output()
        .await
        .unwrap();
    assert!(output.status.success());
    let legacy = results::parse_file(&temp.path().join("legacy/output.xml")).unwrap();
    assert_eq!(legacy.tests[0].status, Status::Skip);
}
#[tokio::test]
async fn missing_engine_is_actionable() {
    let config = Config {
        robot: "robotrun-nonexistent-engine-9c2a".into(),
        ..Default::default()
    };
    let error = runner::check_environment(&config).await.unwrap_err();
    assert!(error.to_string().contains("Cannot launch"));
}
#[tokio::test]
async fn cancellation_terminates_process_group_and_reports_user_cancellation() {
    let temp = tempfile::tempdir().unwrap();
    let pidfile = temp.path().join("child.pid");
    // It ignores the stop request: `TERM`, and Ctrl-C on Windows.
    let engine = common::program(
        &temp.path().join("fake-robot"),
        &format!(
            "if [ \"$1\" = \"--version\" ]; then echo 'Robot Framework 7.5.1'; exit 251; fi\ntrap '' TERM INT\nsleep 60 &\npid $! > '{0}.tmp'; mv '{0}.tmp' '{0}'\nwait",
            pidfile.display()
        ),
    );
    let root = temp.path().join("test.robot");
    fs::write(&root, "*** Test Cases ***\nA\n    No Operation\n").unwrap();
    let project = discovery::discover(&root, true).unwrap();
    let config = Config {
        robot: engine.to_string_lossy().into_owned(),
        working_dir: Some(temp.path().into()),
        output_dir: temp.path().join("out"),
        ..Default::default()
    };
    let plan = plan(
        &project,
        &config,
        &HashSet::new(),
        &Filter::default().compile().unwrap(),
        Scope::Project,
    )
    .unwrap();
    let mut handle = runner::start(plan).await.unwrap();
    for _ in 0..100 {
        if pidfile.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let pid: u32 = fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    handle.request_cancel().unwrap();
    loop {
        if let RunEvent::Finished { cancelled, .. } =
            tokio::time::timeout(Duration::from_secs(6), handle.events.recv())
                .await
                .unwrap()
                .unwrap()
        {
            assert!(cancelled);
            break;
        }
    }
    // Allow init a short interval to reap the terminated descendant.
    for _ in 0..100 {
        if !common::alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Linux may leave a zombie until container PID 1 reaps it; a zombie is no running orphan.
    #[cfg(target_os = "linux")]
    if fs::read_to_string(format!("/proc/{pid}/stat"))
        .unwrap_or_default()
        .contains(") Z ")
    {
        return;
    }
    panic!("descendant {pid} survived cancellation");
}

#[tokio::test]
async fn a_stopped_robot_still_writes_its_results() {
    let Some(python) = python() else {
        eprintln!("Set ROBOTRUN_TEST_PYTHON to run engine integration tests");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("suite.robot");
    // The console line is also how the test knows that Robot has started, and
    // it has a letter outside ASCII, which Windows writes in its code page.
    fs::write(
        &root,
        "*** Test Cases ***\nSleeps\n    Log To Console    début\n    Sleep    60s\nNever Starts\n    No Operation\n",
    )
    .unwrap();
    let project = discovery::discover(&root, true).unwrap();
    let config = Config {
        python: Some(python),
        output_dir: temp.path().join("results"),
        ..Default::default()
    };
    let filter = Filter::default().compile().unwrap();
    let plan = plan(&project, &config, &HashSet::new(), &filter, Scope::Project).unwrap();
    let mut handle = runner::start(plan).await.unwrap();
    let (cancelled, results) = loop {
        let event = tokio::time::timeout(Duration::from_secs(30), handle.events.recv())
            .await
            .expect("timed out")
            .expect("an event");
        match event {
            RunEvent::Output { line, .. } if line.contains("début") => {
                handle.request_cancel().unwrap();
            }
            RunEvent::Finished {
                cancelled, results, ..
            } => break (cancelled, results),
            _ => {}
        }
    };
    assert!(cancelled);
    let results = results.expect("Robot had the time to write output.xml");
    assert_eq!(results.total(), 2);
    assert_eq!(results.passed(), 0);
}

#[tokio::test]
async fn robot_7_results_carry_test_and_suite_timing() {
    let Some(python) = python() else {
        eprintln!("Set ROBOTRUN_TEST_PYTHON to run engine integration tests");
        return;
    };
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo");
    let project = discovery::discover(&demo, true).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let config = Config {
        python: Some(python),
        output_dir: temp.path().join("results"),
        ..Default::default()
    };
    let (plan, _, results) = execute(
        &project,
        &config,
        &HashSet::new(),
        &Filter::default(),
        Scope::Project,
    )
    .await;
    assert_eq!(results.total(), project.tests.len());
    for test in &results.tests {
        assert!(test.elapsed.is_some(), "{} has no elapsed", test.long_name);
        let start = test.start.as_deref().unwrap_or_default();
        assert!(
            start.len() >= 19 && start.as_bytes()[10] == b'T',
            "{}: {start:?}",
            test.long_name
        );
    }
    assert!(results.start.is_some() && results.elapsed.is_some());
    let longest = results.tests.iter().filter_map(|t| t.elapsed).max();
    assert!(results.elapsed >= longest);
    // History run directories are named by their local start time.
    let name = plan.output_dir.file_name().unwrap().to_str().unwrap();
    assert!(
        name.starts_with("run-") && name.ends_with("-0001"),
        "{name}"
    );
}

#[tokio::test]
async fn a_failed_suite_teardown_counts_as_in_robots_own_report() {
    let Some(python) = python() else {
        eprintln!("Set ROBOTRUN_TEST_PYTHON to run engine integration tests");
        return;
    };
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("root");
    fs::create_dir(&root).unwrap();
    fs::write(
        root.join("a.robot"),
        "*** Settings ***\nSuite Teardown    Fail    boom\n*** Test Cases ***\nPasses\n    No Operation\nSkips\n    Skip    why\n",
    )
    .unwrap();
    fs::write(
        root.join("b.robot"),
        "*** Test Cases ***\nApart\n    No Operation\n",
    )
    .unwrap();
    let project = discovery::discover(&root, true).unwrap();
    let config = Config {
        python: Some(python.clone()),
        output_dir: temp.path().join("results"),
        ..Default::default()
    };
    let everything = Scope::Project;
    let (plan, code, results) = execute(
        &project,
        &config,
        &HashSet::new(),
        &Filter::default(),
        everything,
    )
    .await;
    assert_eq!(code, Some(1), "Robot counts one failed test");
    let output = std::process::Command::new(python)
        .args([
            "-c",
            "import sys\nfrom robot.api import ExecutionResult\nfor t in ExecutionResult(sys.argv[1]).suite.all_tests: print(t.longname, t.status, repr(t.message), sep='|')",
        ])
        .arg(plan.output_dir.join("output.xml"))
        .output()
        .unwrap();
    let robot = String::from_utf8(output.stdout).unwrap();
    let ours: Vec<_> = (results.tests.iter())
        .map(|test| {
            let status = format!("{:?}", test.status).to_uppercase();
            let message = test.message.replace('\n', "\\n");
            format!("{}|{status}|'{message}'", test.long_name)
        })
        .collect();
    assert_eq!(ours, robot.lines().collect::<Vec<_>>());
}
