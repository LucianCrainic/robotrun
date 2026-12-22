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
    model::Project,
    protocol::{Command, CoreEvent, Effect},
    session::{Restore, Session},
    startup,
    tree::TreeSort,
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
    /// Stop serving; `leave_run` leaves a run going (ADR 0003 D6), else it
    /// is stopped.
    Shutdown {
        done: oneshot::Sender<()>,
        leave_run: bool,
    },
}

/// How projects are opened: the command-line options every open shares,
/// and what the embedder offers the UI.
#[derive(Clone, Debug, Default)]
pub struct OpenOptions {
    pub config: Option<PathBuf>,
    pub no_gitignore: bool,
    pub overrides: ConfigOverrides,
    /// A native file and folder chooser (the desktop app's); a browser has
    /// none and types paths instead.
    pub picker: Option<Picker>,
}

/// What the UI asks a native chooser for.
#[derive(Clone, Debug)]
pub struct PickRequest {
    /// A folder (a suite, a virtual environment), else a file (an interpreter).
    pub directory: bool,
    pub title: String,
    /// Where the chooser starts, when it exists.
    pub start: Option<PathBuf>,
}

/// A blocking native chooser; the host calls it off the async runtime.
#[derive(Clone)]
pub struct Picker(Arc<dyn Fn(PickRequest) -> Option<PathBuf> + Send + Sync>);
impl Picker {
    pub fn new(pick: impl Fn(PickRequest) -> Option<PathBuf> + Send + Sync + 'static) -> Self {
        Self(Arc::new(pick))
    }
}
impl std::fmt::Debug for Picker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Picker")
    }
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
    /// A test suite is open. Until then `session` is an empty placeholder
    /// and the UI shows its welcome page.
    configured: bool,
    /// Toasts sent before any browser connected (an initial suite that
    /// cannot be opened), delivered to the first one.
    queued: Vec<Outgoing>,
    /// The explorer's order from the UI's settings (`treeSort`), applied to
    /// every project this host opens (ADR 0003 D1).
    tree_sort: TreeSort,
}

/// The explorer order kept in the UI's settings document; anything missing or
/// invalid is the default order.
pub fn tree_sort_of(settings: &Value) -> TreeSort {
    (settings.get("treeSort").cloned())
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

/// An empty project's session: what the host holds before a suite is open.
fn placeholder(options: &OpenOptions) -> Session {
    let dirs = Dirs::from_env();
    let config = Config::load_with(
        &dirs.home,
        options.config.as_deref(),
        &dirs,
        &options.overrides,
    )
    .unwrap_or_default();
    Session::new(Project::default(), config, !options.no_gitignore)
}

impl Host {
    pub fn new(
        opened: Option<Opened>,
        background: Option<(PathBuf, Option<PathBuf>)>,
        options: OpenOptions,
        active: Arc<AtomicBool>,
    ) -> Self {
        let (engine, events) = Engine::spawn();
        let (out, _) = broadcast::channel(1024);
        let configured = opened.is_some();
        let (session, restore) = match opened {
            Some(opened) => (opened.session, Some(opened.restore)),
            None => (placeholder(&options), None),
        };
        let mut host = Self {
            session,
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
            configured,
            queued: vec![],
            tree_sort: settings::load(&Dirs::from_env())
                .map(|settings| tree_sort_of(&settings))
                .unwrap_or_default(),
        };
        let sort = host.tree_sort;
        host.apply(Command::SetTreeSort(sort));
        if let Some(restore) = restore {
            let effects = host.session.restore(restore, Instant::now());
            host.route(effects);
        }
        if let Some((path, python)) = background {
            let python = python.map(|python| python.display().to_string());
            host.open_project(path.display().to_string(), python);
        }
        host
    }

    pub async fn run(mut self, mut requests: mpsc::Receiver<Request>) {
        loop {
            let flush_at = self.last_flush + FLUSH_INTERVAL;
            tokio::select! {
                request = requests.recv() => match request {
                    Some(Request::Shutdown { done, leave_run }) => {
                        self.shutdown(leave_run).await;
                        let _ = done.send(());
                        return;
                    }
                    Some(request) => self.request(request),
                    None => {
                        self.shutdown(true).await;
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
                        Ok(Err(error)) => self.not_opened(&format!("{name}: {error:#}")),
                        Err(_) => self.not_opened(&name),
                    }
                    self.dirty = true;
                }
                _ = sleep_until(flush_at.into()), if self.dirty || self.project_dirty => self.flush(),
            }
        }
    }

    async fn shutdown(mut self, leave_run: bool) {
        if leave_run {
            // Saves the state; a run is detached, not stopped.
            let effects = self.session.apply(Command::QuitLeavingRun, Instant::now());
            let run = effects
                .iter()
                .any(|effect| matches!(effect, Effect::Detach));
            for effect in effects {
                if effect.is_engine() {
                    self.engine.execute(effect);
                }
            }
            self.engine.shutdown().await;
            if run {
                eprintln!("robotrun: the run goes on; the next RobotRun reconnects to it");
            }
        } else if self.engine.shutdown().await.had_run {
            eprintln!("robotrun: stopped the active run");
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
            Request::Shutdown { .. } => unreachable!("handled in run"),
        }
    }

    fn client(&mut self, message: ClientMessage) {
        // Session state needs a test suite; the welcome page sends none.
        if !self.configured
            && matches!(
                message,
                ClientMessage::Command { .. }
                    | ClientMessage::SetScope { .. }
                    | ClientMessage::Source { .. }
                    | ClientMessage::RunEnvironment
            )
        {
            return self.toast("Add or open a test suite first".into(), true);
        }
        match message {
            ClientMessage::Command { command } => match command.into_command() {
                Ok(Command::SetOverrides {
                    scope,
                    mut overrides,
                }) => {
                    // The browser only ever sees masked secrets.
                    robotrun_core::overrides::unmask(&mut overrides, self.session.overrides(scope));
                    self.apply(Command::SetOverrides { scope, overrides });
                }
                Ok(command) => self.apply(command),
                Err(error) => self.toast(error, true),
            },
            ClientMessage::RunEnvironment => {
                let entries = view::run_environment(&self.session);
                self.send(json!({ "type": "runEnvironment", "entries": entries }));
            }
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
            ClientMessage::SaveProfile {
                request,
                editing,
                mut profile,
            } => {
                // A virtual environment's folder is saved as its interpreter,
                // as opening one does.
                profile.root = PathBuf::from(crate::expand_home(&profile.root.to_string_lossy()));
                profile.python = (profile.python.take())
                    .filter(|python| !python.as_os_str().is_empty())
                    .map(|python| {
                        let python = crate::expand_home(&python.to_string_lossy());
                        profiles::interpreter_for(Path::new(&python))
                    });
                let result = profiles::Profiles::load(&Dirs::from_env()).and_then(|mut all| {
                    all.upsert(editing.as_deref(), profile)?;
                    all.save(&Dirs::from_env())
                });
                // The form shows the error beside what was typed.
                let error = result.err().map(|error| format!("{error:#}"));
                self.profiles();
                self.send(json!({ "type": "profileSaved", "request": request, "error": error }));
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
                Ok(()) => {
                    self.set_tree_sort(tree_sort_of(&value));
                    self.send(json!({ "type": "settings", "settings": value, "from": from }));
                }
                Err(error) => self.toast(format!("{error:#}"), true),
            },
            ClientMessage::PickPath {
                purpose,
                directory,
                title,
                start,
            } => self.pick(purpose, directory, title, start),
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

    /// Ask the native chooser for a path; answered by a `picked` message
    /// (`path: null` when the user cancels or there is no chooser).
    fn pick(&mut self, purpose: String, directory: bool, title: String, start: Option<String>) {
        let Some(Picker(picker)) = self.options.picker.clone() else {
            return self.send(json!({ "type": "picked", "purpose": purpose, "path": null }));
        };
        let start = (start.filter(|path| !path.trim().is_empty()))
            .map(|path| PathBuf::from(crate::expand_home(&path)))
            .map(|path| {
                // A file (an interpreter) starts the chooser in its folder.
                if path.is_dir() {
                    path
                } else {
                    path.parent().map(Path::to_path_buf).unwrap_or(path)
                }
            })
            .filter(|path| path.is_dir());
        let out = self.out.clone();
        tokio::task::spawn_blocking(move || {
            let request = PickRequest {
                directory,
                title,
                start,
            };
            let path = picker(request).map(|path| path.display().to_string());
            let message = json!({ "type": "picked", "purpose": purpose, "path": path });
            let _ = out.send(message.to_string().into());
        });
    }

    /// Reorder the explorer; the nodes travel in the project message, so a
    /// change re-sends it (with the same version: views keep their focus).
    fn set_tree_sort(&mut self, sort: TreeSort) {
        self.tree_sort = sort;
        if self.session.tree().sort() != sort {
            self.apply(Command::SetTreeSort(sort));
            self.project_dirty = true;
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
        // A run goes on when another suite opens (ADR 0003 D6).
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

    /// The suite could not be opened: the open one stays, and says so again.
    fn not_opened(&mut self, what: &str) {
        self.toast(format!("Cannot open {what}"), true);
        self.send(json!({ "type": "opening", "name": null }));
    }

    /// Swap in a newly opened project with a fresh engine; the old engine is
    /// shut down in the background.
    fn replace(&mut self, opened: Opened) {
        let name = view::project_name(opened.session.project());
        let (engine, events) = Engine::spawn();
        let old = std::mem::replace(&mut self.engine, engine);
        self.events = events;
        // A run of the old suite goes on, and reopening that suite reconnects
        // to it (ADR 0003 D6); its state is saved first.
        let leaving = self.session.run().active();
        if leaving {
            let effects = self.session.apply(Command::QuitLeavingRun, Instant::now());
            for effect in effects.into_iter().filter(Effect::is_engine) {
                old.execute(effect);
            }
            let label = view::project_name(self.session.project());
            self.toast(
                format!("The run of {label} goes on: reopening {label} reconnects to it"),
                false,
            );
            tokio::spawn(old.detach());
        } else {
            tokio::spawn(old.shutdown());
        }
        self.session = opened.session;
        self.configured = true;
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
        let sort = self.tree_sort;
        self.apply(Command::SetTreeSort(sort));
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
                    // An adopted run started before this RobotRun did.
                    self.extra.run_started_ms = match &self.session.run().adoption {
                        Some(adoption) => Some(adoption.started_unix_ms),
                        None => view::unix_ms(SystemTime::now()),
                    };
                    self.extra.running_since_ms = None;
                    self.timeline = Timeline {
                        run: self.timeline.run + 1,
                        codes: view::status_codes(&self.session),
                        ..Timeline::default()
                    };
                    self.extra.run_label = self.session.run_label().to_owned();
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
        let message = json!({ "type": "toast", "text": text, "error": error });
        if self.out.receiver_count() == 0 {
            // No window yet (an initial suite failed to open): keep it for the first.
            self.queued.push(message.to_string().into());
            self.queued.truncate(8);
            return;
        }
        self.send(message);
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
        messages.append(&mut self.queued);
        messages
    }

    fn project_message(&self) -> Outgoing {
        json!({
            "type": "project",
            "version": self.project_version,
            "project": view::project(&self.session),
            "configured": self.configured,
            "canPick": self.options.picker.is_some(),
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
    opened: Option<Opened>,
    background: Option<(PathBuf, Option<PathBuf>)>,
    options: OpenOptions,
    active: Arc<AtomicBool>,
) -> mpsc::Sender<Request> {
    let (requests, inbox) = mpsc::channel(256);
    let host = Host::new(opened, background, options, active);
    tokio::spawn(host.run(inbox));
    requests
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn connect(host: &mpsc::Sender<Request>) -> broadcast::Receiver<Outgoing> {
        let (reply, hello) = oneshot::channel();
        host.send(Request::Hello(reply)).await.unwrap();
        hello.await.unwrap().1
    }

    /// The next message of `kind`.
    async fn next(receiver: &mut broadcast::Receiver<Outgoing>, kind: &str) -> Value {
        let find = async {
            loop {
                let message: Value = serde_json::from_str(&receiver.recv().await.unwrap()).unwrap();
                if message["type"] == kind {
                    return message;
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(20), find)
            .await
            .unwrap_or_else(|_| panic!("no {kind} message"))
    }

    #[tokio::test]
    async fn a_suite_that_cannot_open_stops_opening() {
        let empty = tempfile::tempdir().unwrap();
        let host = spawn(None, None, OpenOptions::default(), Arc::default());
        let mut messages = connect(&host).await;
        let open = ClientMessage::OpenProject {
            path: empty.path().join("gone").display().to_string(),
            python: None,
        };
        host.send(Request::Client(open)).await.unwrap();
        assert_eq!(next(&mut messages, "opening").await["name"], "gone");
        assert_eq!(next(&mut messages, "opening").await["name"], Value::Null);
    }

    #[tokio::test]
    async fn a_suite_that_is_not_saved_answers_the_window_that_asked() {
        let empty = tempfile::tempdir().unwrap();
        let host = spawn(None, None, OpenOptions::default(), Arc::default());
        let mut messages = connect(&host).await;
        let save = ClientMessage::SaveProfile {
            request: "window-1".into(),
            editing: None,
            profile: profiles::Profile {
                name: "Gone".into(),
                root: empty.path().join("gone"),
                python: None,
            },
        };
        host.send(Request::Client(save)).await.unwrap();
        let answer = next(&mut messages, "profileSaved").await;
        assert_eq!(answer["request"], "window-1");
        let error = answer["error"].as_str().unwrap();
        assert!(error.contains("does not exist"), "{error}");
    }
}
