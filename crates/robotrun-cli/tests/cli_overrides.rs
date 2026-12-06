use clap::{Parser, error::ErrorKind};
use robotrun::cli::Cli;
use robotrun_core::config::{Accent, IconStyle};
use std::path::PathBuf;

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(std::iter::once("robotrun").chain(args.iter().copied())).unwrap()
}
fn error(args: &[&str]) -> ErrorKind {
    Cli::try_parse_from(std::iter::once("robotrun").chain(args.iter().copied()))
        .unwrap_err()
        .kind()
}

#[test]
fn every_flag_maps_to_config_overrides() {
    let cli = parse(&[
        "project",
        "--config",
        "custom.toml",
        "--robot",
        "my-robot",
        "--working-dir",
        "work",
        "--output-dir",
        "out",
        "--pythonpath",
        "lib",
        "--pythonpath",
        "more",
        "--variable",
        "A:1",
        "-v",
        "B:two words",
        "--robot-arg",
        "--loglevel",
        "--robot-arg=DEBUG",
        "--icons",
        "nerd",
        "--accent",
        "cyan",
    ]);
    assert_eq!(cli.path, PathBuf::from("project"));
    assert_eq!(cli.config, Some(PathBuf::from("custom.toml")));
    let overrides = cli.overrides();
    assert_eq!(overrides.robot.as_deref(), Some("my-robot"));
    assert_eq!(overrides.python, None);
    assert_eq!(overrides.working_dir, Some(PathBuf::from("work")));
    assert_eq!(overrides.output_dir, Some(PathBuf::from("out")));
    assert_eq!(
        overrides.python_paths,
        [PathBuf::from("lib"), PathBuf::from("more")]
    );
    assert_eq!(overrides.variables, ["A:1", "B:two words"]);
    assert_eq!(overrides.extra_args, ["--loglevel", "DEBUG"]);
    assert_eq!(overrides.icons, Some(IconStyle::Nerd));
    assert_eq!(overrides.accent, Some(Accent::Cyan));
}
#[test]
fn python_flag_maps_to_config_overrides() {
    let overrides = parse(&["--python", "python3"]).overrides();
    assert_eq!(overrides.python.as_deref(), Some("python3"));
    assert_eq!(overrides.robot, None);
}
#[test]
fn absent_flags_leave_overrides_empty() {
    let cli = parse(&[]);
    assert_eq!(cli.path, PathBuf::from("."));
    assert_eq!(cli.config, None);
    assert!(!cli.list && !cli.no_gitignore);
    assert_eq!((cli.tags.as_str(), cli.search.as_str()), ("", ""));
    let overrides = cli.overrides();
    assert_eq!(overrides.robot, None);
    assert_eq!(overrides.python, None);
    assert_eq!(overrides.working_dir, None);
    assert_eq!(overrides.output_dir, None);
    assert!(overrides.python_paths.is_empty());
    assert!(overrides.variables.is_empty());
    assert!(overrides.extra_args.is_empty());
    assert_eq!(overrides.icons, None);
    assert_eq!(overrides.accent, None);
}
#[test]
fn non_override_flags_stay_on_the_cli() {
    let cli = parse(&[
        "--list",
        "--no-gitignore",
        "--tags",
        "smoke AND NOT unstable",
        "--search",
        "tc0",
    ]);
    assert!(cli.list && cli.no_gitignore);
    assert_eq!(cli.tags, "smoke AND NOT unstable");
    assert_eq!(cli.search, "tc0");
}
#[test]
fn robot_conflicts_with_python() {
    assert_eq!(
        error(&["--robot", "robot", "--python", "python3"]),
        ErrorKind::ArgumentConflict
    );
    assert_eq!(
        error(&["--python", "python3", "--robot", "robot"]),
        ErrorKind::ArgumentConflict
    );
}
#[test]
fn icons_and_accent_accept_every_variant() {
    for name in IconStyle::VARIANTS {
        let icons = parse(&["--icons", name]).overrides().icons;
        assert_eq!(icons, Some(name.parse().unwrap()), "{name}");
    }
    for name in Accent::VARIANTS {
        let accent = parse(&["--accent", name]).overrides().accent;
        assert_eq!(accent, Some(name.parse().unwrap()), "{name}");
    }
    assert_eq!(parse(&["--icons", "nerd"]).icons, Some(IconStyle::Nerd));
    assert_eq!(parse(&["--accent", "cyan"]).accent, Some(Accent::Cyan));
}
#[test]
fn invalid_icons_and_accent_values_are_rejected() {
    assert_eq!(error(&["--icons", "bogus"]), ErrorKind::InvalidValue);
    assert_eq!(error(&["--icons", "Nerd"]), ErrorKind::InvalidValue);
    assert_eq!(error(&["--accent", "purple"]), ErrorKind::InvalidValue);
    assert_eq!(error(&["--accent", "Cyan"]), ErrorKind::InvalidValue);
}
