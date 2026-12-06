//! Project opening shared by every front-end.
use crate::{config::Config, discovery, execution::runner, model::Project};
use anyhow::{Context, Result};
use std::path::Path;

/// Discovery on a blocking worker; errors when nothing executable was found.
pub async fn discover(path: &Path, respect_gitignore: bool) -> Result<Project> {
    let path = path.to_path_buf();
    let project =
        tokio::task::spawn_blocking(move || discovery::discover(&path, respect_gitignore))
            .await
            .context("Discovery task failed")??;
    if project.tests.is_empty() {
        anyhow::bail!(
            "No executable tests discovered in {}. Resource and initialization files are not test suites. Use --no-gitignore to include ignored suites.",
            project.root.display()
        );
    }
    Ok(project)
}

/// Adds a failed environment probe to `project.warnings`.
pub async fn check_environment(config: &Config, project: &mut Project) {
    if let Err(error) = runner::check_environment(config).await {
        project.warnings.push(error.to_string());
    }
}
