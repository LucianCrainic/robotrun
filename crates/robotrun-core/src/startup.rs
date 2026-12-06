//! Project opening shared by every front-end.
use crate::{
    config::Config, dirs::Dirs, discovery, environments::DiscoveryInput, execution::runner,
    model::Project, protocol::Notice, session::Restore, state::StateStore,
};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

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

/// What a front-end passes to `Session::restore` for `project`: the project's
/// state file (`dirs`), environment discovery when `[environments]` asks for
/// any, and the startup notices (`ProjectConfigIgnored`).
pub fn restore(project: &Project, config: &Config, dirs: &Dirs) -> Restore {
    let store = StateStore::for_project(dirs, &project.root);
    let (state, state_warning) = store.load();
    let environments = &config.environments;
    let discovery = (environments.auto_detect || !environments.search_paths.is_empty())
        .then(|| DiscoveryInput::from_env(&project_dir(&project.root), environments, dirs));
    Restore {
        state_path: Some(store.path().to_path_buf()),
        state,
        state_warning,
        discovery,
        notices: ignored_project_config(&project.root, config)
            .into_iter()
            .collect(),
    }
}

/// `ProjectConfigIgnored` when the project directory of `root` holds a
/// `robotrun.toml` (no longer read, ADR 0002 D1) that was not passed as `--config`.
pub fn ignored_project_config(root: &Path, config: &Config) -> Option<Notice> {
    let path = project_dir(root).join("robotrun.toml");
    if !path.is_file() {
        return None;
    }
    let canonical = |path: &Path| path.canonicalize().ok();
    let loaded = (config.file.as_ref()).is_some_and(|file| {
        canonical(&file.path).is_some() && canonical(&file.path) == canonical(&path)
    });
    (!loaded).then_some(Notice::ProjectConfigIgnored { path })
}

/// The directory of a project opened as a directory or as one suite file.
fn project_dir(root: &Path) -> PathBuf {
    if root.is_file() {
        root.parent()
            .map_or_else(|| root.to_path_buf(), Path::to_path_buf)
    } else {
        root.to_path_buf()
    }
}
