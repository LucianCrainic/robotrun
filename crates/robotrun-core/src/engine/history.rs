//! History effects: `ScanHistory`, `ResolveResultsDir`, `LoadRun`, `RecordRun`, `UpdateRunMeta`,
//! `DeleteRuns` (ADR 0002 D5). The engine stamps the wall-clock start of
//! `RecordRun`; `Session` never reads the clock.
//!
//! Every effect is one blocking job that always answers: a failure, even a
//! panic, becomes the event's error. Sidecar writes of one run directory
//! (`RecordRun`, `UpdateRunMeta`) land in the order they were requested, like
//! `SaveState`: each takes a sequence number, writes under the directory's
//! lock, and is skipped when a later write has already landed (it then reads
//! back what that later write left).
use super::Job;
use crate::{
    config::resolve_history_dir,
    dirs::Dirs,
    execution::{live, results},
    history::{self, HistoryEntry, RunMeta, SIDECAR_FORMAT},
    protocol::{CoreEvent, Effect},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Engine-side history state.
#[derive(Debug, Default)]
pub(super) struct History {
    /// Per run directory: the sequence number of the last sidecar written.
    sidecars: HashMap<PathBuf, Arc<Mutex<u64>>>,
    next: u64,
}

/// One sidecar write's place in its directory's order.
struct Ticket {
    sequence: u64,
    written: Arc<Mutex<u64>>,
}

impl Ticket {
    /// Run `write` under the directory's lock unless a later write landed,
    /// then `read` back what is on disk (still under the lock).
    fn write<T>(
        self,
        write: impl FnOnce() -> Result<()>,
        read: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let mut written = self
            .written
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if *written < self.sequence {
            write()?;
            *written = self.sequence;
        }
        read()
    }
}

impl History {
    /// The jobs that carry out one history effect.
    pub(super) fn start(&mut self, effect: Effect) -> Vec<Job> {
        let job = match effect {
            Effect::ScanHistory { dir } => blocking(
                move || CoreEvent::HistoryScanned(history::scan(&dir).map_err(text)),
                |error| CoreEvent::HistoryScanned(Err(error)),
            ),
            Effect::ResolveResultsDir {
                dir,
                project_dir,
                working_dir,
            } => {
                let failed_dir = dir.clone();
                blocking(
                    move || CoreEvent::ResultsDirResolved {
                        result: results_dir(&dir, &project_dir, &working_dir).map_err(text),
                        dir,
                    },
                    move |error| CoreEvent::ResultsDirResolved {
                        dir: failed_dir,
                        result: Err(error),
                    },
                )
            }
            Effect::LoadRun { id, output } => {
                let failed_id = id.clone();
                blocking(
                    move || CoreEvent::RunLoaded {
                        id,
                        results: results::parse_file(&output).map_err(text),
                    },
                    move |error| CoreEvent::RunLoaded {
                        id: failed_id,
                        results: Err(error),
                    },
                )
            }
            Effect::RecordRun { dir, meta } => {
                let id = id_of(&dir);
                let failed_id = id.clone();
                let ticket = self.ticket(&dir);
                blocking(
                    move || CoreEvent::RunRecorded {
                        id,
                        result: record(&dir, *meta, SystemTime::now(), ticket).map_err(text),
                    },
                    move |error| CoreEvent::RunRecorded {
                        id: failed_id,
                        result: Err(error),
                    },
                )
            }
            Effect::UpdateRunMeta { dir, meta } => {
                let id = id_of(&dir);
                let failed_id = id.clone();
                let ticket = self.ticket(&dir);
                blocking(
                    move || CoreEvent::RunMetaUpdated {
                        id,
                        result: update(&dir, &meta, ticket).map_err(text),
                    },
                    move |error| CoreEvent::RunMetaUpdated {
                        id: failed_id,
                        result: Err(error),
                    },
                )
            }
            Effect::DeleteRuns { runs, prune } => {
                let failed: Vec<String> = runs.iter().map(|(id, _)| id.clone()).collect();
                blocking(
                    move || delete(runs, prune),
                    move |error| CoreEvent::RunsDeleted {
                        ids: vec![],
                        errors: failed.iter().map(|id| format!("{id}: {error}")).collect(),
                        prune,
                    },
                )
            }
            _ => return vec![],
        };
        vec![job]
    }

    /// The next place in `dir`'s sidecar write order.
    fn ticket(&mut self, dir: &Path) -> Ticket {
        self.next += 1;
        Ticket {
            sequence: self.next,
            written: self.sidecars.entry(dir.to_owned()).or_default().clone(),
        }
    }
}

/// Where the results folder `dir` is. It need not exist yet, but a file in
/// its place would only fail once a run starts.
fn results_dir(dir: &str, project_dir: &Path, working_dir: &Path) -> Result<PathBuf> {
    let resolved =
        resolve_history_dir(Path::new(dir), project_dir, working_dir, &Dirs::from_env())?;
    if let Some(file) = (resolved.ancestors()).find(|path| path.exists() && !path.is_dir()) {
        bail!("{} is a file, not a folder", file.display());
    }
    Ok(resolved)
}

/// One blocking job whose panic is reported through `failed`.
fn blocking(
    work: impl FnOnce() -> CoreEvent + Send + 'static,
    failed: impl FnOnce(String) -> CoreEvent + Send + 'static,
) -> Job {
    Box::pin(async move {
        vec![match tokio::task::spawn_blocking(work).await {
            Ok(event) => event,
            Err(error) => failed(format!("History task failed: {error}")),
        }]
    })
}

fn text(error: anyhow::Error) -> String {
    format!("{error:#}")
}

fn id_of(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Stamp the start (`now` − elapsed), write the sidecar and re-read the entry.
fn record(dir: &Path, mut meta: RunMeta, now: SystemTime, ticket: Ticket) -> Result<HistoryEntry> {
    // A known start (an adopted run's, from its manifest) is kept.
    if meta.start_unix_ms == 0 {
        let elapsed = Duration::from_millis(meta.elapsed_ms.unwrap_or_default());
        let start = now.checked_sub(elapsed).unwrap_or(now);
        meta.start_unix_ms = start
            .duration_since(UNIX_EPOCH)
            .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
            .unwrap_or_default();
    }
    meta.start = history::utc_rfc3339(UNIX_EPOCH + Duration::from_millis(meta.start_unix_ms));
    if meta.format == 0 {
        meta.format = SIDECAR_FORMAT;
    }
    ticket.write(
        || {
            meta.pinned |= history::is_pinned(dir);
            history::write_meta(dir, &meta)?;
            // Recorded: the run is no longer live (ADR 0003 D3).
            live::remove_live_files(dir);
            Ok(())
        },
        || history::read_entry(dir).with_context(|| format!("Cannot read back {}", dir.display())),
    )
}

fn update(dir: &Path, meta: &RunMeta, ticket: Ticket) -> Result<RunMeta> {
    if !dir.is_dir() {
        bail!("Run directory {} no longer exists", dir.display());
    }
    ticket.write(
        || history::write_meta(dir, meta),
        || history::read_meta(dir)?.with_context(|| format!("Cannot read back {}", dir.display())),
    )
}

fn delete(runs: Vec<(String, PathBuf)>, prune: bool) -> CoreEvent {
    let mut ids = vec![];
    let mut errors = vec![];
    for (id, dir) in runs {
        let removed = deletable(&id, &dir).and_then(|()| {
            std::fs::remove_dir_all(&dir)
                .with_context(|| format!("Cannot delete {}", dir.display()))
        });
        match removed {
            Ok(()) => ids.push(id),
            Err(error) => errors.push(format!("{id}: {error:#}")),
        }
    }
    CoreEvent::RunsDeleted { ids, errors, prune }
}

/// Only a real run directory is deleted, pruned or not: the directory named
/// `id` (not a link), named like the runs robotrun creates
/// (`history::is_run_dir_name`).
fn deletable(id: &str, dir: &Path) -> Result<()> {
    if id.is_empty() || dir.file_name().and_then(|name| name.to_str()) != Some(id) {
        bail!("{} is not the run directory {id:?}", dir.display());
    }
    if dir
        .parent()
        .is_none_or(|parent| parent.as_os_str().is_empty())
    {
        bail!("{} has no history directory", dir.display());
    }
    let metadata =
        std::fs::symlink_metadata(dir).with_context(|| format!("Cannot read {}", dir.display()))?;
    if !metadata.is_dir() {
        bail!("{} is not a directory", dir.display());
    }
    if !history::is_run_dir_name(id) {
        bail!(
            "{} is not named like a robotrun run directory",
            dir.display()
        );
    }
    // Maybe another RobotRun's: Robot still writes there.
    if live::running(dir).is_some() {
        bail!("The run is still in progress");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::SIDECAR;

    #[test]
    fn only_run_directories_are_deletable() {
        let temp = tempfile::tempdir().unwrap();
        let run = temp.path().join("run-20261206-184803-0001");
        let legacy = temp.path().join("run-1765046883000000000-3");
        let other = temp.path().join("notes");
        let recorded = temp.path().join("custom");
        let robot = temp.path().join("run-nightly");
        for dir in [&run, &legacy, &other, &recorded, &robot] {
            std::fs::create_dir(dir).unwrap();
        }
        std::fs::write(recorded.join(SIDECAR), "").unwrap();
        std::fs::write(robot.join("output.xml"), "").unwrap();
        std::fs::write(temp.path().join("run-file"), "").unwrap();
        assert!(deletable("run-20261206-184803-0001", &run).is_ok());
        assert!(deletable("run-1765046883000000000-3", &legacy).is_ok());
        // Only robotrun's names: a sidecar or a Robot output is not enough.
        assert!(deletable("custom", &recorded).is_err());
        assert!(deletable("run-nightly", &robot).is_err());
        assert!(deletable("notes", &other).is_err(), "no run inside");
        assert!(deletable("other", &run).is_err(), "id and directory differ");
        assert!(deletable("run-file", &temp.path().join("run-file")).is_err());
        assert!(
            deletable("run-x", &temp.path().join("run-x")).is_err(),
            "missing"
        );
        assert!(deletable("", temp.path()).is_err());
        {
            let link = temp.path().join("run-link");
            std::os::unix::fs::symlink(&run, &link).unwrap();
            assert!(
                deletable("run-link", &link).is_err(),
                "links are not followed"
            );
        }
    }

    #[test]
    fn recording_stamps_the_start_as_now_minus_elapsed() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("run-1");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("output.xml"), "").unwrap();
        let meta = RunMeta {
            elapsed_ms: Some(3_000),
            verdict: "passed".into(),
            ..RunMeta::default()
        };
        let now = UNIX_EPOCH + Duration::from_millis(1_765_046_886_500);
        let ticket = History::default().ticket(&dir);
        let entry = record(&dir, meta, now, ticket).unwrap();
        let meta = entry.meta.unwrap();
        assert_eq!(meta.start_unix_ms, 1_765_046_883_500);
        assert_eq!(meta.start, "2025-12-06T18:48:03Z");
        assert_eq!(meta.format, SIDECAR_FORMAT);
        assert_eq!(
            entry.started,
            Some(UNIX_EPOCH + Duration::from_millis(1_765_046_883_500))
        );
        assert_eq!(entry.id, "run-1");
    }
}
