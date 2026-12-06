use robotrun_core::config::{Accent, Config, ConfigOverrides, IconStyle};
use std::path::{Path, PathBuf};

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
}
fn load(input: &Path, overrides: &ConfigOverrides) -> anyhow::Result<Config> {
    Config::load(input, None, overrides)
}
/// The canonical project directory, as `Config::load` resolves against it.
fn canonical(path: &Path) -> PathBuf {
    path.canonicalize().unwrap()
}
fn message(error: anyhow::Error) -> String {
    format!("{error:#}")
}

#[test]
fn configuration_paths_are_relative_to_opened_project_and_cli_overrides() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("work")).unwrap();
    std::fs::write(
        temp.path().join("robotrun.toml"),
        r#"
robot = "configured-robot"
python = "configured-python"
working_dir = "work"
output_dir = "artifacts with spaces"
python_paths = ["libraries"]
variables = ["ENV:test"]
extra_args = ["--loglevel", "DEBUG"]
"#,
    )
    .unwrap();
    let overrides = ConfigOverrides {
        robot: Some("overridden".into()),
        variables: vec!["KEY:one two".into()],
        ..Default::default()
    };
    let config = Config::load(temp.path(), None, &overrides).unwrap();
    assert_eq!(config.robot, "overridden");
    assert!(config.python.is_none());
    assert!(config.working_dir.unwrap().ends_with("work"));
    assert!(config.output_dir.ends_with("artifacts with spaces"));
    assert!(config.python_paths[0].ends_with("libraries"));
    assert_eq!(config.variables, ["ENV:test", "KEY:one two"]);
}
#[test]
fn missing_explicit_config_and_unknown_keys_are_errors() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing.toml");
    assert!(Config::load(temp.path(), Some(&missing), &ConfigOverrides::default()).is_err());
    std::fs::write(temp.path().join("robotrun.toml"), "robto = 'typo'").unwrap();
    assert!(Config::load(temp.path(), None, &ConfigOverrides::default()).is_err());
}

#[test]
fn toml_sets_every_field() {
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    std::fs::create_dir(project.join("work")).unwrap();
    write(
        &project.join("robotrun.toml"),
        r#"
robot = "custom-robot"
python = "python3"
working_dir = "work"
output_dir = "out"
python_paths = ["lib", "more"]
variables = ["A:1", "B:2"]
extra_args = ["--loglevel", "DEBUG"]
icons = "nerd"
accent = "magenta"
"#,
    );
    let config = load(&project, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "custom-robot");
    assert_eq!(config.python.as_deref(), Some("python3"));
    assert_eq!(config.working_dir, Some(project.join("work")));
    assert_eq!(config.output_dir, project.join("out"));
    assert_eq!(
        config.python_paths,
        [project.join("lib"), project.join("more")]
    );
    assert_eq!(config.variables, ["A:1", "B:2"]);
    assert_eq!(config.extra_args, ["--loglevel", "DEBUG"]);
    assert_eq!(config.icons, IconStyle::Nerd);
    assert_eq!(config.accent, Accent::Magenta);
}
#[test]
fn defaults_apply_without_a_configuration_file() {
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    let config = load(&project, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "robot");
    assert_eq!(config.python, None);
    assert_eq!(config.working_dir, Some(project.clone()));
    assert_eq!(config.output_dir, project.join(".robotrun/results"));
    assert!(config.python_paths.is_empty());
    assert!(config.variables.is_empty());
    assert!(config.extra_args.is_empty());
    assert_eq!(config.icons, IconStyle::Unicode);
    assert_eq!(config.accent, Accent::Default);
}
#[test]
fn relative_paths_resolve_against_an_opened_directory() {
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    std::fs::create_dir_all(project.join("nested/work")).unwrap();
    let absolute = project.join("absolute-lib");
    write(
        &project.join("robotrun.toml"),
        &format!(
            "working_dir = 'nested/work'\noutput_dir = 'results'\npython_paths = ['lib', {:?}]\n",
            absolute.to_str().unwrap()
        ),
    );
    let config = load(&project, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.working_dir, Some(project.join("nested/work")));
    assert_eq!(config.output_dir, project.join("results"));
    assert_eq!(config.python_paths, [project.join("lib"), absolute]);
}
#[test]
fn relative_paths_resolve_against_the_directory_of_an_opened_file() {
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    std::fs::create_dir(project.join("work")).unwrap();
    let suite = project.join("suite.robot");
    write(&suite, "*** Test Cases ***\nT\n    No Operation\n");
    write(
        &project.join("robotrun.toml"),
        "working_dir = 'work'\noutput_dir = 'results'\npython_paths = ['lib']\n",
    );
    let config = load(&suite, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.working_dir, Some(project.join("work")));
    assert_eq!(config.output_dir, project.join("results"));
    assert_eq!(config.python_paths, [project.join("lib")]);
    // Without a working directory, a file input runs from its directory.
    std::fs::remove_file(project.join("robotrun.toml")).unwrap();
    let config = load(&suite, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.working_dir, Some(project.clone()));
}
#[test]
fn explicit_executable_paths_are_anchored_and_bare_commands_use_path() {
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    let absolute = project.join("bin/robot");
    write(
        &project.join("robotrun.toml"),
        &format!(
            "robot = {:?}\npython = '.venv/bin/python'\n",
            absolute.to_str().unwrap()
        ),
    );
    let config = load(&project, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, absolute.to_str().unwrap());
    assert_eq!(
        config.python,
        Some(
            project
                .join(".venv/bin/python")
                .to_string_lossy()
                .into_owned()
        )
    );
    let overrides = ConfigOverrides {
        robot: Some("tools/robot".into()),
        ..Default::default()
    };
    let config = load(&project, &overrides).unwrap();
    assert_eq!(
        config.robot,
        project.join("tools/robot").to_string_lossy().into_owned()
    );
    let overrides = ConfigOverrides {
        python: Some("python3".into()),
        ..Default::default()
    };
    assert_eq!(
        load(&project, &overrides).unwrap().python.as_deref(),
        Some("python3")
    );
}
#[test]
fn robot_override_clears_configured_python() {
    let temp = tempfile::tempdir().unwrap();
    write(
        &temp.path().join("robotrun.toml"),
        "robot = 'configured'\npython = 'configured-python'\n",
    );
    let overrides = ConfigOverrides {
        robot: Some("overridden".into()),
        ..Default::default()
    };
    let config = load(temp.path(), &overrides).unwrap();
    assert_eq!(config.robot, "overridden");
    assert_eq!(config.python, None);
}
#[test]
fn python_override_replaces_configured_python_and_keeps_robot() {
    let temp = tempfile::tempdir().unwrap();
    write(
        &temp.path().join("robotrun.toml"),
        "robot = 'configured'\npython = 'configured-python'\n",
    );
    let overrides = ConfigOverrides {
        python: Some("overridden-python".into()),
        ..Default::default()
    };
    let config = load(temp.path(), &overrides).unwrap();
    assert_eq!(config.robot, "configured");
    assert_eq!(config.python.as_deref(), Some("overridden-python"));
}
#[test]
fn scalar_overrides_replace_configured_values() {
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    std::fs::create_dir(project.join("configured")).unwrap();
    std::fs::create_dir(project.join("overridden")).unwrap();
    write(
        &project.join("robotrun.toml"),
        "working_dir = 'configured'\noutput_dir = 'configured-out'\nicons = 'unicode'\naccent = 'red'\n",
    );
    let overrides = ConfigOverrides {
        working_dir: Some("overridden".into()),
        output_dir: Some("overridden-out".into()),
        icons: Some(IconStyle::Nerd),
        accent: Some(Accent::Cyan),
        ..Default::default()
    };
    let config = load(&project, &overrides).unwrap();
    assert_eq!(config.working_dir, Some(project.join("overridden")));
    assert_eq!(config.output_dir, project.join("overridden-out"));
    assert_eq!(config.icons, IconStyle::Nerd);
    assert_eq!(config.accent, Accent::Cyan);
    // Absent overrides keep the configured values.
    let config = load(&project, &ConfigOverrides::default()).unwrap();
    assert_eq!(config.working_dir, Some(project.join("configured")));
    assert_eq!(config.output_dir, project.join("configured-out"));
    assert_eq!(config.icons, IconStyle::Unicode);
    assert_eq!(config.accent, Accent::Red);
}
#[test]
fn list_overrides_extend_after_configured_values() {
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    write(
        &project.join("robotrun.toml"),
        "python_paths = ['configured']\nvariables = ['A:1']\nextra_args = ['--loglevel', 'DEBUG']\n",
    );
    let overrides = ConfigOverrides {
        python_paths: vec!["first".into(), "second".into()],
        variables: vec!["B:2".into()],
        extra_args: vec!["--splitlog".into()],
        ..Default::default()
    };
    let config = load(&project, &overrides).unwrap();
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
    let temp = tempfile::tempdir().unwrap();
    write(&temp.path().join("robotrun.toml"), "robot = 'project'\n");
    let explicit = temp.path().join("other.toml");
    write(&explicit, "robot = 'explicit'\n");
    let config = Config::load(temp.path(), Some(&explicit), &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "explicit");
}
#[test]
fn example_configuration_parses() {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../robotrun.example.toml");
    let temp = tempfile::tempdir().unwrap();
    let project = canonical(temp.path());
    let config = Config::load(&project, Some(&example), &ConfigOverrides::default()).unwrap();
    assert_eq!(config.robot, "robot");
    assert_eq!(config.python, None);
    assert_eq!(config.working_dir, Some(project.clone()));
    assert_eq!(config.output_dir, project.join(".robotrun/results"));
    assert_eq!(config.variables, ["ENV:local"]);
    assert_eq!(config.icons, IconStyle::Unicode);
    assert_eq!(config.accent, Accent::Default);
}
#[test]
fn unknown_key_is_an_error_naming_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("robotrun.toml");
    write(&path, "robto = 'typo'\n");
    let error = message(load(temp.path(), &ConfigOverrides::default()).unwrap_err());
    assert!(
        error.starts_with(&format!(
            "Invalid configuration {}",
            canonical(temp.path()).join("robotrun.toml").display()
        )),
        "{error}"
    );
    assert!(error.contains("unknown field `robto`"), "{error}");
}
#[test]
fn missing_explicit_config_is_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("missing.toml");
    let error = Config::load(temp.path(), Some(&missing), &ConfigOverrides::default()).unwrap_err();
    assert_eq!(
        message(error),
        format!("Configuration {} does not exist", missing.display())
    );
}
#[test]
fn missing_input_is_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("absent");
    let error = message(load(&missing, &ConfigOverrides::default()).unwrap_err());
    assert!(
        error.starts_with(&format!("Cannot open {}: ", missing.display())),
        "{error}"
    );
}
#[test]
fn invalid_working_directory_is_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let overrides = ConfigOverrides {
        working_dir: Some("absent".into()),
        ..Default::default()
    };
    let error = message(load(temp.path(), &overrides).unwrap_err());
    assert!(error.starts_with("Invalid working directory: "), "{error}");
    write(&temp.path().join("file"), "");
    let overrides = ConfigOverrides {
        working_dir: Some("file".into()),
        ..Default::default()
    };
    let error = message(load(temp.path(), &overrides).unwrap_err());
    assert_eq!(error, "Working directory must be a directory");
}
#[test]
fn icon_style_and_accent_parse_every_variant_like_toml() {
    fn check<T>(variants: &[&str], field: &str, get: fn(&Config) -> T)
    where
        T: std::str::FromStr<Err = anyhow::Error> + PartialEq + std::fmt::Debug,
    {
        let mut seen = Vec::new();
        for name in variants {
            let parsed: T = name.parse().unwrap();
            let config: Config = toml::from_str(&format!("{field} = {name:?}")).unwrap();
            assert_eq!(parsed, get(&config), "{name}");
            assert!(!seen.contains(&parsed), "{name} is a duplicate");
            seen.push(parsed);
        }
    }
    assert_eq!(IconStyle::VARIANTS, ["unicode", "nerd"]);
    assert_eq!(
        Accent::VARIANTS,
        [
            "default", "red", "green", "yellow", "blue", "magenta", "cyan"
        ]
    );
    check(IconStyle::VARIANTS, "icons", |config| config.icons);
    check(Accent::VARIANTS, "accent", |config| config.accent);
    assert_eq!("nerd".parse::<IconStyle>().unwrap(), IconStyle::Nerd);
    assert_eq!("cyan".parse::<Accent>().unwrap(), Accent::Cyan);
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
    use robotrun_core::environments::EnvSource;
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
    // The new fields are not keys of the project file.
    assert!(toml::from_str::<Config>("history_keep = 3").is_err());
    let parsed: Config = toml::from_str("robot = 'r'").unwrap();
    assert_eq!(parsed.history_keep, 100);
    assert!(parsed.environments.auto_detect);
}
#[test]
fn executable_overrides_and_the_loaded_file_are_recorded() {
    use robotrun_core::dirs::Dirs;
    let temp = tempfile::tempdir().unwrap();
    let none = load(temp.path(), &ConfigOverrides::default()).unwrap();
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
        assert!(load(temp.path(), &overrides).unwrap().executable_override);
    }
    let file = temp.path().join("robotrun.toml");
    write(&file, "robot = 'configured'\n");
    let dirs = Dirs {
        home: temp.path().into(),
        config_home: temp.path().join("config"),
        state_home: temp.path().join("state"),
    };
    let config = Config::load_with(temp.path(), None, &dirs, &ConfigOverrides::default()).unwrap();
    let loaded = config.file.unwrap();
    assert_eq!(loaded.text, "robot = 'configured'\n");
    assert!(loaded.path.ends_with("robotrun.toml"));
    assert_eq!(
        Config::resolve_path(None, &dirs),
        temp.path()
            .join("config")
            .join("robotrun")
            .join("config.toml")
    );
    assert_eq!(Config::resolve_path(Some(&file), &dirs), file);
}
