//! Opening a project: configuration, discovery, the environment check and the
//! saved state, each on its own engine. `main` opens the first project with it
//! and the window opens another one when the user switches test suites.
use crate::bridge::Bridge;
use anyhow::Result;
use robotrun_core::{
    config::{Config, ConfigOverrides},
    dirs::Dirs,
    session::{Restore, Session},
    startup,
};
use std::path::{Path, PathBuf};

/// What every project of this window is opened with (the command line).
#[derive(Clone, Debug)]
pub struct Launch {
    pub dirs: Dirs,
    /// `--config`.
    pub config: Option<PathBuf>,
    pub respect_gitignore: bool,
    /// `--robot`, `--python`, `--output-dir`.
    pub overrides: ConfigOverrides,
}

/// A project ready for the window: its session, what to restore into it, and
/// the engine (with its event receiver) that runs it.
pub struct Opened {
    pub session: Session,
    pub restore: Restore,
    pub bridge: Bridge,
}

impl Launch {
    /// The overrides for opening with `python` (a profile's interpreter),
    /// which replaces `--python`/`--robot`; `None` keeps the command line's.
    pub fn overrides_for(&self, python: Option<&Path>) -> ConfigOverrides {
        let mut overrides = self.overrides.clone();
        if let Some(python) = python {
            overrides.python = Some(python.display().to_string());
            overrides.robot = None;
        }
        overrides
    }

    /// Open `path` (blocking: discovery walks the folder). Call it off the
    /// UI thread once the window is open.
    pub fn open(&self, path: &Path, python: Option<&Path>) -> Result<Opened> {
        let overrides = self.overrides_for(python);
        let config = Config::load_with(path, self.config.as_deref(), &self.dirs, &overrides)?;
        let bridge = Bridge::start()?;
        let respect_gitignore = self.respect_gitignore;
        let project = bridge.block_on(async {
            let mut project = startup::discover(path, respect_gitignore).await?;
            // With discovery, `robot.command` is a fallback checked by the session.
            if !startup::discovery_picks_environment(&config) {
                startup::check_environment(&config, &mut project).await;
            }
            anyhow::Ok(project)
        })?;
        // Project state and the run history (ADR 0002): read before it shows.
        let mut restore = startup::restore(&project, &config, &self.dirs);
        if startup::discovery_picks_environment(&config) {
            restore.command_warning = bridge.block_on(startup::command_warning(&config));
        }
        let session = Session::new(project, config, respect_gitignore);
        Ok(Opened {
            session,
            restore,
            bridge,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_profile_interpreter_replaces_the_command_line_executable() {
        let launch = Launch {
            dirs: Dirs::from_env(),
            config: None,
            respect_gitignore: true,
            overrides: ConfigOverrides {
                robot: Some("robot7".into()),
                output_dir: Some("out".into()),
                ..Default::default()
            },
        };
        let kept = launch.overrides_for(None);
        assert_eq!(kept.robot.as_deref(), Some("robot7"));
        let replaced = launch.overrides_for(Some(Path::new("/venv/bin/python")));
        assert_eq!(replaced.robot, None);
        assert_eq!(replaced.python.as_deref(), Some("/venv/bin/python"));
        assert_eq!(replaced.output_dir, Some(PathBuf::from("out")));
    }
}
