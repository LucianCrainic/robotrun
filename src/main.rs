use anyhow::{Context, Result};
use clap::Parser;
use robotrun::{cli::Cli, config::Config, discovery, execution::runner, filter::Filter};

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let config = Config::load(&cli)?;
    let path = cli.path.clone();
    let respect_gitignore = !cli.no_gitignore;
    let mut project =
        tokio::task::spawn_blocking(move || discovery::discover(&path, respect_gitignore))
            .await
            .context("Discovery task failed")??;
    if project.tests.is_empty() {
        anyhow::bail!(
            "No executable tests discovered in {}. Resource and initialization files are not test suites. Use --no-gitignore to include ignored suites.",
            project.root.display()
        );
    }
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
    if let Err(error) = runner::check_environment(&config).await {
        project.warnings.push(error.to_string());
    }
    // Initial CLI filters use the same validated state as the interactive builder.
    robotrun::app::run_with_filter(project, config, respect_gitignore, filter).await
}
