use anyhow::Result;
use clap::Parser;
use robotrun::{
    cli::Cli,
    config::{self, TuiConfig},
};
use robotrun_core::{config::Config, dirs::Dirs, filter::Filter, startup};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let dirs = Dirs::from_env();
    let config_path = Config::resolve_path(cli.config.as_deref(), &dirs);
    if cli.init_config {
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
        for index in compiled.matching(&project) {
            let test = &project.tests[index];
            println!(
                "{}\t{}:{}\t{}",
                format_args!("{}.{}", test.suite_name, test.name),
                test.path.display(),
                test.start_line,
                test.tags.join(", ")
            );
        }
        for warning in &project.warnings {
            eprintln!("warning: {warning}");
        }
        eprintln!(
            "{} tests in {} suites; discovery {:.2} ms",
            project.tests.len(),
            project.suites.len(),
            project.discovery_elapsed.as_secs_f64() * 1000.0
        );
        return Ok(());
    }
    // With discovery, `robot.command` is a fallback: `ui::run_with_filter`
    // hands its check to the session instead (`Restore::command_warning`).
    if !startup::discovery_picks_environment(&config) {
        startup::check_environment(&config, &mut project).await;
    }
    // Initial CLI filters use the same validated state as the interactive builder.
    robotrun::app::run_with_filter(project, config, tui, respect_gitignore, filter).await
}
