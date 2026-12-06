//! Environment picker view state and keys (ADR 0002 §6 "environment picker").
//!
//! Phase 2b: the picker agent owns this file and `ui/picker.rs`. Contract:
//! - `App::picker: Option<PickerView>`; `Some` is an open modal. `open_picker`
//!   opens it (key `e`, and `Effect::PromptEnvironment`) with the cursor on
//!   the environment in use; `PickerClose` sets it to `None`.
//! - `App::picker_action(Action, KeyEvent)` is called by the keymap for the
//!   `Picker` context only: `PickerType` (the key's character joins `query`),
//!   `PickerErase`, `Down`/`Up` (cursor over `rows`, wrapping), `PickerSelect`
//!   (`SelectEnvironment{interpreter}` or `SelectRobotCommand` for the row
//!   under the cursor, then close; the core refuses with `EnvironmentLocked`
//!   while a run is active), `PickerRescan` (`RefreshEnvironments`),
//!   `PickerClose`. Return commands; never change `Session` directly.
//! - `rows(session, home, query)` is the single source of the rows both the
//!   keys and the modal use, so the two cannot disagree: a fuzzy subsequence
//!   match over name and displayed path, groups in source order (the robot
//!   command on `PATH` last), each group's best matches first. Group headings
//!   are drawn by the modal and are not rows, so the cursor never lands on one.
use super::App;
use crate::ui::keymap::Action;
use crossterm::event::{KeyCode, KeyEvent};
use robotrun_core::{
    environments::{ActiveEnvironment, EnvSource, Environment},
    protocol::Command,
    session::Session,
};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

/// The picker's view state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickerView {
    pub query: String,
    /// Row of `rows(session, home, query)`.
    pub cursor: usize,
}

/// What a row selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice<'a> {
    Environment(&'a Environment),
    /// `robot.command` on `PATH`.
    RobotCommand,
}

/// One selectable row, as both the keys and the modal see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerRow<'a> {
    pub choice: Choice<'a>,
    /// The name column.
    pub name: String,
    /// The path column: below the project `./…`, below home `~/…`.
    pub path: String,
    /// Character indices of `name` and `path` the query matched.
    pub name_hits: Vec<usize>,
    pub path_hits: Vec<usize>,
    /// The row is what runs use now.
    pub current: bool,
    /// How well the query matched (higher is better; 0 for no query).
    pub score: i32,
}

/// What the `PATH` row's path column says.
pub const ON_PATH: &str = "robot.command on PATH";

/// The heading of the group `choice` belongs to.
pub fn group(choice: Choice<'_>) -> &'static str {
    match choice {
        Choice::RobotCommand => "PATH",
        Choice::Environment(environment) => match environment.source {
            EnvSource::Project => "Project",
            EnvSource::Active => "Active",
            EnvSource::Virtualenvwrapper => "virtualenvwrapper",
            EnvSource::Pyenv => "pyenv",
            EnvSource::Poetry => "Poetry",
            EnvSource::Pipenv => "Pipenv",
            EnvSource::Conda => "conda",
            EnvSource::Hatch => "Hatch",
            EnvSource::Configured => "Configured",
        },
    }
}

/// A query's match in one text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub score: i32,
    /// Matched character indices, ascending.
    pub hits: Vec<usize>,
}

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}
fn boundary(before: char, at: char) -> bool {
    matches!(before, '/' | '\\' | '-' | '_' | '.' | ' ' | '~')
        || (before.is_lowercase() && at.is_uppercase())
        || (before.is_alphabetic() && at.is_ascii_digit())
}

/// Score matched positions: every hit counts, a prefix or word start more
/// (the first hit's most), a hit right after the previous one most; gaps
/// and a late start cost. So contiguous and prefix matches rank first, then
/// shorter gaps.
fn score(text: &[char], hits: &[usize]) -> i32 {
    let mut score = 0i32;
    let mut previous: Option<usize> = None;
    for &at in hits {
        score += 16;
        if at == 0 {
            score += 24;
        } else if boundary(text[at - 1], text[at]) {
            score += if previous.is_none() { 12 } else { 8 };
        }
        match previous {
            Some(previous) if at == previous + 1 => score += 24,
            Some(previous) => {
                let gap = i32::try_from(at - previous - 1).unwrap_or(i32::MAX / 4);
                score -= 3 + gap.min(40);
            }
            None => {}
        }
        previous = Some(at);
    }
    let start = hits
        .first()
        .map_or(0, |&at| i32::try_from(at).unwrap_or(i32::MAX / 4));
    score - start.min(12) / 2
}

/// The best case-insensitive subsequence match of `query` in `text`, if any.
///
/// Every possible start is tried with a greedy forward scan, and each window
/// is tightened by a backward scan from its end, so contiguous and word-start
/// alignments win over the first scattered one.
pub fn fuzzy(query: &str, text: &str) -> Option<Match> {
    let wanted: Vec<char> = query.chars().map(fold).collect();
    if wanted.is_empty() {
        return Some(Match {
            score: 0,
            hits: vec![],
        });
    }
    let original: Vec<char> = text.chars().collect();
    let folded: Vec<char> = original.iter().copied().map(fold).collect();
    let mut best: Option<Match> = None;
    let mut consider = |hits: Vec<usize>| {
        let score = score(&original, &hits);
        if best.as_ref().is_none_or(|best| score > best.score) {
            best = Some(Match { score, hits });
        }
    };
    for start in 0..folded.len() {
        if folded[start] != wanted[0] {
            continue;
        }
        let mut hits = vec![start];
        let mut at = start + 1;
        for &c in &wanted[1..] {
            match (at..folded.len()).find(|&i| folded[i] == c) {
                Some(found) => {
                    hits.push(found);
                    at = found + 1;
                }
                None => break,
            }
        }
        if hits.len() < wanted.len() {
            // A later start cannot match either.
            break;
        }
        // The tightest window ending at the same place.
        let end = hits[hits.len() - 1];
        let mut back = vec![end];
        let mut at = end;
        for &c in wanted[..wanted.len() - 1].iter().rev() {
            if let Some(found) = (0..at).rev().find(|&i| folded[i] == c) {
                back.push(found);
                at = found;
            }
        }
        back.reverse();
        if back.len() == wanted.len() && back != hits {
            consider(back);
        }
        consider(hits);
    }
    best
}

/// Case-insensitive subsequence match.
pub fn matches(query: &str, text: &str) -> bool {
    fuzzy(query, text).is_some()
}

/// `root` for the path column: `./…` below the project, `~/…` below home.
pub fn shown_path(session: &Session, home: Option<&Path>, root: &Path) -> String {
    let shown = super::display_path(&session.project().root, home, root);
    let path = Path::new(&shown);
    if path.is_absolute() || shown.starts_with('~') {
        shown
    } else {
        format!(".{MAIN_SEPARATOR}{shown}")
    }
}

/// Whether runs use `choice` now.
fn current(session: &Session, choice: Choice<'_>) -> bool {
    match (choice, session.environment()) {
        (Choice::Environment(environment), ActiveEnvironment::Environment { interpreter, .. }) => {
            &environment.interpreter == interpreter
        }
        (
            Choice::RobotCommand,
            ActiveEnvironment::Command {
                program,
                python: false,
                ..
            },
        ) => program == &session.config().robot,
        _ => false,
    }
}

/// The rows matching `query`: discovered environments grouped by source in
/// display order, then the robot command on `PATH`. Without a query every
/// row is kept in display order; with one, each group's best matches come
/// first (ties keep display order). `home` is collapsed to `~` in paths.
pub fn rows<'a>(session: &'a Session, home: Option<&Path>, query: &str) -> Vec<PickerRow<'a>> {
    let choices = (session.environments().iter())
        .map(Choice::Environment)
        .chain([Choice::RobotCommand]);
    let mut found: Vec<(usize, PickerRow<'a>)> = vec![];
    for choice in choices {
        let (name, path) = match choice {
            Choice::Environment(environment) => (
                environment.name.clone(),
                shown_path(session, home, &environment.root),
            ),
            Choice::RobotCommand => (session.config().robot.clone(), ON_PATH.to_owned()),
        };
        let by_name = fuzzy(query, &name);
        let by_path = fuzzy(query, &path);
        // A name match reads best: it wins a tie with the path.
        let (score, name_hits, path_hits) = match (by_name, by_path) {
            (None, None) => continue,
            (Some(by_name), Some(by_path)) if by_path.score > by_name.score + 4 => {
                (by_path.score, vec![], by_path.hits)
            }
            (Some(by_name), _) => (by_name.score + 4, by_name.hits, vec![]),
            (None, Some(by_path)) => (by_path.score, vec![], by_path.hits),
        };
        let source = match choice {
            Choice::Environment(environment) => Some(environment.source),
            Choice::RobotCommand => None,
        };
        let rank = source.map_or(usize::MAX, |source| source as usize);
        found.push((
            rank,
            PickerRow {
                choice,
                current: current(session, choice),
                name,
                path,
                name_hits,
                path_hits,
                score: if query.is_empty() { 0 } else { score },
            },
        ));
    }
    // Stable: display order breaks ties.
    found.sort_by(|(a, x), (b, y)| a.cmp(b).then(y.score.cmp(&x.score)));
    found.into_iter().map(|(_, row)| row).collect()
}

/// The row to start on: the best match for a query, else the row in use.
fn initial(rows: &[PickerRow<'_>], query: &str) -> usize {
    if query.is_empty() {
        return rows.iter().position(|row| row.current).unwrap_or(0);
    }
    let mut best = 0;
    for (at, row) in rows.iter().enumerate() {
        if row.score > rows[best].score {
            best = at;
        }
    }
    best
}

/// Who a row is, owned: the interpreter it selects, or the `PATH` row.
/// Row indices change when a rescan or a probe reorders the list; this does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowIdentity {
    Interpreter(PathBuf),
    RobotCommand,
}
impl Choice<'_> {
    pub fn identity(self) -> RowIdentity {
        match self {
            Choice::Environment(environment) => {
                RowIdentity::Interpreter(environment.interpreter.clone())
            }
            Choice::RobotCommand => RowIdentity::RobotCommand,
        }
    }
}

impl App {
    /// The row under the picker's cursor, if the picker is open.
    pub(crate) fn picker_identity(&self) -> Option<RowIdentity> {
        let picker = self.picker.as_ref()?;
        let rows = self.picker_rows(&picker.query);
        let row = rows.get(picker.cursor.min(rows.len().saturating_sub(1)))?;
        Some(row.choice.identity())
    }
    /// Put the picker's cursor back on `identity` after the list changed
    /// (`EnvironmentsDiscovered` after `Ctrl+R`, probes); a row that is gone
    /// leaves the cursor where it was, kept inside the list.
    pub(crate) fn follow_picker(&mut self, identity: Option<RowIdentity>) {
        let Some(picker) = &self.picker else {
            return;
        };
        let rows = self.picker_rows(&picker.query);
        let found = identity
            .and_then(|identity| (rows.iter()).position(|row| row.choice.identity() == identity));
        let cursor = found.unwrap_or_else(|| picker.cursor.min(rows.len().saturating_sub(1)));
        if let Some(picker) = &mut self.picker {
            picker.cursor = cursor;
        }
    }

    /// The picker's rows for `query`.
    pub fn picker_rows(&self, query: &str) -> Vec<PickerRow<'_>> {
        rows(&self.session, self.home.as_deref(), query)
    }

    /// Open the picker with the cursor on the environment in use. An open
    /// picker is left as it is: the first-run prompt must not wipe a query
    /// being typed.
    pub fn open_picker(&mut self) {
        if self.picker.is_some() {
            return;
        }
        let cursor = initial(&self.picker_rows(""), "");
        self.picker = Some(PickerView {
            query: String::new(),
            cursor,
        });
    }

    /// Pasted text joins the query, like typing it.
    pub(crate) fn picker_paste(&mut self, text: &str) {
        let Some(picker) = &self.picker else {
            return;
        };
        let query = format!("{}{text}", picker.query);
        let cursor = initial(&self.picker_rows(&query), &query);
        self.picker = Some(PickerView { query, cursor });
    }

    /// The picker context's keys.
    pub(crate) fn picker_action(&mut self, action: Action, key: KeyEvent) -> Vec<Command> {
        let Some(picker) = &self.picker else {
            return vec![];
        };
        let mut query = picker.query.clone();
        let mut cursor = picker.cursor;
        let length = self.picker_rows(&query).len();
        match action {
            Action::PickerType | Action::PickerErase => {
                match (action, key.code) {
                    (Action::PickerType, KeyCode::Char(c)) => query.push(c),
                    (Action::PickerErase, _) => {
                        query.pop();
                    }
                    _ => return vec![],
                }
                cursor = initial(&self.picker_rows(&query), &query);
            }
            Action::Down if length > 0 => cursor = (cursor.min(length - 1) + 1) % length,
            Action::Up if length > 0 => cursor = (cursor.min(length - 1) + length - 1) % length,
            Action::PickerRescan => return vec![Command::RefreshEnvironments],
            Action::PickerClose => {
                self.picker = None;
                return vec![];
            }
            Action::PickerSelect => {
                let command = match self.picker_rows(&query).get(cursor).map(|row| row.choice) {
                    Some(Choice::Environment(environment)) => Command::SelectEnvironment {
                        interpreter: environment.interpreter.clone(),
                    },
                    Some(Choice::RobotCommand) => Command::SelectRobotCommand,
                    None => return vec![],
                };
                self.picker = None;
                return vec![command];
            }
            _ => return vec![],
        }
        self.picker = Some(PickerView { query, cursor });
        vec![]
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testing::{ctrl, event, press, small, start, typing};
    use robotrun_core::{environments::Probe, protocol::CoreEvent};
    use std::path::PathBuf;

    #[test]
    fn matching_is_a_case_insensitive_subsequence() {
        assert!(matches("", "anything"));
        assert!(matches("vn", ".venv"));
        assert!(matches("VEN", ".venv"));
        assert!(!matches("nev", ".venv"));
    }

    #[test]
    fn fuzzy_prefers_prefixes_runs_and_word_starts_over_scattered_hits() {
        let hits = |query, text| fuzzy(query, text).unwrap().hits;
        let score = |query, text| fuzzy(query, text).unwrap().score;
        // The contiguous alignment is found even when a scattered one comes first.
        assert_eq!(hits("venv", "v_e_n_v venv"), vec![8, 9, 10, 11]);
        assert_eq!(hits("rf", "~/.virtualenvs/rf6"), vec![15, 16]);
        assert_eq!(hits("VE", ".venv"), vec![1, 2]);
        // Prefix > word start > inside a word > scattered.
        assert!(score("ven", "venv") > score("ven", ".venv"));
        assert!(score("ven", ".venv") > score("ven", "eleven"));
        assert!(score("ven", "eleven") > score("ven", "v-e-n"));
        // Shorter gaps first.
        assert!(score("ab", "a_b") > score("ab", "a___b"));
        assert_eq!(fuzzy("x", "venv"), None);
    }

    pub(crate) fn environment(
        name: &str,
        source: EnvSource,
        root: &str,
        probe: Probe,
    ) -> Environment {
        Environment {
            name: name.into(),
            source,
            root: PathBuf::from(root),
            interpreter: PathBuf::from(root).join("bin/python"),
            probe,
        }
    }
    pub(crate) fn ready(python: &str, robot: Option<&str>) -> Probe {
        Probe::Ready {
            python: python.into(),
            robot: robot.map(Into::into),
        }
    }
    /// Environments of four sources, as discovery lists them.
    pub(crate) fn discovered() -> Vec<Environment> {
        vec![
            environment(
                ".venv",
                EnvSource::Project,
                "/home/user/w/demo/.venv",
                ready("3.12.3", Some("7.1.1")),
            ),
            environment(
                "venv",
                EnvSource::Project,
                "/home/user/w/demo/venv",
                ready("3.11.9", None),
            ),
            environment(
                "rf6",
                EnvSource::Virtualenvwrapper,
                "/home/user/.virtualenvs/rf6",
                ready("3.11.9", Some("6.1.1")),
            ),
            environment(
                "3.12.3",
                EnvSource::Pyenv,
                "/home/user/.pyenv/versions/3.12.3",
                Probe::Pending,
            ),
            environment(
                "base",
                EnvSource::Conda,
                "/opt/miniconda3",
                Probe::Failed("python did not answer".into()),
            ),
        ]
    }
    /// An app whose session discovered `discovered()`, home `/home/user`.
    pub(crate) fn with_environments() -> (tempfile::TempDir, App) {
        let (directory, mut app) = small();
        app.home = Some(PathBuf::from("/home/user"));
        event(&mut app, CoreEvent::EnvironmentsDiscovered(discovered()));
        (directory, app)
    }
    fn names(rows: &[PickerRow<'_>]) -> Vec<String> {
        rows.iter().map(|row| row.name.clone()).collect()
    }
    fn toast(app: &App) -> String {
        app.toast
            .as_ref()
            .map(|toast| toast.text.clone())
            .unwrap_or_default()
    }
    fn cursor(app: &App) -> usize {
        app.picker.as_ref().unwrap().cursor
    }
    fn under_cursor(app: &App) -> String {
        let picker = app.picker.as_ref().unwrap();
        app.picker_rows(&picker.query)[picker.cursor].name.clone()
    }

    #[test]
    fn rows_are_grouped_in_source_order_with_path_last() {
        let (_directory, app) = with_environments();
        let rows = app.picker_rows("");
        assert_eq!(
            names(&rows),
            [".venv", "venv", "rf6", "3.12.3", "base", "robot"]
        );
        let groups: Vec<_> = rows.iter().map(|row| group(row.choice)).collect();
        assert_eq!(
            groups,
            [
                "Project",
                "Project",
                "virtualenvwrapper",
                "pyenv",
                "conda",
                "PATH"
            ]
        );
        let paths: Vec<_> = rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "~/w/demo/.venv",
                "~/w/demo/venv",
                "~/.virtualenvs/rf6",
                "~/.pyenv/versions/3.12.3",
                "/opt/miniconda3",
                ON_PATH
            ]
        );
    }

    #[test]
    fn paths_below_the_project_read_relative() {
        let (_directory, mut app) = small();
        let root = app.session.project().root.join(".venv");
        let found = environment(
            ".venv",
            EnvSource::Project,
            &root.to_string_lossy(),
            Probe::Pending,
        );
        event(&mut app, CoreEvent::EnvironmentsDiscovered(vec![found]));
        assert_eq!(
            app.picker_rows("")[0].path,
            format!(".{MAIN_SEPARATOR}.venv")
        );
    }

    #[test]
    fn a_query_keeps_groups_in_source_order_with_their_best_matches_first() {
        let (_directory, app) = with_environments();
        let rows = app.picker_rows("ven");
        // `venv` (a prefix) beats `.venv` (a word start) inside Project; rf6
        // and 3.12.3 match through their paths, later in the order.
        assert_eq!(names(&rows), ["venv", ".venv", "rf6", "3.12.3"]);
        assert_eq!(rows[0].name_hits, [0, 1, 2]);
        assert_eq!(rows[1].name_hits, [1, 2, 3]);
        assert!(rows[2].name_hits.is_empty());
        assert_eq!(rows[2].path_hits, [3, 10, 11]);
        // The PATH row matches its path text.
        assert_eq!(names(&app.picker_rows("PATH")), ["robot"]);
        assert!(app.picker_rows("zzz").is_empty());
    }

    #[test]
    fn the_cursor_starts_on_the_environment_in_use() {
        let (_directory, mut app) = with_environments();
        // Nothing picked: `robot.command` on PATH is in use.
        press(&mut app, KeyCode::Char('e'));
        assert_eq!(under_cursor(&app), "robot");
        assert!(app.picker_rows("").last().unwrap().current);
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.picker, None);
        let interpreter = PathBuf::from("/home/user/.virtualenvs/rf6/bin/python");
        crate::testing::command(&mut app, Command::SelectEnvironment { interpreter });
        press(&mut app, KeyCode::Char('e'));
        assert_eq!(under_cursor(&app), "rf6");
        let current: Vec<_> = (app.picker_rows("").iter())
            .filter(|row| row.current)
            .map(|row| row.name.clone())
            .collect();
        assert_eq!(current, ["rf6"]);
    }

    #[test]
    fn the_cursor_moves_over_rows_only_and_wraps() {
        let (_directory, mut app) = with_environments();
        press(&mut app, KeyCode::Char('e'));
        assert_eq!(cursor(&app), 5);
        press(&mut app, KeyCode::Down);
        assert_eq!(under_cursor(&app), ".venv");
        press(&mut app, KeyCode::Up);
        assert_eq!(under_cursor(&app), "robot");
        ctrl(&mut app, 'p');
        assert_eq!(under_cursor(&app), "base");
        // From the last Project row the next row is rf6: the
        // virtualenvwrapper heading between them is not a row.
        for _ in 0..3 {
            ctrl(&mut app, 'n');
        }
        assert_eq!(under_cursor(&app), "venv");
        ctrl(&mut app, 'n');
        assert_eq!(under_cursor(&app), "rf6");
    }

    #[test]
    fn typing_filters_and_jumps_to_the_best_match_and_erasing_returns() {
        let (_directory, mut app) = with_environments();
        press(&mut app, KeyCode::Char('e'));
        typing(&mut app, "rf");
        assert_eq!(app.picker.as_ref().unwrap().query, "rf");
        assert_eq!(under_cursor(&app), "rf6");
        typing(&mut app, "x");
        assert_eq!(cursor(&app), 0);
        assert!(app.picker_rows("rfx").is_empty());
        // Enter on no rows does nothing and keeps the picker.
        assert!(press(&mut app, KeyCode::Enter).is_empty());
        assert!(app.picker.is_some());
        for _ in 0..3 {
            press(&mut app, KeyCode::Backspace);
        }
        assert_eq!(app.picker.as_ref().unwrap().query, "");
        assert_eq!(under_cursor(&app), "robot");
        // `j`, `k`, `q` are text here.
        typing(&mut app, "q");
        assert!(app.picker.is_some());
    }

    #[test]
    fn enter_selects_the_environment_or_the_path_command() {
        let (_directory, mut app) = with_environments();
        press(&mut app, KeyCode::Char('e'));
        typing(&mut app, "rf6");
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.picker, None);
        assert_eq!(toast(&app), "Using rf6 · Robot 6.1.1");
        assert_eq!(
            app.session.environment(),
            &ActiveEnvironment::Environment {
                interpreter: "/home/user/.virtualenvs/rf6/bin/python".into(),
                reason: robotrun_core::environments::EnvReason::Picked,
            }
        );
        // A row without Robot is selectable; the core warns.
        press(&mut app, KeyCode::Char('e'));
        typing(&mut app, "venv");
        assert_eq!(under_cursor(&app), "venv");
        press(&mut app, KeyCode::Enter);
        assert_eq!(toast(&app), "venv has no Robot Framework installed");
        // The PATH row sends SelectRobotCommand.
        press(&mut app, KeyCode::Char('e'));
        typing(&mut app, "PATH");
        let commands = app.picker_action(Action::PickerSelect, KeyEvent::from(KeyCode::Enter));
        assert_eq!(commands, [Command::SelectRobotCommand]);
        assert_eq!(app.picker, None);
    }

    #[test]
    fn rescan_asks_the_core_and_keeps_the_picker_open() {
        let (_directory, mut app) = with_environments();
        press(&mut app, KeyCode::Char('e'));
        typing(&mut app, "r");
        let before = app.picker.clone();
        let commands = app.picker_action(
            Action::PickerRescan,
            KeyEvent::new(KeyCode::Char('r'), crossterm::event::KeyModifiers::CONTROL),
        );
        assert_eq!(commands, [Command::RefreshEnvironments]);
        assert_eq!(app.picker, before);
    }

    #[test]
    fn a_rescan_keeps_the_cursor_on_the_same_environment() {
        let (_directory, mut app) = with_environments();
        press(&mut app, KeyCode::Char('e'));
        while under_cursor(&app) != "rf6" {
            press(&mut app, KeyCode::Down);
        }
        let row = cursor(&app);
        // The rescan finds a new project environment above it.
        let mut found = discovered();
        found.insert(
            0,
            environment(
                "env",
                EnvSource::Project,
                "/home/user/work/demo/env",
                Probe::Pending,
            ),
        );
        event(&mut app, CoreEvent::EnvironmentsDiscovered(found));
        assert_eq!(under_cursor(&app), "rf6");
        assert_eq!(cursor(&app), row + 1);
        // The PATH row is followed the same way.
        while under_cursor(&app) != "robot" {
            press(&mut app, KeyCode::Down);
        }
        event(&mut app, CoreEvent::EnvironmentsDiscovered(discovered()));
        assert_eq!(under_cursor(&app), "robot");
    }

    #[test]
    fn the_first_run_prompt_keeps_a_query_being_typed() {
        let (_directory, mut app) = with_environments();
        press(&mut app, KeyCode::Char('e'));
        typing(&mut app, "rf");
        let before = app.picker.clone();
        let mut out = vec![];
        app.react(
            vec![robotrun_core::protocol::Effect::PromptEnvironment],
            std::time::Instant::now(),
            &mut out,
        );
        assert_eq!(app.picker, before);
        assert_eq!(app.picker.as_ref().unwrap().query, "rf");
    }

    /// The first-run prompt, as the session sends it once probes settle.
    fn prompt(app: &mut App) {
        let mut out = vec![];
        let effects = vec![robotrun_core::protocol::Effect::PromptEnvironment];
        app.react(effects, std::time::Instant::now(), &mut out);
        // Every entry point of the loop ends this way.
        app.apply(vec![], std::time::Instant::now());
    }

    #[test]
    fn the_first_run_prompt_waits_until_no_text_field_is_in_edit() {
        let (_directory, mut app) = with_environments();
        // The explorer's search: typing goes on into the search, not the picker.
        press(&mut app, KeyCode::Char('/'));
        typing(&mut app, "rf");
        prompt(&mut app);
        assert_eq!(app.picker, None);
        typing(&mut app, "6");
        assert_eq!(app.session.filter().search, "rf6");
        assert_eq!(app.contexts()[0], crate::ui::keymap::Context::FilterInput);
        // Finishing the field opens it, once.
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.picker.as_ref().map(|p| p.query.as_str()), Some(""));
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.picker, None);
        press(&mut app, KeyCode::Char('j'));
        assert_eq!(app.picker, None);
        // The filter popup (a form of fields) waits for Esc or Enter too.
        press(&mut app, KeyCode::Char('f'));
        prompt(&mut app);
        press(&mut app, KeyCode::Char('e'));
        typing(&mut app, "x");
        assert_eq!(app.picker, None);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.picker, None, "the popup is still open");
        press(&mut app, KeyCode::Esc);
        assert!(app.picker.is_some());
        // Without a field in edit the prompt opens at once.
        let (_directory, mut app) = with_environments();
        prompt(&mut app);
        assert!(app.picker.is_some());
    }

    #[test]
    fn a_paste_joins_the_picker_query() {
        let (_directory, mut app) = with_environments();
        press(&mut app, KeyCode::Char('e'));
        app.paste("rf\n", std::time::Instant::now());
        app.paste("6", std::time::Instant::now());
        assert_eq!(app.picker.as_ref().unwrap().query, "rf6");
        assert_eq!(under_cursor(&app), "rf6");
    }

    #[test]
    fn the_picker_opens_during_a_run_but_selecting_is_locked() {
        let (_directory, mut app) = with_environments();
        start(&mut app, "Suite");
        press(&mut app, KeyCode::Char('e'));
        assert!(app.picker.is_some());
        typing(&mut app, "rf6");
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            toast(&app),
            "Wait for the active run before changing the environment"
        );
        assert!(!matches!(
            app.session.environment(),
            ActiveEnvironment::Environment { .. }
        ));
    }
}
