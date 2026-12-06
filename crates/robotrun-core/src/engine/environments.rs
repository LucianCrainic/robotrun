//! Environment effects: `DiscoverEnvironments`, `ProbeEnvironments` (at most
//! `PROBE_PARALLELISM` at once, `PROBE_TIMEOUT` each, cached by interpreter
//! path and mtime) and `CheckEnvironment` (ADR 0002 D4).
//!
//! `DiscoverEnvironments` clears the probe cache: discovery runs at startup and
//! on `RefreshEnvironments`, and a refresh must re-probe (installing Robot
//! into a venv does not change its interpreter's mtime). The cache answers
//! repeated probes between discoveries.
use super::Job;
use crate::{
    config::Config,
    environments::{self, PROBE_PARALLELISM, PROBE_TIMEOUT, Probe},
    execution::runner,
    protocol::{CoreEvent, Effect},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};
use tokio::sync::Semaphore;

/// Probe results by interpreter, valid while the interpreter's mtime is unchanged.
#[derive(Debug, Default)]
struct Cache {
    /// Bumped by every discovery; probes started before it are not stored.
    generation: u64,
    probes: HashMap<PathBuf, (SystemTime, Probe)>,
}

/// Engine-side environment state: the probe cache, the probe permits and the
/// latest environment check.
#[derive(Debug)]
pub(super) struct Environments {
    cache: Arc<Mutex<Cache>>,
    permits: Arc<Semaphore>,
    /// The number of the latest `CheckEnvironment`; older checks answer nothing.
    checks: Arc<AtomicU64>,
    /// How long one probe may take (`PROBE_TIMEOUT`; tests that hold probes
    /// open on purpose raise it so a slow machine cannot time them out).
    timeout: Duration,
}

impl Default for Environments {
    fn default() -> Self {
        Self {
            cache: Arc::default(),
            permits: Arc::new(Semaphore::new(PROBE_PARALLELISM)),
            checks: Arc::default(),
            timeout: PROBE_TIMEOUT,
        }
    }
}

impl Environments {
    /// The jobs that carry out one environment effect.
    pub(super) fn start(&mut self, effect: Effect) -> Vec<Job> {
        match effect {
            Effect::DiscoverEnvironments(input) => {
                if let Ok(mut cache) = self.cache.lock() {
                    cache.generation += 1;
                    cache.probes.clear();
                }
                vec![Box::pin(async move {
                    // A panicking discovery finds nothing rather than no answer.
                    let found = tokio::task::spawn_blocking(move || environments::discover(&input))
                        .await
                        .unwrap_or_default();
                    vec![CoreEvent::EnvironmentsDiscovered(found)]
                })]
            }
            Effect::ProbeEnvironments(interpreters) => interpreters
                .into_iter()
                .map(|interpreter| self.probe(interpreter))
                .collect(),
            Effect::CheckEnvironment { program, python } => {
                let number = self.checks.fetch_add(1, Ordering::SeqCst) + 1;
                let latest = self.checks.clone();
                vec![Box::pin(async move {
                    let config = Config {
                        robot: program.clone(),
                        python: python.then_some(program),
                        ..Config::default()
                    };
                    let warning = runner::check_environment(&config)
                        .await
                        .err()
                        .map(|error| format!("{error:#}"));
                    if latest.load(Ordering::SeqCst) == number {
                        vec![CoreEvent::EnvironmentChecked { warning }]
                    } else {
                        vec![]
                    }
                })]
            }
            _ => vec![],
        }
    }

    /// One probe job: a cache hit answers at once; otherwise it waits for a
    /// permit, probes and stores the result.
    fn probe(&self, interpreter: PathBuf) -> Job {
        let cache = self.cache.clone();
        let permits = self.permits.clone();
        let timeout = self.timeout;
        Box::pin(async move {
            let modified = modified(&interpreter);
            let generation = match cache.lock() {
                Ok(cache) => {
                    if let Some(modified) = modified
                        && let Some((when, probe)) = cache.probes.get(&interpreter)
                        && *when == modified
                    {
                        return vec![CoreEvent::EnvironmentProbed {
                            interpreter,
                            probe: probe.clone(),
                        }];
                    }
                    Some(cache.generation)
                }
                Err(_) => None,
            };
            let probe = {
                // The semaphore is never closed.
                let _permit = permits.acquire().await;
                environments::probe(&interpreter, timeout).await
            };
            if let (Some(modified), Some(generation), Ok(mut cache)) =
                (modified, generation, cache.lock())
                && cache.generation == generation
            {
                cache
                    .probes
                    .insert(interpreter.clone(), (modified, probe.clone()));
            }
            vec![CoreEvent::EnvironmentProbed { interpreter, probe }]
        })
    }
}

/// The interpreter's modification time (of the symlink target); one `stat`.
fn modified(interpreter: &Path) -> Option<SystemTime> {
    std::fs::metadata(interpreter)
        .and_then(|metadata| metadata.modified())
        .ok()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::environments::DiscoveryInput;
    use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

    /// An interpreter that appends a line to `count` on every run, waits
    /// (at most 30 s) until `gate` exists, and reports Python 3.12.3 with Robot 7.1.1.
    fn counting_interpreter(dir: &Path, name: &str, count: &Path, gate: &Path) -> PathBuf {
        let path = dir.join(name);
        fs::write(
            &path,
            format!(
                "#!/bin/sh\necho run >> '{}'\ni=0\nwhile [ ! -e '{}' ] && [ $i -lt 600 ]; do sleep 0.05; i=$((i+1)); done\necho 3.12.3\necho 7.1.1\n",
                count.display(),
                gate.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    async fn run(jobs: Vec<Job>) -> Vec<CoreEvent> {
        let mut events = vec![];
        for job in jobs {
            events.extend(job.await);
        }
        events
    }

    fn runs(count: &Path) -> usize {
        fs::read_to_string(count)
            .unwrap_or_default()
            .lines()
            .count()
    }

    fn ready() -> Probe {
        Probe::Ready {
            python: "3.12.3".into(),
            robot: Some("7.1.1".into()),
        }
    }

    #[tokio::test]
    async fn probes_are_cached_until_the_next_discovery() {
        let temp = tempfile::tempdir().unwrap();
        let count = temp.path().join("count");
        // The count file exists as soon as the probe runs: no waiting.
        let gate = count.clone();
        let python = counting_interpreter(temp.path(), "python", &count, &gate);
        let mut environments = Environments::default();
        for _ in 0..2 {
            let events =
                run(environments.start(Effect::ProbeEnvironments(vec![python.clone()]))).await;
            let [CoreEvent::EnvironmentProbed { interpreter, probe }] = &events[..] else {
                panic!("expected one probe: {events:?}");
            };
            assert_eq!((interpreter, probe), (&python, &ready()));
        }
        assert_eq!(runs(&count), 1, "the second probe is a cache hit");

        let discovered = run(environments.start(Effect::DiscoverEnvironments(Box::new(
            DiscoveryInput {
                project: temp.path().into(),
                home: temp.path().into(),
                vars: Default::default(),
                search_paths: vec![],
                include: vec![],
            },
        ))))
        .await;
        assert!(
            matches!(&discovered[..], [CoreEvent::EnvironmentsDiscovered(found)] if found.is_empty())
        );
        run(environments.start(Effect::ProbeEnvironments(vec![python.clone()]))).await;
        assert_eq!(runs(&count), 2, "discovery clears the cache");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn at_most_the_parallelism_limit_probes_run_at_once() {
        let temp = tempfile::tempdir().unwrap();
        let count = temp.path().join("count");
        let gate = temp.path().join("gate");
        let interpreters: Vec<_> = (0..PROBE_PARALLELISM + 2)
            .map(|i| counting_interpreter(temp.path(), &format!("python{i}"), &count, &gate))
            .collect();
        // The first probes wait at the gate until every permit is taken; on a
        // loaded machine that can outlast the product's timeout.
        let mut environments = Environments {
            timeout: Duration::from_secs(60),
            ..Environments::default()
        };
        let jobs = environments.start(Effect::ProbeEnvironments(interpreters.clone()));
        assert_eq!(jobs.len(), interpreters.len());
        let handles: Vec<_> = jobs.into_iter().map(tokio::spawn).collect();
        // Generous: under a loaded CI machine spawning eight shells can take seconds.
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while runs(&count) < PROBE_PARALLELISM && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(environments.permits.available_permits(), 0);
        assert_eq!(
            runs(&count),
            PROBE_PARALLELISM,
            "the rest wait for a permit"
        );
        fs::write(&gate, "").unwrap();
        for handle in handles {
            let events = handle.await.unwrap();
            assert!(
                matches!(&events[..], [CoreEvent::EnvironmentProbed { probe, .. }] if *probe == ready())
            );
        }
        assert_eq!(runs(&count), interpreters.len());
    }

    #[tokio::test]
    async fn only_the_latest_environment_check_answers() {
        let mut environments = Environments::default();
        let first = environments.start(Effect::CheckEnvironment {
            program: "robotrun-missing-robot-5d1a".into(),
            python: false,
        });
        let second = environments.start(Effect::CheckEnvironment {
            program: "robotrun-missing-robot-5d1a".into(),
            python: true,
        });
        assert!(run(first).await.is_empty());
        let events = run(second).await;
        let [
            CoreEvent::EnvironmentChecked {
                warning: Some(warning),
            },
        ] = &events[..]
        else {
            panic!("expected a warning: {events:?}");
        };
        assert!(warning.starts_with("Cannot launch"), "{warning}");
    }
}
