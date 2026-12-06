//! History effects: `ScanHistory`, `LoadRun`, `RecordRun`, `UpdateRunMeta`,
//! `DeleteRuns` (ADR 0002 D5). The engine stamps the wall-clock start of
//! `RecordRun`; `Session` never reads the clock.
//!
//! Every effect is one blocking job that always answers: a failure, even a
//! panic, becomes the event's error.
use super::Job;
use crate::{
    execution::results,
    history::{self, HistoryEntry, RunMeta, SIDECAR, SIDECAR_FORMAT},
    protocol::{CoreEvent, Effect},
};
use anyhow::{Context, Result, bail};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Engine-side history state.
#[derive(Debug, Default)]
pub(super) struct History;

impl History {
    /// The jobs that carry out one history effect.
    pub(super) fn start(&mut self, effect: Effect) -> Vec<Job> {
        let job = match effect {
            Effect::ScanHistory { dir } => blocking(
                move || CoreEvent::HistoryScanned(history::scan(&dir).map_err(text)),
                |error| CoreEvent::HistoryScanned(Err(error)),
            ),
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
                blocking(
                    move || CoreEvent::RunRecorded {
                        id,
                        result: record(&dir, *meta, SystemTime::now()).map_err(text),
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
                blocking(
                    move || CoreEvent::RunMetaUpdated {
                        id,
                        result: update(&dir, &meta).map_err(text),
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
fn record(dir: &Path, mut meta: RunMeta, now: SystemTime) -> Result<HistoryEntry> {
    let elapsed = Duration::from_millis(meta.elapsed_ms.unwrap_or_default());
    let start = now.checked_sub(elapsed).unwrap_or(now);
    meta.start_unix_ms = start
        .duration_since(UNIX_EPOCH)
        .map(|since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or_default();
    meta.start = history::utc_rfc3339(start);
    if meta.format == 0 {
        meta.format = SIDECAR_FORMAT;
    }
    history::write_meta(dir, &meta)?;
    history::read_entry(dir).with_context(|| format!("Cannot read back {}", dir.display()))
}

fn update(dir: &Path, meta: &RunMeta) -> Result<RunMeta> {
    if !dir.is_dir() {
        bail!("Run directory {} no longer exists", dir.display());
    }
    history::write_meta(dir, meta)?;
    history::read_meta(dir)?.with_context(|| format!("Cannot read back {}", dir.display()))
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

/// Only a real run directory is deleted: the directory named `id` (not a
/// link), named `run-*` or holding a sidecar or an `output.xml`.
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
    if !(id.starts_with("run-") || dir.join(SIDECAR).is_file() || dir.join("output.xml").is_file())
    {
        bail!("{} does not look like a run directory", dir.display());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_run_directories_are_deletable() {
        let temp = tempfile::tempdir().unwrap();
        let run = temp.path().join("run-20261206-184803-0001");
        let other = temp.path().join("notes");
        let recorded = temp.path().join("custom");
        for dir in [&run, &other, &recorded] {
            std::fs::create_dir(dir).unwrap();
        }
        std::fs::write(recorded.join(SIDECAR), "").unwrap();
        std::fs::write(temp.path().join("run-file"), "").unwrap();
        assert!(deletable("run-20261206-184803-0001", &run).is_ok());
        assert!(deletable("custom", &recorded).is_ok());
        assert!(deletable("notes", &other).is_err(), "no run inside");
        assert!(deletable("other", &run).is_err(), "id and directory differ");
        assert!(deletable("run-file", &temp.path().join("run-file")).is_err());
        assert!(
            deletable("run-x", &temp.path().join("run-x")).is_err(),
            "missing"
        );
        assert!(deletable("", temp.path()).is_err());
        #[cfg(unix)]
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
        let entry = record(&dir, meta, now).unwrap();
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
