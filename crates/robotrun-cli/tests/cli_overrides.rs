use clap::{Parser, error::ErrorKind};
use robotrun::{
    cli::Cli,
    config::{Ansi, Colors, Layout, Notify, Primary, Rgb, TuiConfig, print_config},
};
use robotrun_core::{
    config::{Accent, Config, ConfigFile, DEFAULT_FILE, IconStyle},
    tree::SortBy,
};
use std::path::{Path, PathBuf};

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
    assert_eq!(cli.icons, Some(IconStyle::Nerd));
    assert_eq!(cli.accent, Some(Accent::Cyan));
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
    assert_eq!(cli.icons, None);
    assert_eq!(cli.accent, None);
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
        let icons = parse(&["--icons", name]).icons;
        assert_eq!(icons, Some(name.parse().unwrap()), "{name}");
    }
    for name in Accent::VARIANTS {
        let accent = parse(&["--accent", name]).accent;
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

// ---- ADR 0002: configuration commands and `[tui]` ----

#[test]
fn configuration_command_flags_parse_and_combine_sensibly() {
    let cli = parse(&[]);
    assert!(!cli.init_config && !cli.force && !cli.print_config);
    let cli = parse(&["--init-config", "--force", "--config", "x.toml"]);
    assert!(cli.init_config && cli.force);
    assert_eq!(cli.config, Some(PathBuf::from("x.toml")));
    assert!(parse(&["--print-config", "--icons", "nerd"]).print_config);
    assert_eq!(
        error(&["--force"]),
        ErrorKind::MissingRequiredArgument,
        "--force only applies to --init-config"
    );
    assert_eq!(
        error(&["--init-config", "--print-config"]),
        ErrorKind::ArgumentConflict
    );
    assert_eq!(
        error(&["--init-config", "--list"]),
        ErrorKind::ArgumentConflict
    );
    assert_eq!(
        error(&["--print-config", "--list"]),
        ErrorKind::ArgumentConflict
    );
}
/// A configuration loaded from `text` at a fixed path (no file I/O).
fn loaded(text: &str) -> Config {
    let table: toml::Table = toml::from_str(text).unwrap();
    Config {
        frontends: table
            .into_iter()
            .filter_map(|(name, value)| match value {
                toml::Value::Table(table) if name == "tui" => Some((name, table)),
                _ => None,
            })
            .collect(),
        file: Some(ConfigFile {
            path: PathBuf::from("/cfg/config.toml"),
            text: text.into(),
        }),
        ..Config::default()
    }
}
#[test]
fn tui_config_reads_every_key_and_flags_override_icons_and_accent() {
    let config = loaded(
        "[robot]\ncommand = 'robot'\n[tui]\nicons = 'nerd'\naccent = 'red'\nlayout = 'stacked'\nsplit = 30\nshow_durations = false\nslow_test_secs = 2\nsyntax_highlighting = false\nfollow_running = false\nmouse = true\nnotify = 'osc'\nsort = 'natural'\nsort_descending = true\ndirectories_first = false\n[tui.colors.primary]\nbackground = '#282828'\n[tui.colors.bright]\nblack = '0x928374'\n",
    );
    let expected = TuiConfig {
        icons: IconStyle::Nerd,
        accent: Accent::Red,
        layout: Layout::Stacked,
        split: 30,
        show_durations: false,
        slow_test_secs: 2.0,
        syntax_highlighting: false,
        follow_running: false,
        mouse: true,
        notify: Notify::Osc,
        sort: SortBy::Natural,
        sort_descending: true,
        directories_first: false,
        colors: Colors {
            primary: Primary {
                background: Some(Rgb(0x28, 0x28, 0x28)),
                ..Primary::default()
            },
            bright: Ansi {
                black: Some(Rgb(0x92, 0x83, 0x74)),
                ..Ansi::default()
            },
            ..Colors::default()
        },
    };
    assert_eq!(TuiConfig::load(&config, None, None).unwrap(), expected);
    assert_eq!(
        TuiConfig::load(&config, Some(IconStyle::Unicode), Some(Accent::Cyan)).unwrap(),
        TuiConfig {
            icons: IconStyle::Unicode,
            accent: Accent::Cyan,
            ..expected.clone()
        }
    );
    // Without a file, the raw table; without either, the defaults.
    let raw = Config {
        file: None,
        ..config
    };
    assert_eq!(TuiConfig::load(&raw, None, None).unwrap(), expected);
    assert_eq!(
        TuiConfig::load(&Config::default(), Some(IconStyle::Nerd), None).unwrap(),
        TuiConfig {
            icons: IconStyle::Nerd,
            ..TuiConfig::default()
        }
    );
    for (name, layout) in [
        ("split", Layout::Split),
        ("stacked", Layout::Stacked),
        ("explorer", Layout::Explorer),
        ("detail", Layout::Detail),
    ] {
        let config = loaded(&format!("[tui]\nlayout = {name:?}\n"));
        assert_eq!(TuiConfig::load(&config, None, None).unwrap().layout, layout);
    }
}
#[test]
fn the_default_file_holds_the_default_tui_section() {
    assert_eq!(
        TuiConfig::load(&loaded(DEFAULT_FILE), None, None).unwrap(),
        TuiConfig::default()
    );
    let defaults = TuiConfig::default();
    assert_eq!((defaults.split, defaults.layout), (42, Layout::Split));
    assert!(defaults.show_durations && defaults.follow_running && !defaults.mouse);
}
#[test]
fn tui_config_errors_name_file_line_and_key() {
    let cases = [
        (
            "[robot]\n\n[tui]\nicon = 'nerd'\n",
            "/cfg/config.toml:4: [tui].icon: unknown field `icon`, expected one of `icons`, `accent`, `layout`, `split`, `show_durations`, `slow_test_secs`, `syntax_highlighting`, `follow_running`, `mouse`, `notify`, `sort`, `sort_descending`, `directories_first`, `colors`",
        ),
        (
            "[tui]\nsplit = 80\n",
            "/cfg/config.toml:2: [tui].split: split must be 25 to 75 (percent), not 80",
        ),
        (
            "[tui]\nsplit = 24\n",
            "/cfg/config.toml:2: [tui].split: split must be 25 to 75 (percent), not 24",
        ),
        (
            "[tui]\nsplit = 'wide'\n",
            "/cfg/config.toml:2: [tui].split: invalid type: string \"wide\", expected i64",
        ),
        (
            "[tui]\nlayout = 'tabs'\n",
            "/cfg/config.toml:2: [tui].layout: unknown variant `tabs`, expected one of `split`, `stacked`, `explorer`, `detail`",
        ),
        (
            "[tui]\naccent = 'purple'\n",
            "/cfg/config.toml:2: [tui].accent: unknown variant `purple`, expected one of `default`, `red`, `green`, `yellow`, `blue`, `magenta`, `cyan`, `mono`",
        ),
        (
            "[tui]\nslow_test_secs = -1.0\n",
            "/cfg/config.toml:2: [tui].slow_test_secs: expected a number of seconds of 0 or more, not -1",
        ),
        (
            "[tui]\nmouse = 1\n",
            "/cfg/config.toml:2: [tui].mouse: invalid type: integer `1`, expected a boolean",
        ),
        (
            "[tui]\nsort = 'size'\n",
            "/cfg/config.toml:2: [tui].sort: unknown variant `size`, expected one of `natural`, `lexical`, `modified`",
        ),
        (
            "[tui]\nnotify = 'desktop'\n",
            "/cfg/config.toml:2: [tui].notify: unknown variant `desktop`, expected one of `off`, `bell`, `osc`",
        ),
    ];
    for (text, expected) in cases {
        let error = TuiConfig::load(&loaded(text), None, None).unwrap_err();
        assert_eq!(
            format!("{error:#}"),
            format!("Invalid configuration {expected}"),
            "{text:?}"
        );
    }
    // The split bounds themselves are accepted.
    for split in [25, 75] {
        let config = loaded(&format!("[tui]\nsplit = {split}\n"));
        assert_eq!(TuiConfig::load(&config, None, None).unwrap().split, split);
    }
}
#[test]
fn print_config_shows_the_source_and_the_effective_tui_section() {
    let config = loaded("[tui]\nicons = 'nerd'\n[gui]\nzoom = 2\n");
    let tui = TuiConfig::load(&config, None, Some(Accent::Blue)).unwrap();
    let printed = print_config(&config, &tui, Path::new("/ignored.toml"));
    assert!(
        printed.starts_with("# /cfg/config.toml\n[robot]\n"),
        "{printed}"
    );
    let table: toml::Table = toml::from_str(&printed).unwrap();
    let printed_tui: TuiConfig = table["tui"].clone().try_into().unwrap();
    assert_eq!(printed_tui, tui);
    assert_eq!(printed_tui.accent, Accent::Blue);
    let defaults = print_config(
        &Config::default(),
        &TuiConfig::default(),
        Path::new("/home/me/.config/robotrun/config.toml"),
    );
    assert!(
        defaults.starts_with(&format!(
            "# built-in defaults ({} does not exist)\n",
            Path::new("/home/me/.config/robotrun/config.toml").display()
        )),
        "{defaults}"
    );
}

#[test]
fn a_bad_color_names_its_file_line_and_key() {
    let config = loaded("[tui.colors.normal]\nred = 'crimson'\n");
    let error = TuiConfig::load(&config, None, None)
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with("Invalid configuration /cfg/config.toml:2: [tui].colors.normal.red: "),
        "{error}"
    );
    assert!(error.contains("\"#rrggbb\""), "{error}");
}
