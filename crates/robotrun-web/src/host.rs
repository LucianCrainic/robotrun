//! The host: one Tokio task that owns the `Session` and its `Engine`.
//!
//! Browsers send `ClientMessage`s; the host turns them into core `Command`s,
//! hands engine effects to the `Engine`, feeds `CoreEvent`s back to the
//! session and broadcasts what changed. The session stays single-owner and
//! synchronous, exactly as the TUI drives it; the browser is only a view.
use crate::{
    notice, profiles, settings,
    view::{self, Extra},
    wire::ClientMessage,
};
use anyhow::Result;
use robotrun_core::{
    config::{Config, ConfigOverrides},
    dirs::Dirs,
    engine::Engine,
    protocol::{Command, CoreEvent, Effect},
    session::{Restore, Session},
    startup,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    sync::{broadcast, mpsc, oneshot},
    time::sleep_until,
};

/// Fastest rate at which state is pushed to browsers.
const FLUSH_INTERVAL: Duration = Duration::from_millis(60);

/// A serialized message for every connected browser.
pub type Outgoing = Arc<str>;

/// Requests to the host from connection tasks and HTTP handlers.
pub enum Request {
    /// A browser connected: its first messages and its subscription.
    Hello(oneshot::Sender<(Vec<Outgoing>, broadcast::Receiver<Outgoing>)>),
    Client(ClientMessage),
    /// The directory of a history run, for serving its artifacts.
    RunDir(String, oneshot::Sender<Option<PathBuf>>),
    Shutdown(oneshot::Sender<()>),
}

/// How projects are opened: the command-line options every open shares.
#[derive(Clone, Debug, Default)]
pub struct OpenOptions {
    pub config: Option<PathBuf>,
    pub no_gitignore: bool,
    pub overrides: ConfigOverrides,
}

/// A discovered project with what `Session::restore` needs.
pub struct Opened {
    pub session: Session,
    pub restore: Restore,
}

/// Open a project the way the TUI does (`robotrun-cli/src/main.rs`).
/// `python` (a profile's interpreter) replaces `--python`/`--robot`.
pub async fn open(path: &Path, python: Option<PathBuf>, options: &OpenOptions) -> Result<Opened> {
    let dirs = Dirs::from_env();
    let mut overrides = options.overrides.clone();
    if let Some(python) = python {
        overrides.python = Some(python.display().to_string());
        overrides.robot = None;
    }
    let config = Config::load_with(path, options.config.as_deref(), &dirs, &overrides)?;
    let respect_gitignore = !options.no_gitignore;
    let mut project = startup::discover(path, respect_gitignore).await?;
    let picks = startup::discovery_picks_environment(&config);
    if !picks {
        startup::check_environment(&config, &mut project).await;
    }
    let mut restore = startup::restore(&project, &config, &dirs);
    if picks {
        restore.command_warning = startup::command_warning(&config).await;
    }
    Ok(Opened {
        session: Session::new(project, config, respect_gitignore),
        restore,
    })
}

/// When each test of the live run finished, recorded as statuses change.
/// The browser draws throughput and the latest results from it, also when
/// it connects hours into a run (its own clock would start empty).
#[derive(Default)]
struct Timeline {
    /// Bumped by every run; the browser replaces its copy when it changes.
    run: u64,
    /// (test, status code, unix ms), in finishing order.
    events: Vec<(usize, char, u64)>,
    /// Events already broadcast.
    sent: usize,
    /// Status codes at the last check.
    codes: String,
    running: Option<usize>,
}

/// Tracks console lines so browsers receive only new ones.
#[derive(Default)]
struct LogTrack {
    /// Bumped whenever the session clears its log (a new run).
    epoch: u64,
    /// Lines appended during this epoch, including ones the session dropped.
    total: u64,
    /// `total` when the last `log` message was broadcast.
    sent: u64,
    /// The pending line as last sent.
    pending_sent: Option<(bool, String)>,
}

pub struct Host {
    session: Session,
    engine: Engine,
    events: mpsc::Receiver<CoreEvent>,
    out: broadcast::Sender<Outgoing>,
    options: OpenOptions,
    /// Last broadcast JSON per state section.
    sent: HashMap<&'static str, String>,
    /// Each test's result JSON as last broadcast (results go out as patches).
    sent_results: HashMap<usize, String>,
    timeline: Timeline,
    seq: u64,
    log: LogTrack,
    extra: Extra,
    /// Bumped per project; browsers reset their view on a new one.
    project_version: u64,
    project_dirty: bool,
    dirty: bool,
    last_flush: Instant,
    /// A project being opened in the background.
    opening: Option<(String, oneshot::Receiver<Result<Opened>>)>,
    /// Shared with the embedder (`Running::run_active`).
    active: Arc<AtomicBool>,
}

impl Host {
    pub fn new(opened: Opened, options: OpenOptions, active: Arc<AtomicBool>) -> Self {
        let (engine, events) = Engine::spawn();
        let (out, _) = broadcast::channel(1024);
        let mut host = Self {
            session: opened.session,
            engine,
            events,
            out,
            options,
            sent: HashMap::new(),
            sent_results: HashMap::new(),
            timeline: Timeline::default(),
            seq: 0,
            log: LogTrack::default(),
            extra: Extra::default(),
            project_version: 1,
            project_dirty: false,
            dirty: true,
            last_flush: Instant::now(),
            opening: None,
            active,
        };
        let effects = host.session.restore(opened.restore, Instant::now());
        host.route(effects);
        host
    }

    pub async fn run(mut self, mut requests: mpsc::Receiver<Request>) {
        loop {
            let flush_at = self.last_flush + FLUSH_INTERVAL;
            tokio::select! {
                request = requests.recv() => match request {
                    Some(Request::Shutdown(done)) => {
                        self.shutdown().await;
                        let _ = done.send(());
                        return;
                    }
                    Some(request) => self.request(request),
                    None => {
                        self.shutdown().await;
                        return;
                    }
                },
                Some(event) = self.events.recv() => self.event(event),
                opened = async {
                    match &mut self.opening {
                        Some((_, receiver)) => receiver.await,
                        None => std::future::pending().await,
                    }
                } => {
                    let (name, _) = self.opening.take().expect("opening");
                    match opened {
                        Ok(Ok(opened)) => self.replace(opened),
                        Ok(Err(error)) => self.toast(format!("Cannot open {name}: {error:#}"), true),
                        Err(_) => self.toast(format!("Cannot open {name}"), true),
                    }
                    self.dirty = true;
                }
                _ = sleep_until(flush_at.into()), if self.dirty || self.project_dirty => self.flush(),
            }
        }
    }

    async fn shutdown(self) {
        let report = self.engine.shutdown().await;
        if report.had_run {
            eprintln!("robotrun-web: stopped the active run");
        }
    }

    fn request(&mut self, request: Request) {
        match request {
            Request::Hello(reply) => {
                let receiver = self.out.subscribe();
                let _ = reply.send((self.full(), receiver));
            }
            Request::Client(message) => {
                self.client(message);
                self.dirty = true;
            }
            Request::RunDir(id, reply) => {
                let dir = (self.session.history_entry(&id))
                    .map(|entry| entry.dir.clone())
                    .or_else(|| {
                        // The run started in this session, before History lists it.
                        let plan = self.session.run().last_plan.as_ref()?;
                        let name = plan.output_dir.file_name()?.to_str()?;
                        (name == id).then(|| plan.output_dir.clone())
                    });
                let _ = reply.send(dir);
            }
            Request::Shutdown(_) => unreachable!("handled in run"),
        }
    }

    fn client(&mut self, message: ClientMessage) {
        match message {
            ClientMessage::Command { command } => match command.into_command() {
                Ok(command) => self.apply(command),
                Err(error) => self.toast(error, true),
            },
            ClientMessage::SetScope { scope } => {
                // The session cycles through its four scopes.
                for _ in 0..4 {
                    if view::scope_name(self.session.scope()) == scope {
                        break;
                    }
                    self.apply(Command::CycleScope { forward: true });
                }
            }
            ClientMessage::Source { test } => {
                let message = match view::source(&self.session, test) {
                    Some(source) => json!({ "type": "source", "source": source }),
                    None => json!({ "type": "source", "source": null, "test": test }),
                };
                self.send(message);
            }
            ClientMessage::OpenProject { path, python } => self.open_project(path, python),
            ClientMessage::Profiles => self.profiles(),
            ClientMessage::SaveProfile { editing, profile } => {
                let result = profiles::Profiles::load(&Dirs::from_env()).and_then(|mut all| {
                    all.upsert(editing.as_deref(), profile)?;
                    all.save(&Dirs::from_env())
                });
                if let Err(error) = result {
                    self.toast(format!("{error:#}"), true);
                }
                self.profiles();
            }
            ClientMessage::RemoveProfile { name } => {
                let result = profiles::Profiles::load(&Dirs::from_env()).and_then(|mut all| {
                    all.remove(&name);
                    all.save(&Dirs::from_env())
                });
                if let Err(error) = result {
                    self.toast(format!("{error:#}"), true);
                }
                self.profiles();
            }
            ClientMessage::Settings => {
                let message = match settings::load(&Dirs::from_env()) {
                    Ok(value) => json!({ "type": "settings", "settings": value }),
                    Err(error) => {
                        json!({ "type": "settings", "settings": null, "error": format!("{error:#}") })
                    }
                };
                self.send(message);
            }
            ClientMessage::SaveSettings {
                settings: value,
                from,
            } => match settings::save(&Dirs::from_env(), &value) {
                Ok(()) => self.send(json!({ "type": "settings", "settings": value, "from": from })),
                Err(error) => self.toast(format!("{error:#}"), true),
            },
            ClientMessage::DiscoverEnvironments { path } => {
                let out = self.out.clone();
                let config = self.session.config().environments.clone();
                tokio::task::spawn_blocking(move || {
                    let found = profiles::environments_for(Path::new(&path), &config);
                    let message =
                        json!({ "type": "suiteEnvironments", "path": path, "list": found });
                    let _ = out.send(message.to_string().into());
                });
            }
        }
    }

    fn profiles(&mut self) {
        let dirs = Dirs::from_env();
        let message = match profiles::Profiles::load(&dirs) {
            Ok(all) => {
                json!({ "type": "profiles", "profiles": all.view(&self.session.project().root) })
            }
            Err(error) => {
                json!({ "type": "profiles", "profiles": null, "error": format!("{error:#}") })
            }
        };
        self.send(message);
    }

    fn open_project(&mut self, path: String, python: Option<String>) {
        if self.session.run().active() {
            return self.toast(
                "Stop the run before opening another test suite".into(),
                true,
            );
        }
        if self.opening.is_some() {
            return self.toast("Another test suite is opening".into(), true);
        }
        let root = PathBuf::from(crate::expand_home(&path));
        let name = root
            .file_name()
            .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned());
        let python = python
            .filter(|p| !p.trim().is_empty())
            .map(|p| profiles::interpreter_for(&PathBuf::from(crate::expand_home(&p))));
        let (reply, receiver) = oneshot::channel();
        let options = self.options.clone();
        tokio::spawn(async move {
            let _ = reply.send(open(&root, python, &options).await);
        });
        self.toast(format!("Opening {name}…"), false);
        self.send(json!({ "type": "opening", "name": name }));
        self.opening = Some((name, receiver));
    }

    /// Swap in a newly opened project with a fresh engine; the old engine is
    /// shut down in the background.
    fn replace(&mut self, opened: Opened) {
        let name = view::project_name(opened.session.project());
        let (engine, events) = Engine::spawn();
        let old = std::mem::replace(&mut self.engine, engine);
        self.events = events;
        tokio::spawn(old.shutdown());
        self.session = opened.session;
        // Epochs keep counting across projects: a browser must never take
        // the new project's lines for more of the old project's log.
        self.log = LogTrack {
            epoch: self.log.epoch + 1,
            ..LogTrack::default()
        };
        self.extra = Extra::default();
        self.project_version += 1;
        self.project_dirty = true;
        self.sent.clear();
        let effects = self.session.restore(opened.restore, Instant::now());
        self.route(effects);
        let root = self.session.project().root.clone();
        if let Ok(mut all) = profiles::Profiles::load(&Dirs::from_env()) {
            all.touch(&root);
            let _ = all.save(&Dirs::from_env());
        }
        self.toast(format!("Opened {name}"), false);
    }

    fn apply(&mut self, command: Command) {
        let before = self.log_len();
        let effects = self.session.apply(command, Instant::now());
        self.count_log(before, false);
        self.route(effects);
    }

    fn event(&mut self, event: CoreEvent) {
        let output = matches!(event, CoreEvent::Output { .. });
        if matches!(event, CoreEvent::Refreshed(_)) {
            self.project_dirty = true;
        }
        let before = self.log_len();
        let effects = self.session.handle(event, Instant::now());
        self.count_log(before, output);
        self.route(effects);
        self.dirty = true;
    }

    fn log_len(&self) -> usize {
        self.session.run().logs.len()
    }

    /// Count the lines the session appended since `before`.
    fn count_log(&mut self, before: usize, output: bool) {
        let after = self.log_len();
        if output && before == after && before == Session::MAX_LOG_LINES {
            // Full: one line in, the oldest out.
            self.log.total += 1;
        } else if after >= before {
            self.log.total += (after - before) as u64;
        } else {
            // Cleared (a new run): `RunStarted` bumps the epoch.
            self.log.total = after as u64;
        }
    }

    fn route(&mut self, effects: Vec<Effect>) {
        self.active
            .store(self.session.run().active(), Ordering::Relaxed);
        for effect in effects {
            if effect.is_engine() {
                self.engine.execute(effect);
                continue;
            }
            match effect {
                Effect::Notify(notice) => {
                    if !notice::is_quiet(&notice) {
                        let text = match &notice {
                            robotrun_core::protocol::Notice::RunFinished(
                                robotrun_core::protocol::RunOutcome::Failures,
                            ) => {
                                let (_, failed, _, _) = self.session.progress();
                                format!("{failed} failed · rerun the failures from the toolbar")
                            }
                            notice => notice::text(notice),
                        };
                        self.toast(text, notice::is_error(&notice));
                    }
                }
                Effect::StatusChanged { .. } => {}
                Effect::RunStarted => {
                    self.log = LogTrack {
                        epoch: self.log.epoch + 1,
                        total: self.log_len() as u64,
                        sent: 0,
                        pending_sent: None,
                    };
                    self.extra.run_started_ms = view::unix_ms(SystemTime::now());
                    self.extra.running_since_ms = None;
                    self.timeline = Timeline {
                        run: self.timeline.run + 1,
                        codes: view::status_codes(&self.session),
                        ..Timeline::default()
                    };
                    self.extra.run_label = (self.session.run().last_plan.as_ref())
                        .map(|plan| plan.scope.to_string())
                        .unwrap_or_default();
                    self.send(json!({ "type": "runStarted" }));
                }
                Effect::RunEnded => self.send(json!({ "type": "runEnded" })),
                Effect::ShowOutput => self.send(json!({ "type": "showOutput" })),
                Effect::PromptEnvironment => self.send(json!({ "type": "promptEnvironment" })),
                // The server outlives a browser tab; nothing quits it from the UI.
                Effect::Exit => {}
                _ => {}
            }
        }
        self.dirty = true;
    }

    fn toast(&mut self, text: String, error: bool) {
        self.send(json!({ "type": "toast", "text": text, "error": error }));
    }

    fn send(&self, message: Value) {
        let _ = self.out.send(message.to_string().into());
    }

    /// Everything a browser needs on connect.
    fn full(&mut self) -> Vec<Outgoing> {
        let now = Instant::now();
        let mut messages = vec![self.project_message()];
        let mut sections: serde_json::Map<String, Value> =
            view::sections(&self.session, &self.extra, now)
                .into_iter()
                .map(|(name, value)| (name.to_string(), value))
                .collect();
        let results = view::result_entries(&self.session)
            .into_iter()
            .map(|(test, value)| (test.to_string(), value));
        sections.insert("results".into(), Value::Object(results.collect()));
        sections.insert("timeline".into(), self.timeline_section(0));
        messages.push(
            json!({ "type": "state", "seq": self.seq, "full": true, "sections": sections })
                .to_string()
                .into(),
        );
        messages.push(self.log_message(true).to_string().into());
        if let Some((name, _)) = &self.opening {
            messages.push(
                json!({ "type": "opening", "name": name })
                    .to_string()
                    .into(),
            );
        }
        messages
    }

    fn project_message(&self) -> Outgoing {
        json!({
            "type": "project",
            "version": self.project_version,
            "project": view::project(&self.session),
        })
        .to_string()
        .into()
    }

    /// The console lines browsers lack; `full` sends every kept line.
    fn log_message(&self, full: bool) -> Value {
        let run = self.session.run();
        let kept = run.logs.len() as u64;
        let first_kept = self.log.total - kept;
        let from = if full {
            first_kept
        } else {
            self.log.sent.max(first_kept)
        };
        let skip = (from - first_kept) as usize;
        let lines: Vec<Value> = (run.logs.iter().skip(skip))
            .map(|(stderr, line)| json!([stderr, line]))
            .collect();
        json!({
            "type": "log",
            "epoch": self.log.epoch,
            "from": from,
            "lines": lines,
            "pending": run.pending.as_ref().map(|(stderr, line)| json!([stderr, line])),
        })
    }

    fn flush(&mut self) {
        self.last_flush = Instant::now();
        // A project message is always followed by a full state: the browser
        // swaps both at once, so it never draws new tests with old state.
        let full = std::mem::take(&mut self.project_dirty);
        if full {
            self.sent.clear();
            self.sent_results.clear();
            let message = self.project_message();
            let _ = self.out.send(message);
        }
        if !self.dirty && !full {
            return;
        }
        self.dirty = false;
        let now = Instant::now();
        let mut changed = serde_json::Map::new();
        for (name, value) in view::sections(&self.session, &self.extra, now) {
            let text = value.to_string();
            if full || self.sent.get(name) != Some(&text) {
                self.sent.insert(name, text);
                changed.insert(name.to_string(), value);
            }
        }
        self.diff_results(full, &mut changed);
        self.track_timeline();
        if full || self.timeline.sent < self.timeline.events.len() {
            let from = if full { 0 } else { self.timeline.sent };
            changed.insert("timeline".into(), self.timeline_section(from));
            self.timeline.sent = self.timeline.events.len();
        }
        if !changed.is_empty() {
            self.seq += 1;
            self.send(
                json!({ "type": "state", "seq": self.seq, "full": full, "sections": changed }),
            );
        }
        let pending = self.session.run().pending.clone();
        // After a project swap the (empty) log is announced with its new epoch.
        if full || self.log.sent != self.log.total || pending != self.log.pending_sent {
            let message = self.log_message(false);
            self.log.sent = self.log.total;
            self.log.pending_sent = pending;
            self.send(message);
        }
        // A running clock is ticked by the browser; nothing to resend.
    }
}

impl Host {
    /// Record the tests that finished, and when the running one started.
    fn track_timeline(&mut self) {
        if !self.session.run().active() {
            return;
        }
        let now = view::unix_ms(SystemTime::now()).unwrap_or_default();
        let codes = view::status_codes(&self.session);
        if codes != self.timeline.codes {
            let before = self.timeline.codes.as_bytes();
            for (test, code) in codes.bytes().enumerate() {
                if code != b'.' && before.get(test) != Some(&code) {
                    self.timeline.events.push((test, code as char, now));
                }
            }
            self.timeline.codes = codes;
        }
        let running = self.session.running_test();
        if running != self.timeline.running {
            self.timeline.running = running;
            self.extra.running_since_ms = running.map(|_| now);
        }
    }

    fn timeline_section(&self, from: usize) -> Value {
        let events: Vec<Value> = self.timeline.events[from.min(self.timeline.events.len())..]
            .iter()
            .map(|&(test, code, at)| json!([test, code.to_string(), at]))
            .collect();
        json!({ "run": self.timeline.run, "from": from, "events": events })
    }

    /// `results` whole when `full`, else `resultsPatch`: the tests whose
    /// result changed (`set`) or went away (`remove`) since the last flush.
    /// Both operations are idempotent, so a client that joined in between
    /// (and got the current results whole) can apply the patch too.
    fn diff_results(&mut self, full: bool, changed: &mut serde_json::Map<String, Value>) {
        let entries = view::result_entries(&self.session);
        if full {
            self.sent_results.clear();
            let mut all = serde_json::Map::new();
            for (test, value) in entries {
                self.sent_results.insert(test, value.to_string());
                all.insert(test.to_string(), value);
            }
            changed.insert("results".into(), Value::Object(all));
            return;
        }
        let mut set = serde_json::Map::new();
        let mut seen = std::collections::HashSet::with_capacity(entries.len());
        for (test, value) in entries {
            seen.insert(test);
            let text = value.to_string();
            if self.sent_results.get(&test) != Some(&text) {
                self.sent_results.insert(test, text);
                set.insert(test.to_string(), value);
            }
        }
        let mut remove: Vec<usize> = (self.sent_results.keys())
            .filter(|test| !seen.contains(test))
            .copied()
            .collect();
        remove.sort_unstable();
        for test in &remove {
            self.sent_results.remove(test);
        }
        if !set.is_empty() || !remove.is_empty() {
            changed.insert(
                "resultsPatch".into(),
                json!({ "set": set, "remove": remove }),
            );
        }
    }
}

/// Start the host on the current runtime; returns its request channel.
pub fn spawn(
    opened: Opened,
    options: OpenOptions,
    active: Arc<AtomicBool>,
) -> mpsc::Sender<Request> {
    let (requests, inbox) = mpsc::channel(256);
    let host = Host::new(opened, options, active);
    tokio::spawn(host.run(inbox));
    requests
}
