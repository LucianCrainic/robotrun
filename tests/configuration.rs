use clap::Parser;
use robotrun::{cli::Cli, config::Config};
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
    let cli = Cli::parse_from([
        "robotrun",
        temp.path().to_str().unwrap(),
        "--robot",
        "overridden",
        "--variable",
        "KEY:one two",
    ]);
    let config = Config::load(&cli).unwrap();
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
    let path = temp.path().to_str().unwrap();
    let cli = Cli::parse_from([
        "robotrun",
        path,
        "--config",
        temp.path().join("missing.toml").to_str().unwrap(),
    ]);
    assert!(Config::load(&cli).is_err());
    std::fs::write(temp.path().join("robotrun.toml"), "robto = 'typo'").unwrap();
    let cli = Cli::parse_from(["robotrun", path]);
    assert!(Config::load(&cli).is_err());
}
