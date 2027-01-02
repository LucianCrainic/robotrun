//! The table of Robot options against the real Robot Framework: it lists every
//! option of `robot --help`, and Robot accepts every option it lets you set.
//! Enabled with ROBOTRUN_TEST_PYTHON, like the other real-engine tests.
use robotrun_core::{
    config::Config,
    discovery,
    execution::{
        planner::{Scope, plan},
        runner::{self, RunEvent},
    },
    filter::Filter,
    overrides::{ON, Overrides, apply},
    robot_options::{EXTRA_ARGS, Kind, OPTIONS, RobotOption},
};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::PathBuf,
    process::Command,
    time::Duration,
};

// On Windows this also lets the test program lead the runs it starts.
mod common;

fn python() -> Option<String> {
    let python = std::env::var("ROBOTRUN_TEST_PYTHON").ok();
    if python.is_none() {
        eprintln!("skipped: set ROBOTRUN_TEST_PYTHON to a Robot Framework 7 Python");
    }
    python
}

/// The long options of `robot --help`, and whether each can be repeated.
fn help(python: &str) -> BTreeMap<String, bool> {
    let output = (Command::new(python).args(["-m", "robot", "--help"]))
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    (text.lines())
        .filter(|line| line.len() - line.trim_start().len() <= 4)
        .filter(|line| line.trim_start().starts_with('-'))
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let name = words.find_map(|word| word.strip_prefix("--"))?;
            // ` -i --include tag *`: the description is on the next lines, or
            // after the name of the value.
            Some((name.to_owned(), words.take(2).any(|word| word == "*")))
        })
        .collect()
}

/// Options newer than the oldest supported Robot Framework.
const NEWER: [&str; 1] = ["consolelinks"];

#[test]
fn the_table_lists_every_option_of_robot() {
    let Some(python) = python() else { return };
    let help = help(&python);
    assert!(help.len() > 50, "{help:?}");
    for (name, repeatable) in &help {
        if ["help", "version"].contains(&name.as_str()) {
            continue;
        }
        let option = (OPTIONS.iter().find(|option| option.name == name))
            .unwrap_or_else(|| panic!("--{name} is missing from the table"));
        if !matches!(option.kind, Kind::Managed(_)) {
            assert_eq!(option.kind == Kind::List, *repeatable, "--{name}");
        }
    }
    for option in OPTIONS {
        assert!(
            option.key == EXTRA_ARGS
                || help.contains_key(option.name)
                || NEWER.contains(&option.name),
            "Robot has no --{}",
            option.name
        );
    }
    let keys: HashSet<_> = OPTIONS.iter().map(|option| option.key).collect();
    assert_eq!(keys.len(), OPTIONS.len(), "a key names one option");
}

/// A value Robot accepts, one that the two tests still pass with.
fn example(option: &RobotOption) -> &'static str {
    match option.key {
        "variables" => "NAME:value",
        "variablefile" => "vars.py",
        "pythonpath" => "libs",
        "language" => "fi",
        "skip" | "skiponfailure" | "exclude" => "absent",
        "include" => "smoke",
        "randomize" => "all:7",
        "listeners" => "Quiet.py",
        "xunit" => "xunit.xml",
        "debugfile" => "debug.txt",
        "loglevel" => "DEBUG:INFO",
        "reportbackground" => "green:red:yellow",
        "maxerrorlines" => "none",
        "tagstatcombine" => "smoke:Smoke tests",
        "tagdoc" => "smoke:Fast ones",
        "tagstatlink" => "smoke:http://localhost:Title",
        "expandkeywords" | "removekeywords" | "flattenkeywords" => "name:Log",
        "prerebotmodifier" => "Modifier.py",
        EXTRA_ARGS => "--nostatusrc",
        _ => match option.kind {
            Kind::Flag => ON,
            Kind::Number => "80",
            Kind::Choice(choices) => choices[0],
            _ => "text",
        },
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn robot_accepts_every_option_that_can_be_set() {
    let Some(python) = python() else { return };
    let known = help(&python);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("project");
    fs::create_dir_all(root.join("libs")).unwrap();
    for (name, text) in [
        (
            "suite.robot",
            "*** Test Cases ***\nFirst\n    [Tags]    smoke\n    Log    Hello\nSecond\n    [Tags]    smoke\n    Log    Hello\n",
        ),
        ("vars.py", "FROM_FILE = 1\n"),
        (
            "Quiet.py",
            "class Quiet:\n    ROBOT_LISTENER_API_VERSION = 3\n",
        ),
        (
            "Modifier.py",
            "from robot.api import SuiteVisitor\nclass Modifier(SuiteVisitor):\n    pass\n",
        ),
    ] {
        fs::write(root.join(name), text).unwrap();
    }
    let project = discovery::discover(&root, true).unwrap();
    let mut runs = tokio::task::JoinSet::new();
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(6));
    for option in OPTIONS {
        if matches!(option.kind, Kind::Managed(_))
            || (option.key != EXTRA_ARGS && !known.contains_key(option.name))
        {
            continue;
        }
        let mut layer = Overrides::default();
        layer.set_values(option, vec![example(option).into()]);
        layer.validate().unwrap();
        let config = Config {
            python: Some(python.clone()),
            working_dir: Some(root.clone()),
            output_dir: temp.path().join("results").join(option.key),
            ..Config::default()
        };
        let config = apply(&config, &[&layer], &root);
        let filter = Filter::default().compile().unwrap();
        let plan = plan(&project, &config, &HashSet::new(), &filter, Scope::Project).unwrap();
        let slots = slots.clone();
        runs.spawn(async move {
            let _slot = slots.acquire_owned().await.unwrap();
            let dir: PathBuf = plan.output_dir.clone();
            let mut handle = runner::start(plan).await.unwrap();
            let mut console = String::new();
            loop {
                let event = tokio::time::timeout(Duration::from_secs(60), handle.events.recv());
                match event.await.unwrap().unwrap() {
                    RunEvent::Finished { code, results, .. } => {
                        break (option, dir, code, results, console);
                    }
                    event => console.push_str(&format!("{event:?}\n")),
                }
            }
        });
    }
    let mut ran = 0;
    while let Some(run) = runs.join_next().await {
        let (option, dir, code, results, console) = run.unwrap();
        let name = option.key;
        assert_eq!(code, Some(0), "{name}\n{console}");
        let results = results.unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!((results.total(), results.passed()), (2, 2), "{name}");
        match name {
            "xunit" => assert!(dir.join("xunit.xml").is_file()),
            "debugfile" => assert!(dir.join("debug.txt").is_file()),
            _ => {}
        }
        ran += 1;
    }
    assert!(ran > 35, "{ran}");
}
