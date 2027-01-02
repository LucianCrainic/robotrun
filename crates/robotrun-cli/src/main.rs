// The engine and the desktop app also run on Windows (ADR 0004).
#[cfg(not(unix))]
compile_error!("The robotrun terminal app supports Linux and macOS only");

use anyhow::Result;
use clap::Parser;
use robotrun::{
    app::plural,
    cli::{Cli, shown},
    config::{self, TuiConfig},
    ui::Interrupted,
};
use robotrun_core::{config::Config, dirs::Dirs, filter::Filter, model::Project, startup};
use std::{
    io::{IsTerminal, Write},
    time::Duration,
};

/// How long the runtime waits for blocking work (a stuck discovery or
/// history read) once the session has ended: `abort_all` cannot stop
/// `spawn_blocking` jobs, so quitting must not wait for them without limit.
const RUNTIME_GRACE: Duration = Duration::from_secs(1);

fn main() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    // `run` returns after `Engine::shutdown`: the run is reaped, the state saved.
    let result = runtime.block_on(run());
    runtime.shutdown_timeout(RUNTIME_GRACE);
    // A terminating signal ended the session: exit with the conventional status.
    if let Err(error) = &result
        && let Some(Interrupted(signal)) = error.downcast_ref::<Interrupted>()
    {
        std::process::exit(128 + signal);
    }
    result
}

/// One line for each test of `--list`.
fn print_tests(project: &Project, matching: &[usize], terminal: bool) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    for &index in matching {
        let test = &project.tests[index];
        let tags: Vec<_> = (test.tags.iter()).map(|tag| shown(tag, terminal)).collect();
        writeln!(
            out,
            "{}.{}\t{}:{}\t{}",
            shown(&test.suite_name, terminal),
            shown(&test.name, terminal),
            shown(&test.path.display().to_string(), terminal),
            test.start_line,
            tags.join(", ")
        )?;
    }
    out.flush()
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let dirs = Dirs::from_env();
    let config_path = Config::resolve_path(cli.config.as_deref(), &dirs);
    if cli.init_config {
        // Without a known home the default path would be relative to the
        // current directory; write only where the user said.
        anyhow::ensure!(
            cli.config.is_some() || Dirs::known(&config_path),
            "No home directory is known (HOME is unset); pass --config <file> to choose where to write"
        );
        config::init_config(&config_path, cli.force)?;
        println!("{}", config_path.display());
        return Ok(());
    }
    // Every configuration error ends here, before discovery and before the
    // terminal is touched.
    let config = Config::load_with(&cli.path, cli.config.as_deref(), &dirs, &cli.overrides())?;
    let tui = TuiConfig::load(&config, cli.icons, cli.accent)?;
    if cli.print_config {
        print!("{}", config::print_config(&config, &tui, &config_path));
        return Ok(());
    }
    let respect_gitignore = !cli.no_gitignore;
    let mut project = startup::discover(&cli.path, respect_gitignore).await?;
    let filter = Filter {
        search: cli.search.clone(),
        expression: cli.tags.clone(),
        ..Default::default()
    };
    let compiled = filter.compile()?;
    if cli.list {
        // Names, paths, tags and warnings can hold control characters: on a
        // terminal they are escaped; piped, the bytes stay as they are.
        let terminal = std::io::stdout().is_terminal();
        let matching = compiled.matching(&project);
        match print_tests(&project, &matching, terminal) {
            // The reader has what it wanted, as in `robotrun --list | head`.
            Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => {}
            printed => printed?,
        }
        let terminal = std::io::stderr().is_terminal();
        for warning in &project.warnings {
            eprintln!("warning: {}", shown(warning, terminal));
        }
        let (tests, suites) = (project.tests.len(), project.suites.len());
        let filtered = !cli.search.is_empty() || !cli.tags.is_empty();
        let matched = if filtered {
            format!("{} of ", matching.len())
        } else {
            String::new()
        };
        eprintln!(
            "{matched}{tests} test{} in {suites} suite{}; discovery {:.2} ms",
            plural(tests),
            plural(suites),
            project.discovery_elapsed.as_secs_f64() * 1000.0
        );
        return Ok(());
    }
    anyhow::ensure!(
        std::io::stdout().is_terminal(),
        "RobotRun needs a terminal to show its interface. To print the tests instead, add --list"
    );
    // With discovery, `robot.command` is a fallback: `ui::run_with_filter`
    // hands its check to the session instead (`Restore::command_warning`).
    if !startup::discovery_picks_environment(&config) {
        startup::check_environment(&config, &mut project).await;
    }
    // Initial CLI filters use the same validated state as the interactive builder.
    robotrun::app::run_with_filter(project, config, tui, respect_gitignore, filter).await
}
