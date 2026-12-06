use anyhow::Result;
use clap::Parser;
use robotrun::cli::Cli;
use robotrun_core::{config::Config, filter::Filter, startup};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = Config::load(&cli.path, cli.config.as_deref(), &cli.overrides())?;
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
    startup::check_environment(&config, &mut project).await;
    // Initial CLI filters use the same validated state as the interactive builder.
    robotrun::app::run_with_filter(project, config, respect_gitignore, filter).await
}
