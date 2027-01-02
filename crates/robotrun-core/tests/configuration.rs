//! The global configuration file (ADR 0002 D1, D2, §4): every test uses its own
//! temporary `Dirs`, never the user's real configuration.
use robotrun_core::{
    config::{Accent, Config, ConfigFile, ConfigOverrides, DEFAULT_FILE, IconStyle},
    dirs::Dirs,
    environments::EnvSource,
    model::Project,
    protocol::Notice,
    startup,
    state::{ProjectState, StateStore},
};
use std::path::{Path, PathBuf};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}
/// Per-user directories inside `temp`, apart from any project.
fn dirs(temp: &Path) -> Dirs {
    let user = canonical(temp).join("user");
    Dirs {
        home: user.join("home"),
        config_home: user.join("config"),
        state_home: user.join("state"),
    }
}
/// Write the global configuration file of `dirs`.
fn global(dirs: &Dirs, text: &str) -> PathBuf {
    let path = dirs.config_file();
    write(&path, text);
    path
}
fn load_with(input: &Path, dirs: &Dirs, overrides: &ConfigOverrides) -> anyhow::Result<Config> {
    Config::load_with(input, None, dirs, overrides)
}
/// A project directory `project` inside `temp`, canonical.
fn project(temp: &Path) -> PathBuf {
    let project = canonical(temp).join("project");
    std::fs::create_dir_all(&project).unwrap();
    project
}
/// The canonical project directory, as `Config::load` resolves against it.
fn canonical(path: &Path) -> PathBuf {
    robotrun_core::dirs::canonicalize(path).unwrap()
}
/// `<name>-<hash>` of `project`: its state file's name without `.toml`.
fn project_key(dirs: &Dirs, project: &Path) -> String {
    let store = StateStore::for_project(dirs, project);
    let name = store.path().file_stem().unwrap().to_str().unwrap();
    name.to_owned()
}
fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}
/// The error of loading `text` as the global file, which must start with
/// `Invalid configuration <file>:`.
fn file_error(text: &str) -> String {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let path = global(&dirs, text);
    let error =
        message(load_with(&project(temp.path()), &dirs, &ConfigOverrides::default()).unwrap_err());
    let prefix = format!("Invalid configuration {}:", path.display());
    error
        .strip_prefix(&prefix)
        .unwrap_or_else(|| panic!("{error:?} does not start with {prefix:?}"))
        .to_owned()
}

#[test]
fn configuration_paths_are_relative_to_opened_project_and_cli_overrides() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    std::fs::create_dir(project.join("work")).unwrap();
    global(
        &dirs,
        r#"
[robot]
command = "configured-robot"
working_dir = "work"
pythonpath = ["libraries"]
variables = ["ENV:test"]
extra_args = ["--loglevel", "DEBUG"]
[history]
dir = "artifacts with spaces"
"#,
    );
    let overrides = ConfigOverrides {
        robot: Some("overridden".into()),
        variables: vec!["KEY:one two".into()],
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    assert_eq!(config.robot, "overridden");
    assert!(config.python.is_none());
    assert_eq!(config.working_dir, Some(project.join("work")));
    assert_eq!(config.output_dir, project.join("artifacts with spaces"));
    assert_eq!(config.python_paths, [project.join("libraries")]);
    assert_eq!(config.variables, ["ENV:test", "KEY:one two"]);
}
#[test]
fn missing_explicit_config_and_unknown_keys_are_errors() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    let missing = temp.path().join("missing.toml");
    assert!(
        Config::load_with(&project, Some(&missing), &dirs, &ConfigOverrides::default()).is_err()
    );
    global(&dirs, "[robot]\nrobto = 'typo'\n");
    assert!(load_with(&project, &dirs, &ConfigOverrides::default()).is_err());
}

#[test]
fn toml_sets_every_field() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    std::fs::create_dir(project.join("work")).unwrap();
    let path = global(
        &dirs,
        r#"
[robot]
command = "custom-robot"
variables = ["A:1", "B:2"]
pythonpath = ["lib", "more"]
extra_args = ["--loglevel", "DEBUG"]
working_dir = "work"

[environments]
auto_detect = false
search_paths = ["~/venvs", "/opt/envs"]
include = ["pyenv", "configured"]
default = ".venv"

[history]
dir = "out"
keep = 7

[tui]
icons = "nerd"

[gui]
anything = { goes = [1, 2] }
"#,
    );
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "custom-robot");
    assert_eq!(config.python, None);
    assert_eq!(config.working_dir, Some(project.join("work")));
    assert_eq!(config.output_dir, project.join("out"));
    assert_eq!(
        config.python_paths,
        [project.join("lib"), project.join("more")]
    );
    assert_eq!(config.variables, ["A:1", "B:2"]);
    assert_eq!(config.extra_args, ["--loglevel", "DEBUG"]);
    assert!(!config.environments.auto_detect);
    // Search paths stay as written; environment discovery expands `~`.
    assert_eq!(
        config.environments.search_paths,
        [PathBuf::from("~/venvs"), PathBuf::from("/opt/envs")]
    );
    assert_eq!(
        config.environments.include,
        [EnvSource::Pyenv, EnvSource::Configured]
    );
    assert_eq!(config.environments.default, ".venv");
    assert_eq!(config.history_keep, 7);
    assert!(!config.executable_override);
    let tui = &config.frontends["tui"];
    assert_eq!(tui["icons"].as_str(), Some("nerd"));
    assert_eq!(
        config.frontends["gui"]["anything"]["goes"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let file = config.file.unwrap();
    assert_eq!(file.path, path);
    assert_eq!(file.text, std::fs::read_to_string(&path).unwrap());
}
#[test]
fn defaults_apply_without_a_configuration_file() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "robot");
    assert_eq!(config.python, None);
    assert_eq!(config.working_dir, Some(project.clone()));
    // Runs live in one ~/.robotrun, a directory per project, never in the project.
    let runs = &config.output_dir;
    assert_eq!(runs.parent(), Some(dirs.home.join(".robotrun").as_path()));
    let name = runs.file_name().unwrap().to_str().unwrap();
    let project_name = project.file_name().unwrap().to_str().unwrap();
    let hash = name.strip_prefix(&format!("{project_name}-")).unwrap();
    assert!(
        hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
        "{name}"
    );
    assert!(config.python_paths.is_empty());
    assert!(config.variables.is_empty());
    assert!(config.extra_args.is_empty());
    assert_eq!(config.environments, Default::default());
    assert_eq!(config.history_keep, 100);
    assert!(config.frontends.is_empty());
    assert_eq!(config.file, None);
}
#[test]
fn relative_paths_resolve_against_an_opened_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    std::fs::create_dir_all(project.join("nested/work")).unwrap();
    let absolute = project.join("absolute-lib");
    global(
        &dirs,
        &format!(
            "[robot]\nworking_dir = 'nested/work'\npythonpath = ['lib', {:?}]\n[history]\ndir = 'results'\n",
            absolute.to_str().unwrap()
        ),
    );
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.working_dir, Some(project.join("nested/work")));
    assert_eq!(config.output_dir, project.join("results"));
    assert_eq!(config.python_paths, [project.join("lib"), absolute]);
}
#[test]
fn relative_paths_resolve_against_the_directory_of_an_opened_file() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    std::fs::create_dir(project.join("work")).unwrap();
    let suite = project.join("suite.robot");
    write(&suite, "*** Test Cases ***\nT\n    No Operation\n");
    let file = global(
        &dirs,
        "[robot]\nworking_dir = 'work'\npythonpath = ['lib']\n[history]\ndir = 'results'\n",
    );
    let config = load_with(&suite, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.working_dir, Some(project.join("work")));
    assert_eq!(config.output_dir, project.join("results"));
    assert_eq!(config.python_paths, [project.join("lib")]);
    // Without a working directory, a file input runs from its directory.
    std::fs::remove_file(file).unwrap();
    let config = load_with(&suite, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.working_dir, Some(project.clone()));
}
#[test]
fn explicit_executable_paths_are_anchored_and_bare_commands_use_path() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    let absolute = project.join("bin/robot");
    global(
        &dirs,
        &format!("[robot]\ncommand = {:?}\n", absolute.to_str().unwrap()),
    );
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, absolute.to_str().unwrap());
    global(&dirs, "[robot]\ncommand = 'tools/robot'\n");
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(
        config.robot,
        project.join("tools/robot").to_string_lossy().into_owned()
    );
    let overrides = ConfigOverrides {
        python: Some(".venv/bin/python".into()),
        ..Default::default()
    };
    assert_eq!(
        load_with(&project, &dirs, &overrides).unwrap().python,
        Some(
            project
                .join(".venv/bin/python")
                .to_string_lossy()
                .into_owned()
        )
    );
    let overrides = ConfigOverrides {
        robot: Some("other/robot".into()),
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    assert_eq!(
        config.robot,
        project.join("other/robot").to_string_lossy().into_owned()
    );
    let overrides = ConfigOverrides {
        python: Some("python3".into()),
        ..Default::default()
    };
    assert_eq!(
        load_with(&project, &dirs, &overrides)
            .unwrap()
            .python
            .as_deref(),
        Some("python3")
    );
}
#[test]
fn robot_override_clears_configured_python() {
    // `python` is a command-line setting only; `--robot` replaces `robot.command`
    // and runs it directly.
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    global(&dirs, "[robot]\ncommand = 'configured'\n");
    let overrides = ConfigOverrides {
        robot: Some("overridden".into()),
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    assert_eq!(config.robot, "overridden");
    assert_eq!(config.python, None);
    assert!(config.executable_override);
    // `python` is not a key of the file.
    let error = file_error("[robot]\npython = 'configured-python'\n");
    assert!(
        error.starts_with("2: [robot].python: unknown field `python`"),
        "{error}"
    );
}
#[test]
fn python_override_replaces_configured_python_and_keeps_robot() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    global(&dirs, "[robot]\ncommand = 'configured'\n");
    let overrides = ConfigOverrides {
        python: Some("overridden-python".into()),
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    assert_eq!(config.robot, "configured");
    assert_eq!(config.python.as_deref(), Some("overridden-python"));
    assert!(config.executable_override);
}
#[test]
fn scalar_overrides_replace_configured_values() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    std::fs::create_dir(project.join("configured")).unwrap();
    std::fs::create_dir(project.join("overridden")).unwrap();
    global(
        &dirs,
        "[robot]\ncommand = 'configured-robot'\nworking_dir = 'configured'\n[history]\ndir = 'configured-out'\n",
    );
    let overrides = ConfigOverrides {
        robot: Some("overridden-robot".into()),
        working_dir: Some("overridden".into()),
        output_dir: Some("overridden-out".into()),
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    assert_eq!(config.robot, "overridden-robot");
    assert_eq!(config.working_dir, Some(project.join("overridden")));
    assert_eq!(config.output_dir, project.join("overridden-out"));
    // Absent overrides keep the configured values.
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "configured-robot");
    assert_eq!(config.working_dir, Some(project.join("configured")));
    assert_eq!(config.output_dir, project.join("configured-out"));
}
#[test]
fn list_overrides_extend_after_configured_values() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    global(
        &dirs,
        "[robot]\npythonpath = ['configured']\nvariables = ['A:1']\nextra_args = ['--loglevel', 'DEBUG']\n",
    );
    let overrides = ConfigOverrides {
        python_paths: vec!["first".into(), "second".into()],
        variables: vec!["B:2".into()],
        extra_args: vec!["--splitlog".into()],
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    assert_eq!(
        config.python_paths,
        [
            project.join("configured"),
            project.join("first"),
            project.join("second")
        ]
    );
    assert_eq!(config.variables, ["A:1", "B:2"]);
    assert_eq!(config.extra_args, ["--loglevel", "DEBUG", "--splitlog"]);
}
#[test]
fn explicit_configuration_replaces_the_project_file() {
    // `--config` replaces the global file; a project file is never read.
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    global(&dirs, "[robot]\ncommand = 'global'\n");
    write(
        &project.join("robotrun.toml"),
        "[robot]\ncommand = 'project'\n",
    );
    let explicit = temp.path().join("other.toml");
    write(&explicit, "[robot]\ncommand = 'explicit'\n");
    let config = Config::load_with(
        &project,
        Some(&explicit),
        &dirs,
        &ConfigOverrides::default(),
    )
    .unwrap();
    assert_eq!(config.robot, "explicit");
    assert_eq!(config.file.unwrap().path, explicit);
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "global");
}
#[test]
fn default_file_parses_to_the_built_in_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    let defaults = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    let path = global(&dirs, DEFAULT_FILE);
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    // The core sections are exactly the defaults; `[tui]` is kept for the TUI.
    assert_eq!(
        Config {
            frontends: Default::default(),
            file: None,
            ..config.clone()
        },
        defaults
    );
    assert_eq!(config.frontends.keys().collect::<Vec<_>>(), ["tui"]);
    assert_eq!(
        config.file,
        Some(ConfigFile {
            path,
            text: DEFAULT_FILE.into()
        })
    );
    // Every section of §4 is there, and every key has a one-line comment above it.
    let lines: Vec<&str> = DEFAULT_FILE.lines().collect();
    for section in ["[robot]", "[environments]", "[history]", "[tui]"] {
        assert!(lines.contains(&section), "{section}");
    }
    let mut keys = 0;
    for (index, line) in lines.iter().enumerate() {
        if line.contains(" = ") && !line.starts_with('#') {
            keys += 1;
            assert!(lines[index - 1].starts_with("# "), "{line} has no comment");
        }
    }
    assert_eq!(keys, 5 + 4 + 2 + 13);
}
#[test]
fn unknown_key_is_an_error_naming_the_file() {
    let error = file_error("[robot]\nrobto = 'typo'\n");
    assert_eq!(
        error,
        "2: [robot].robto: unknown field `robto`, expected one of `command`, `variables`, `pythonpath`, `extra_args`, `working_dir`"
    );
}
#[test]
fn missing_explicit_config_is_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing.toml");
    let error = Config::load_with(
        temp.path(),
        Some(&missing),
        &dirs(temp.path()),
        &ConfigOverrides::default(),
    )
    .unwrap_err();
    assert_eq!(
        message(error),
        format!("Configuration {} does not exist", missing.display())
    );
}
#[test]
fn missing_input_is_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("absent");
    let error =
        message(load_with(&missing, &dirs(temp.path()), &ConfigOverrides::default()).unwrap_err());
    assert!(
        error.starts_with(&format!("Cannot open {}: ", missing.display())),
        "{error}"
    );
}
#[test]
fn invalid_working_directory_is_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    let overrides = ConfigOverrides {
        working_dir: Some("absent".into()),
        ..Default::default()
    };
    let error = message(load_with(&project, &dirs, &overrides).unwrap_err());
    assert!(error.starts_with("Invalid working directory: "), "{error}");
    write(&project.join("file"), "");
    let overrides = ConfigOverrides {
        working_dir: Some("file".into()),
        ..Default::default()
    };
    let error = message(load_with(&project, &dirs, &overrides).unwrap_err());
    assert_eq!(error, "Working directory must be a directory");
}
#[test]
fn working_directory_errors_from_the_file_name_file_line_and_key() {
    let error = file_error("[history]\nkeep = 1\n[robot]\nworking_dir = \"missing\"\n");
    assert!(
        error.starts_with("4: [robot].working_dir: Invalid working directory: "),
        "{error}"
    );
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    write(&project.join("file.txt"), "");
    let path = global(&dirs, "[robot]\nworking_dir = \"file.txt\"\n");
    let error = message(load_with(&project, &dirs, &ConfigOverrides::default()).unwrap_err());
    assert_eq!(
        error,
        format!(
            "Invalid configuration {}:2: [robot].working_dir: Working directory must be a directory",
            path.display()
        )
    );
}
#[test]
fn the_history_directory_must_be_a_directory_of_its_own() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    std::fs::create_dir(project.join("work")).unwrap();
    let project_text = project.to_str().unwrap();
    // Retention would otherwise look for runs among the user's own files.
    let cases = [
        ("dir = \"\"", "must not be empty"),
        ("dir = \".\"", "is the project directory"),
        ("dir = \"./\"", "is the project directory"),
        ("dir = \"work/..\"", "is the project directory"),
        (
            &*format!("dir = {project_text:?}"),
            "is the project directory",
        ),
        ("dir = \"{project}/..\"", "is the project directory"),
    ];
    for (line, expected) in cases {
        let path = global(&dirs, &format!("[history]\nkeep = 1\n{line}\n"));
        let error = message(load_with(&project, &dirs, &ConfigOverrides::default()).unwrap_err());
        let prefix = format!(
            "Invalid configuration {}:3: [history].dir: ",
            path.display()
        );
        assert!(
            error.starts_with(&prefix) && error.contains(expected),
            "{line}: {error}"
        );
    }
    let path = global(
        &dirs,
        "[robot]\nworking_dir = \"work\"\n[history]\ndir = \"work\"\n",
    );
    let error = message(load_with(&project, &dirs, &ConfigOverrides::default()).unwrap_err());
    assert!(
        error.starts_with(&format!(
            "Invalid configuration {}:4: [history].dir: ",
            path.display()
        )) && error.contains("is the working directory"),
        "{error}"
    );
    // `--output-dir` is checked the same way and named as the flag.
    global(&dirs, "");
    for dir in [".", ""] {
        let overrides = ConfigOverrides {
            output_dir: Some(dir.into()),
            ..Default::default()
        };
        let error = message(load_with(&project, &dirs, &overrides).unwrap_err());
        assert!(
            error.starts_with(&format!("Invalid --output-dir {dir}: ")),
            "{error}"
        );
    }
    // A directory of its own is fine, inside the project or not.
    for line in ["dir = \"results\"", "dir = \"work/results\"", "dir = \"~\""] {
        global(&dirs, &format!("[history]\n{line}\n"));
        load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    }
}
#[test]
fn projects_with_the_same_name_get_their_own_history_directory() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    global(&dirs, "[history]\ndir = \"~/runs/{project}\"\n");
    let first = canonical(temp.path()).join("a/app");
    let second = canonical(temp.path()).join("b/app");
    let mut found = vec![];
    for project in [&first, &second] {
        std::fs::create_dir_all(project).unwrap();
        let config = load_with(project, &dirs, &ConfigOverrides::default()).unwrap();
        assert_eq!(
            config.output_dir,
            dirs.home.join("runs").join(project_key(&dirs, project))
        );
        found.push(config.output_dir);
    }
    assert_ne!(found[0], found[1]);
}
#[test]
fn without_a_known_home_the_default_file_is_not_read() {
    let temp = tempfile::tempdir().unwrap();
    let project = project(temp.path());
    let unknown = Dirs {
        home: PathBuf::new(),
        config_home: PathBuf::new(),
        state_home: PathBuf::new(),
    };
    assert!(!Dirs::known(&unknown.config_file()));
    let config = load_with(&project, &unknown, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.file, None);
    // `--config` is still read.
    let explicit = temp.path().join("explicit.toml");
    write(&explicit, "[history]\nkeep = 2\n");
    let config = Config::load_with(
        &project,
        Some(&explicit),
        &unknown,
        &ConfigOverrides::default(),
    )
    .unwrap();
    assert_eq!(config.history_keep, 2);
}
#[test]
fn icon_style_and_accent_parse_every_variant_like_toml() {
    fn check<T>(variants: &[&str])
    where
        T: std::str::FromStr<Err = anyhow::Error>
            + serde::de::DeserializeOwned
            + PartialEq
            + std::fmt::Debug,
    {
        let mut seen = Vec::new();
        for name in variants {
            let parsed: T = name.parse().unwrap();
            let from_toml: T = toml::Value::from(*name).try_into().unwrap();
            assert_eq!(parsed, from_toml, "{name}");
            assert!(!seen.contains(&parsed), "{name} is a duplicate");
            seen.push(parsed);
        }
    }
    assert_eq!(IconStyle::VARIANTS, ["unicode", "nerd"]);
    assert_eq!(
        Accent::VARIANTS,
        [
            "default", "red", "green", "yellow", "blue", "magenta", "cyan", "mono"
        ]
    );
    check::<IconStyle>(IconStyle::VARIANTS);
    check::<Accent>(Accent::VARIANTS);
    assert_eq!("nerd".parse::<IconStyle>().unwrap(), IconStyle::Nerd);
    assert_eq!("cyan".parse::<Accent>().unwrap(), Accent::Cyan);
    assert_eq!("mono".parse::<Accent>().unwrap(), Accent::Mono);
}
#[test]
fn icon_style_and_accent_reject_unknown_values() {
    for value in ["bogus", "Nerd", "UNICODE", " nerd", ""] {
        let error = value.parse::<IconStyle>().unwrap_err().to_string();
        assert!(error.contains("unicode, nerd"), "{error}");
    }
    for value in ["bogus", "Cyan", "purple"] {
        assert!(value.parse::<Accent>().is_err(), "{value}");
    }
}
#[test]
fn global_configuration_fields_have_their_defaults() {
    let config = Config::default();
    assert_eq!(config.history_keep, 100);
    assert!(!config.executable_override);
    assert!(config.frontends.is_empty());
    assert!(config.file.is_none());
    assert!(config.environments.auto_detect);
    assert!(config.environments.search_paths.is_empty());
    assert_eq!(config.environments.default, "");
    assert_eq!(
        config.environments.include,
        [
            EnvSource::Project,
            EnvSource::Active,
            EnvSource::Virtualenvwrapper,
            EnvSource::Pyenv,
            EnvSource::Poetry,
            EnvSource::Pipenv,
            EnvSource::Conda,
            EnvSource::Hatch,
        ]
    );
    // Flat field names are not keys of the file; sections fill in what they omit.
    let error = file_error("history_keep = 3\n");
    assert!(
        error.starts_with("1: history_keep: unknown field"),
        "{error}"
    );
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    global(&dirs, "[robot]\ncommand = 'r'\n");
    let parsed = load_with(&project(temp.path()), &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(parsed.robot, "r");
    assert_eq!(parsed.history_keep, 100);
    assert!(parsed.environments.auto_detect);
}
#[test]
fn executable_overrides_and_the_loaded_file_are_recorded() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    let none = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert!(!none.executable_override);
    assert!(none.file.is_none());
    for overrides in [
        ConfigOverrides {
            robot: Some("robot".into()),
            ..Default::default()
        },
        ConfigOverrides {
            python: Some("python3".into()),
            ..Default::default()
        },
    ] {
        assert!(
            load_with(&project, &dirs, &overrides)
                .unwrap()
                .executable_override
        );
    }
    let file = global(&dirs, "[robot]\ncommand = 'configured'\n");
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    let loaded = config.file.unwrap();
    assert_eq!(loaded.text, "[robot]\ncommand = 'configured'\n");
    assert_eq!(loaded.path, file);
    assert_eq!(
        Config::resolve_path(None, &dirs),
        dirs.config_home.join("robotrun").join("config.toml")
    );
    let other = temp.path().join("other.toml");
    assert_eq!(Config::resolve_path(Some(&other), &dirs), other);
}

// ---- ADR 0002: the global file ----

#[test]
fn a_project_robotrun_toml_is_not_read() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    write(&project.join("robotrun.toml"), "robot = 'old-style'\n");
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "robot");
    assert_eq!(config.file, None);
}
#[test]
fn history_dir_expands_project_and_tilde_and_keeps_absolute_paths() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = canonical(temp.path()).join("My Project");
    std::fs::create_dir(&project).unwrap();
    // `{project}` is the project's name and the hash of its path, like its
    // state file's name, so projects with the same name do not share runs.
    let key = project_key(&dirs, &project);
    assert!(key.starts_with("My_Project-") && key.len() == "My_Project-".len() + 8);
    let cases = [
        ("results/{project}", project.join("results").join(&key)),
        (
            "~/robot-runs/{project}",
            dirs.home.join("robot-runs").join(&key),
        ),
        ("~", dirs.home.clone()),
    ];
    for (dir, expected) in cases {
        global(&dirs, &format!("[history]\ndir = {dir:?}\n"));
        let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
        assert_eq!(config.output_dir, expected, "{dir}");
    }
    let absolute = canonical(temp.path()).join("elsewhere/{project}");
    global(
        &dirs,
        &format!("[history]\ndir = {:?}\n", absolute.to_str().unwrap()),
    );
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(
        config.output_dir,
        canonical(temp.path()).join("elsewhere").join(&key)
    );
    // `--output-dir` replaces `history.dir` and is resolved the same way.
    let overrides = ConfigOverrides {
        output_dir: Some("cli/{project}".into()),
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    assert_eq!(config.output_dir, project.join("cli").join(&key));
    // A tilde in other paths expands too.
    global(&dirs, "[robot]\npythonpath = ['~/lib']\n");
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.python_paths, [dirs.home.join("lib")]);
}
#[test]
fn the_default_file_lives_under_the_config_home() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    write(
        &dirs.config_home.join("robotrun").join("config.toml"),
        "[history]\nkeep = 0\n",
    );
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.history_keep, 0);
}
#[test]
fn unknown_keys_in_every_section_name_file_line_and_key() {
    let cases = [
        (
            "bogus = 1\n",
            "1: bogus: unknown field `bogus`, expected one of `robot`, `environments`, `history`, `tui`, `gui`",
        ),
        (
            "\n[bogus]\nx = 1\n",
            "2: bogus: unknown field `bogus`, expected one of `robot`, `environments`, `history`, `tui`, `gui`",
        ),
        (
            "[robot]\ncommand = 'robot'\n\nrobto = 1\n",
            "4: [robot].robto: unknown field `robto`, expected one of `command`, `variables`, `pythonpath`, `extra_args`, `working_dir`",
        ),
        (
            "[environments]\nautodetect = true\n",
            "2: [environments].autodetect: unknown field `autodetect`, expected one of `auto_detect`, `search_paths`, `include`, `default`",
        ),
        (
            "[history]\nkeep = 1\nmax = 2\n",
            "3: [history].max: unknown field `max`, expected `dir` or `keep`",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(file_error(text), expected, "{text:?}");
    }
}
#[test]
fn wrong_types_name_file_line_and_key() {
    let cases = [
        (
            "\n[history]\nkeep = 'many'\n",
            "3: [history].keep: invalid type: string \"many\", expected usize",
        ),
        (
            "[history]\nkeep = -1\n",
            "2: [history].keep: invalid value: integer `-1`, expected usize",
        ),
        (
            "[environments]\nauto_detect = 'yes'\n",
            "2: [environments].auto_detect: invalid type: string \"yes\", expected a boolean",
        ),
        (
            "[environments]\ninclude = ['project',\n  'bogus']\n",
            "3: [environments].include[1]: unknown variant `bogus`, expected one of `project`, `active`, `virtualenvwrapper`, `pyenv`, `poetry`, `pipenv`, `conda`, `hatch`, `configured`",
        ),
        (
            "[robot]\nvariables = [1]\n",
            "2: [robot].variables[0]: invalid type: integer `1`, expected a string",
        ),
        (
            "robot.command = 5\n",
            "1: [robot].command: invalid type: integer `5`, expected a string",
        ),
        (
            "robot = 3\n",
            "1: robot: invalid type: integer `3`, expected a table",
        ),
        (
            "tui = 'nerd'\n",
            "1: tui: invalid type: string \"nerd\", expected a map",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(file_error(text), expected, "{text:?}");
    }
}
#[test]
fn syntax_errors_name_file_and_line() {
    let error = file_error("[robot]\ncommand = 'robot'\n[history\n");
    assert!(error.starts_with("3: "), "{error}");
}
#[test]
fn front_end_sections_are_kept_raw() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    // Core does not validate front-end sections: their owners do.
    global(
        &dirs,
        "[tui]\nicons = 'nerd'\nnot_a_tui_key = 1\n[gui]\ntheme = 'dark'\n",
    );
    let config = load_with(&project, &dirs, &ConfigOverrides::default()).unwrap();
    let tui = &config.frontends["tui"];
    assert_eq!(tui["icons"].as_str(), Some("nerd"));
    assert_eq!(tui["not_a_tui_key"].as_integer(), Some(1));
    assert_eq!(config.frontends["gui"]["theme"].as_str(), Some("dark"));
}
#[test]
fn print_effective_round_trips() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let project = project(temp.path());
    std::fs::create_dir(project.join("work")).unwrap();
    global(
        &dirs,
        r#"
[robot]
command = "bin/robot"
variables = ["A:1"]
pythonpath = ["lib"]
extra_args = ["--loglevel", "DEBUG"]
working_dir = "work"
[environments]
auto_detect = false
search_paths = ["~/venvs"]
include = ["poetry", "configured"]
default = "py312"
[history]
dir = "~/runs/{project}"
keep = 3
[tui]
icons = "nerd"
[gui]
zoom = 1.5
"#,
    );
    let overrides = ConfigOverrides {
        variables: vec!["B:2".into()],
        ..Default::default()
    };
    let config = load_with(&project, &dirs, &overrides).unwrap();
    let printed = config.print_effective();
    let table: toml::Table = toml::from_str(&printed).unwrap();
    assert_eq!(
        table.keys().collect::<Vec<_>>(),
        ["environments", "gui", "history", "robot", "tui"]
    );
    assert!(printed.starts_with("[robot]\ncommand = "), "{printed}");
    assert_eq!(table["history"]["keep"].as_integer(), Some(3));
    assert_eq!(table["tui"]["icons"].as_str(), Some("nerd"));
    // Loading the output gives the same configuration.
    let printed_file = temp.path().join("printed.toml");
    write(&printed_file, &printed);
    let again = Config::load_with(
        &project,
        Some(&printed_file),
        &dirs,
        &ConfigOverrides::default(),
    )
    .unwrap();
    assert_eq!(
        Config {
            file: None,
            ..again
        },
        Config {
            file: None,
            ..config
        }
    );
    // `--python` is a command-line setting: shown as a comment, still valid TOML.
    let overrides = ConfigOverrides {
        python: Some("python3".into()),
        ..Default::default()
    };
    let printed = load_with(&project, &dirs, &overrides)
        .unwrap()
        .print_effective();
    assert!(
        printed.starts_with("# --python \"python3\" runs `-m robot`"),
        "{printed}"
    );
    toml::from_str::<toml::Table>(&printed).unwrap();
}
#[test]
fn a_remembered_results_folder_is_used_unless_the_command_line_names_one() {
    let temp = tempfile::tempdir().unwrap();
    let dirs = dirs(temp.path());
    let root = project(temp.path());
    let store = StateStore::for_project(&dirs, &root);
    let remember = |dir: &str| {
        let state = ProjectState {
            results_dir: Some(dir.into()),
            ..ProjectState::default()
        };
        StateStore::save(store.path(), &state).unwrap();
    };
    let restored = |overrides: &ConfigOverrides| {
        let config = load_with(&root, &dirs, overrides).unwrap();
        let project = Project {
            root: root.clone(),
            ..Project::default()
        };
        startup::restore(&project, &config, &dirs)
    };
    remember("~/runs/{project}");
    let restore = restored(&ConfigOverrides::default());
    let expected = dirs.home.join("runs").join(project_key(&dirs, &root));
    assert_eq!(restore.results_dir, Some(expected));
    let flag = ConfigOverrides {
        output_dir: Some("/tmp/flag".into()),
        ..ConfigOverrides::default()
    };
    assert_eq!(restored(&flag).results_dir, None);
    // One that no longer works is said, and the configuration's is used.
    remember(".");
    let restore = restored(&ConfigOverrides::default());
    assert_eq!(restore.results_dir, None);
    assert!(
        (restore.notices.iter()).any(|n| matches!(n, Notice::ResultsDirInvalid { .. })),
        "{:?}",
        restore.notices
    );
}
