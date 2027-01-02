//! Project opening shared by every front-end.
use crate::{
    config::{Config, resolve_history_dir},
    dirs::Dirs,
    discovery,
    environments::DiscoveryInput,
    execution::runner,
    model::Project,
    protocol::Notice,
    session::Restore,
    state::StateStore,
    sys,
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

/// Whether environment discovery picks what runs use: no `--python`/`--robot`
/// (`executable_override`) and `[environments]` asks for a discovery.
///
/// Then a front end does not add `check_environment`'s outcome to
/// `Project::warnings`: the configured `robot.command` is only the last
/// fallback, and a warning about it would be misleading while a discovered
/// environment runs everything (`robot: command not found` next to a project
/// `.venv` with Robot). It passes `command_warning` in `Restore` instead; the
/// session shows it only if resolution falls back to `robot.command`, and
/// checks every discovered environment it resolves itself.
pub fn discovery_picks_environment(config: &Config) -> bool {
    let environments = &config.environments;
    !config.executable_override
        && (environments.auto_detect || !environments.search_paths.is_empty())
}

/// Why `robot.command` (or `--python -m robot`) may not run, for
/// `Restore::command_warning`.
pub async fn command_warning(config: &Config) -> Option<String> {
    runner::check_environment(config)
        .await
        .err()
        .map(|error| error.to_string())
}

/// Adds a failed environment probe to `project.warnings`. Front ends call it
/// when `discovery_picks_environment` is false, `command_warning` otherwise.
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
    // Without a known home the state would land below the current directory.
    let known = Dirs::known(store.path());
    let (state, state_warning) = if known {
        store.load()
    } else {
        let unread = if Dirs::known(&dirs.config_file()) {
            ""
        } else {
            " and the configuration file is not read"
        };
        (Default::default(), Some(format!("{NO_HOME}{unread}")))
    };
    let project_dir = project_dir(&project.root);
    let mut notices: Vec<_> = ignored_project_config(&project.root, config)
        .into_iter()
        .collect();
    let results_dir = (state.results_dir.as_deref())
        .filter(|_| !config.output_dir_override)
        .and_then(|dir| {
            let working_dir = config.working_dir.as_deref().unwrap_or(&project_dir);
            resolve_history_dir(Path::new(dir), &project_dir, working_dir, dirs)
                .map_err(|error| {
                    notices.push(Notice::ResultsDirInvalid {
                        error: format!("{error:#}"),
                    });
                })
                .ok()
        });
    let environments = &config.environments;
    let discovery = (environments.auto_detect || !environments.search_paths.is_empty())
        .then(|| DiscoveryInput::from_env(&project_dir, environments, dirs));
    Restore {
        state_path: known.then(|| store.path().to_path_buf()),
        state,
        state_warning,
        discovery,
        notices,
        results_dir,
        // Filled by the front end (async): `command_warning`.
        command_warning: None,
        // Runs a previous RobotRun left are found and adopted (ADR 0003 D5).
        live_runs: true,
    }
}

/// The state warning when no absolute home directory is known.
const NO_HOME: &str =
    "no home directory is known (HOME is unset or relative): project state is not remembered";

/// `ProjectConfigIgnored` when the project directory of `root` holds a
/// `robotrun.toml` (no longer read, ADR 0002 D1) that was not passed as `--config`.
pub fn ignored_project_config(root: &Path, config: &Config) -> Option<Notice> {
    let path = project_dir(root).join("robotrun.toml");
    if !path.is_file() {
        return None;
    }
    let canonical = |path: &Path| sys::canonicalize(path).ok();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_picks_the_environment_unless_the_cli_or_the_config_says_otherwise() {
        let mut config = Config::default();
        assert!(discovery_picks_environment(&config));
        config.executable_override = true;
        assert!(
            !discovery_picks_environment(&config),
            "--python/--robot win"
        );
        config.executable_override = false;
        config.environments.auto_detect = false;
        assert!(!discovery_picks_environment(&config), "nothing to discover");
        config.environments.search_paths = vec![PathBuf::from("/envs")];
        assert!(discovery_picks_environment(&config));
    }

    #[tokio::test]
    async fn the_command_warning_is_the_failed_check() {
        let config = Config {
            robot: "robotrun-nonexistent-engine-9c2a".into(),
            ..Default::default()
        };
        let warning = command_warning(&config).await.expect("a warning");
        assert!(warning.contains("Cannot launch"), "{warning}");
    }
}
