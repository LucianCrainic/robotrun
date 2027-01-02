//! The run environment editor (`E`, ADR 0003 D2) and the list of runs in
//! progress (`a` in History, ADR 0003 D5): view state and keys.
//!
//! The editor changes one override layer at a time, the *next run* layer or
//! the *every run* one (Tab switches), and sends the whole layer as
//! `SetOverrides`, as the GUI does. `rows` is the single source of what the
//! keys act on and what `ui/overrides.rs` draws. Values whose names suggest a
//! secret are never drawn: they show `••••••`, and typing one is masked.
use super::App;
use crate::ui::keymap::Action;
use crossterm::event::{KeyCode, KeyEvent};
use robotrun_core::{
    overrides::{
        EnvEntry, MASK, OFF, ON, Origin, OverrideScope, Overrides, SettingRow, is_sensitive,
    },
    protocol::Command,
    robot_options::{self, Kind, OUTPUT_DIR},
};

/// The editor's view state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverridesView {
    /// The layer the keys change.
    pub scope: OverrideScope,
    /// Index into `rows`.
    pub cursor: usize,
    /// First row drawn; the renderer keeps the cursor in view.
    pub offset: usize,
    /// Narrows the options by name or description, and the variables by name
    /// or value.
    pub query: String,
    /// Only rows an override layer changes.
    pub only_overridden: bool,
    /// The environment the next run gets: read from RobotRun's own
    /// environment when the editor opens and after each change, not per frame.
    pub env: Vec<EnvEntry>,
    pub input: Option<OverrideInput>,
}

/// A text field of the editor in edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverrideInput {
    pub target: Target,
    pub text: String,
    /// Why Enter did not take the text.
    pub error: Option<String>,
}

/// What a text field sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// The filter (`/`): changes as it is typed.
    Search,
    /// A Robot setting of `settings`, by key; a list is shell words.
    Setting(&'static str),
    /// Where the project's runs are kept, whichever layer is edited.
    ResultsDir,
    Variable(String),
    /// `NAME=value` (or `NAME:value`).
    NewVariable,
    Env(String),
    /// `NAME=value`.
    NewEnv,
}

impl OverrideInput {
    /// Whether the field's value is drawn masked: a value of a variable whose
    /// name suggests a secret.
    pub fn secret(&self) -> bool {
        match &self.target {
            Target::Variable(name) | Target::Env(name) => is_sensitive(name),
            Target::NewVariable | Target::NewEnv => {
                split_assignment(&self.text).is_some_and(|(name, _)| is_sensitive(name))
            }
            Target::Search | Target::Setting(_) | Target::ResultsDir => false,
        }
    }
    /// The field as drawn: a secret's value as bullets, its name kept.
    pub fn shown(&self) -> String {
        if !self.secret() {
            return self.text.clone();
        }
        let bullets = |text: &str| "•".repeat(text.chars().count());
        match &self.target {
            Target::NewVariable | Target::NewEnv => match self.text.find(['=', ':']) {
                Some(at) => format!("{}{}", &self.text[..=at], bullets(&self.text[at + 1..])),
                None => self.text.clone(),
            },
            _ => bullets(&self.text),
        }
    }
    /// What the field asks for, before the text.
    pub fn prompt(&self) -> String {
        match &self.target {
            Target::Search => "filter".into(),
            Target::Setting(key) => robot_options::by_key(key)
                .map_or("Setting", |option| option.label)
                .into(),
            Target::ResultsDir => "Results folder".into(),
            Target::Variable(name) => format!("Robot variable {name}"),
            Target::NewVariable => "Robot variable".into(),
            Target::Env(name) => format!("${name}"),
            Target::NewEnv => "environment variable".into(),
        }
    }
}

/// One Robot variable: its value per layer (`base` is the configuration's,
/// masked when its name suggests a secret).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariableRow {
    pub name: String,
    pub base: Option<String>,
    pub persistent: Option<String>,
    pub run: Option<String>,
}
impl VariableRow {
    pub fn sensitive(&self) -> bool {
        is_sensitive(&self.name)
    }
    /// What the next run passes, and from which layer.
    pub fn effective(&self) -> (Option<&str>, Origin) {
        match (&self.run, &self.persistent, &self.base) {
            (Some(value), _, _) => (Some(value), Origin::Run),
            (None, Some(value), _) => (Some(value), Origin::Persistent),
            (None, None, value) => (value.as_deref(), Origin::Inherited),
        }
    }
}

/// The editor's sections, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Settings,
    Variables,
    Environment,
}
impl Section {
    pub fn title(self) -> &'static str {
        match self {
            Section::Settings => "ROBOT SETTINGS",
            Section::Variables => "ROBOT VARIABLES",
            Section::Environment => "ENVIRONMENT VARIABLES",
        }
    }
}

/// One row the cursor can be on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Setting(SettingRow),
    Variable(VariableRow),
    Env(EnvEntry),
}
impl Row {
    pub fn section(&self) -> Section {
        match self {
            Row::Setting(_) => Section::Settings,
            Row::Variable(_) => Section::Variables,
            Row::Env(_) => Section::Environment,
        }
    }
    /// An override layer changes the row.
    pub fn overridden(&self) -> bool {
        match self {
            Row::Setting(row) => !row.persistent.is_empty() || !row.run.is_empty(),
            Row::Variable(row) => row.persistent.is_some() || row.run.is_some(),
            Row::Env(entry) => entry.persistent.is_some() || entry.run.is_some(),
        }
    }
}

/// `NAME=value` or `NAME:value`, split at the first separator.
fn split_assignment(text: &str) -> Option<(&str, &str)> {
    let at = text.find(['=', ':'])?;
    Some((text[..at].trim(), &text[at + 1..]))
}

/// The items of a list as one line of shell words: plain words as they are,
/// others in single quotes (`'` itself as `'\''`).
pub fn join_words(items: &[String]) -> String {
    let quote = |item: &String| {
        if !item.is_empty()
            && !item
                .chars()
                .any(|c| c.is_whitespace() || "'\"\\".contains(c))
        {
            item.clone()
        } else {
            format!("'{}'", item.replace('\'', r"'\''"))
        }
    };
    items.iter().map(quote).collect::<Vec<_>>().join(" ")
}

/// Shell words: whitespace separates, `'…'` keeps everything, `"…"` keeps
/// everything but `\"` and `\\`, a backslash outside quotes keeps the next
/// character.
pub fn split_words(line: &str) -> Result<Vec<String>, String> {
    let mut words = vec![];
    let mut word = String::new();
    let mut started = false;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("a ' quote is not closed".into()),
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\')) => word.push(c),
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err("a \" quote is not closed".into()),
                        },
                        Some(c) => word.push(c),
                        None => return Err("a \" quote is not closed".into()),
                    }
                }
            }
            '\\' => {
                started = true;
                word.push(chars.next().unwrap_or('\\'));
            }
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// Every row, by section, narrowed by `query` and `only_overridden`.
pub fn rows(
    settings: Vec<SettingRow>,
    persistent: &Overrides,
    run: &Overrides,
    env: &[EnvEntry],
    query: &str,
    only_overridden: bool,
) -> Vec<Row> {
    let query = query.trim().to_lowercase();
    let matches = |name: &str, value: Option<&str>, sensitive: bool| {
        query.is_empty()
            || name.to_lowercase().contains(&query)
            || (!sensitive && value.is_some_and(|value| value.to_lowercase().contains(&query)))
    };
    let mut rows = vec![];
    let mut base_variables = vec![];
    for row in settings {
        if row.key == "variables" {
            base_variables = row.base;
            continue;
        }
        if query.is_empty()
            || [row.label, &row.option, row.help]
                .iter()
                .any(|text| text.to_lowercase().contains(&query))
        {
            rows.push(Row::Setting(row));
        }
    }
    // Robot variables by name: the configuration's (masked), then the layers'.
    let mut variables: Vec<VariableRow> = vec![];
    fn entry<'a>(variables: &'a mut Vec<VariableRow>, name: &str) -> &'a mut VariableRow {
        let at = match variables.iter().position(|row| row.name == name) {
            Some(at) => at,
            None => {
                variables.push(VariableRow {
                    name: name.to_owned(),
                    base: None,
                    persistent: None,
                    run: None,
                });
                variables.len() - 1
            }
        };
        &mut variables[at]
    }
    for variable in &base_variables {
        let (name, value) = variable.split_once(':').unwrap_or((variable, ""));
        entry(&mut variables, name).base = Some(value.to_owned());
    }
    for (name, value) in &persistent.variables {
        entry(&mut variables, name).persistent = Some(value.clone());
    }
    for (name, value) in &run.variables {
        entry(&mut variables, name).run = Some(value.clone());
    }
    variables.sort_by(|a, b| a.name.cmp(&b.name));
    for variable in variables {
        let (value, _) = variable.effective();
        if matches(&variable.name, value, variable.sensitive()) {
            rows.push(Row::Variable(variable));
        }
    }
    for entry in env {
        if matches(&entry.name, entry.value.as_deref(), entry.sensitive) {
            rows.push(Row::Env(entry.clone()));
        }
    }
    if only_overridden {
        rows.retain(Row::overridden);
    }
    rows
}

/// A value as drawn: masked when `sensitive`.
pub fn shown(value: &str, sensitive: bool) -> String {
    if sensitive && !value.is_empty() {
        MASK.into()
    } else {
        value.to_owned()
    }
}

impl App {
    /// The editor is open.
    pub fn overrides_open(&self) -> bool {
        self.overrides.is_some()
    }

    /// Open the editor on the *next run* layer.
    pub fn open_overrides(&mut self) {
        if self.overrides.is_some() {
            return;
        }
        self.overrides = Some(OverridesView {
            scope: OverrideScope::Run,
            cursor: 0,
            offset: 0,
            query: String::new(),
            only_overridden: false,
            env: self.session.run_environment_view(),
            input: None,
        });
    }

    /// The editor's rows for its state.
    pub fn override_rows(&self) -> Vec<Row> {
        let Some(view) = &self.overrides else {
            return vec![];
        };
        rows(
            self.session.override_settings(),
            self.session.overrides(OverrideScope::Persistent),
            self.session.overrides(OverrideScope::Run),
            &view.env,
            &view.query,
            view.only_overridden,
        )
    }

    /// After commands: the environment view follows the layers, and the
    /// cursor stays on a row.
    pub(super) fn refresh_overrides(&mut self) {
        if self.overrides.is_none() {
            return;
        }
        let env = self.session.run_environment_view();
        if let Some(view) = &mut self.overrides {
            view.env = env;
        }
        let length = self.override_rows().len();
        if let Some(view) = &mut self.overrides {
            view.cursor = view.cursor.min(length.saturating_sub(1));
        }
    }

    /// Pasted text joins the field in edit.
    pub(crate) fn overrides_paste(&mut self, text: &str) {
        if let Some(input) = self.overrides.as_mut().and_then(|view| view.input.as_mut()) {
            input.text.push_str(text);
            input.error = None;
            if input.target == Target::Search {
                let query = input.text.clone();
                self.set_override_query(query);
            }
        }
    }

    fn set_override_query(&mut self, query: String) {
        if let Some(view) = &mut self.overrides {
            view.query = query;
            view.cursor = 0;
            view.offset = 0;
        }
    }

    /// The editor's keys (not in a text field).
    pub(crate) fn overrides_action(&mut self, action: Action) -> Vec<Command> {
        let Some(view) = &self.overrides else {
            return vec![];
        };
        let rows = self.override_rows();
        let length = rows.len();
        let scope = view.scope;
        let mut cursor = view.cursor.min(length.saturating_sub(1));
        let row = rows.get(cursor).cloned();
        let mut commands = vec![];
        match action {
            Action::CloseOverrides => {
                self.overrides = None;
                return vec![];
            }
            Action::Down if length > 0 => cursor = (cursor + 1).min(length - 1),
            Action::Up => cursor = cursor.saturating_sub(1),
            Action::PageDown if length > 0 => cursor = (cursor + super::PAGE).min(length - 1),
            Action::PageUp => cursor = cursor.saturating_sub(super::PAGE),
            Action::Top => cursor = 0,
            Action::Bottom => cursor = length.saturating_sub(1),
            Action::OverridesScope => {
                if let Some(view) = &mut self.overrides {
                    view.scope = match view.scope {
                        OverrideScope::Run => OverrideScope::Persistent,
                        OverrideScope::Persistent => OverrideScope::Run,
                    };
                }
            }
            Action::OverridesOnlyChanged => {
                if let Some(view) = &mut self.overrides {
                    view.only_overridden = !view.only_overridden;
                    view.cursor = 0;
                    view.offset = 0;
                }
                return vec![];
            }
            Action::Search => {
                let text = view.query.clone();
                self.start_input(Target::Search, text);
            }
            Action::OverridesAdd => {
                let target = match row.as_ref().map(Row::section) {
                    Some(Section::Environment) => Target::NewEnv,
                    _ => Target::NewVariable,
                };
                self.start_input(target, String::new());
            }
            Action::OverridesEdit => match &row {
                Some(Row::Setting(setting)) if setting.key == OUTPUT_DIR => {
                    let text = setting.effective.first().cloned().unwrap_or_default();
                    self.start_input(Target::ResultsDir, text);
                }
                // A switch: this layer's value cycles unset → on → off.
                Some(Row::Setting(setting)) if setting.kind == Kind::Flag => {
                    let layer = match scope {
                        OverrideScope::Run => &setting.run,
                        OverrideScope::Persistent => &setting.persistent,
                    };
                    let next = match layer.first().map(String::as_str) {
                        None => Some(ON),
                        Some(ON) => Some(OFF),
                        Some(_) => None,
                    };
                    commands.extend(self.set_option(setting.key, next.map(str::to_owned)));
                }
                Some(Row::Setting(SettingRow {
                    option,
                    kind: Kind::Managed(why),
                    ..
                })) => self.toast_error(format!("RobotRun manages {option}. {why}")),
                Some(Row::Setting(setting)) => {
                    let layer = match scope {
                        OverrideScope::Run => &setting.run,
                        OverrideScope::Persistent => &setting.persistent,
                    };
                    let text = if setting.list {
                        join_words(layer)
                    } else {
                        layer.first().cloned().unwrap_or_default()
                    };
                    self.start_input(Target::Setting(setting.key), text);
                }
                Some(Row::Variable(variable)) => {
                    let layer = match scope {
                        OverrideScope::Run => &variable.run,
                        OverrideScope::Persistent => &variable.persistent,
                    };
                    // A secret is typed anew; anything else starts from what
                    // this layer, else the run, has.
                    let text = if variable.sensitive() {
                        String::new()
                    } else {
                        (layer.clone())
                            .or_else(|| variable.effective().0.map(str::to_owned))
                            .unwrap_or_default()
                    };
                    self.start_input(Target::Variable(variable.name.clone()), text);
                }
                Some(Row::Env(entry)) => {
                    let text = if entry.sensitive {
                        String::new()
                    } else {
                        entry.value.clone().unwrap_or_default()
                    };
                    self.start_input(Target::Env(entry.name.clone()), text);
                }
                None => {}
            },
            Action::OverridesUnset => match &row {
                Some(Row::Env(entry)) => {
                    let mut layer = self.session.overrides(scope).clone();
                    layer.env.remove(&entry.name);
                    layer.unset_env.insert(entry.name.clone());
                    commands.push(set(scope, layer));
                }
                _ => self.toast_error("Only environment variables can be unset".into()),
            },
            Action::OverridesReset => {
                let mut layer = self.session.overrides(scope).clone();
                match &row {
                    Some(Row::Setting(setting)) if setting.key == OUTPUT_DIR => {
                        commands.push(Command::SetResultsDir { dir: None });
                    }
                    Some(Row::Setting(setting)) => {
                        commands.extend(self.set_option(setting.key, None));
                    }
                    Some(Row::Variable(variable)) => {
                        layer.variables.remove(&variable.name);
                    }
                    Some(Row::Env(entry)) => {
                        layer.env.remove(&entry.name);
                        layer.unset_env.remove(&entry.name);
                    }
                    None => {}
                }
                if &layer != self.session.overrides(scope) {
                    commands.push(set(scope, layer));
                }
            }
            Action::OverridesClear => commands.push(Command::ResetOverrides { scope: Some(scope) }),
            Action::OverridesRestore => commands.push(Command::ResetOverrides { scope: None }),
            _ => return vec![],
        }
        if let Some(view) = &mut self.overrides {
            view.cursor = cursor;
        }
        commands
    }

    /// Put `values` in the edited layer for the option `key`.
    fn set_option(&self, key: &str, values: impl IntoIterator<Item = String>) -> Option<Command> {
        let scope = self.overrides.as_ref()?.scope;
        let mut layer = self.session.overrides(scope).clone();
        let values = values.into_iter().collect();
        layer.set_values(robot_options::by_key(key)?, values);
        (&layer != self.session.overrides(scope)).then(|| set(scope, layer))
    }

    fn start_input(&mut self, target: Target, text: String) {
        if let Some(view) = &mut self.overrides {
            view.input = Some(OverrideInput {
                target,
                text,
                error: None,
            });
        }
    }

    /// The keys of a text field of the editor.
    pub(crate) fn override_input_action(&mut self, action: Action, key: KeyEvent) -> Vec<Command> {
        let Some(view) = &mut self.overrides else {
            return vec![];
        };
        let Some(input) = &mut view.input else {
            return vec![];
        };
        match action {
            Action::InputType | Action::InputErase => {
                match (action, key.code) {
                    (Action::InputType, KeyCode::Char(c)) => input.text.push(c),
                    (Action::InputErase, _) => {
                        input.text.pop();
                    }
                    _ => return vec![],
                }
                input.error = None;
                if input.target == Target::Search {
                    let query = input.text.clone();
                    self.set_override_query(query);
                }
                vec![]
            }
            Action::InputCancel => {
                if input.target == Target::Search {
                    self.set_override_query(String::new());
                }
                if let Some(view) = &mut self.overrides {
                    view.input = None;
                }
                vec![]
            }
            Action::InputApply => {
                let input = input.clone();
                let scope = view.scope;
                if input.target == Target::Search {
                    view.input = None;
                    return vec![];
                }
                if input.target == Target::ResultsDir {
                    view.input = None;
                    let dir = Some(input.text.trim().to_owned()).filter(|dir| !dir.is_empty());
                    return vec![Command::SetResultsDir { dir }];
                }
                match self.applied(&input, scope) {
                    Ok(layer) => {
                        if let Some(view) = &mut self.overrides {
                            view.input = None;
                        }
                        if &layer == self.session.overrides(scope) {
                            vec![]
                        } else {
                            vec![set(scope, layer)]
                        }
                    }
                    Err(error) => {
                        if let Some(input) =
                            self.overrides.as_mut().and_then(|view| view.input.as_mut())
                        {
                            input.error = Some(error);
                        }
                        vec![]
                    }
                }
            }
            _ => vec![],
        }
    }

    /// The layer `scope` with `input` applied; an error keeps the field open.
    fn applied(&self, input: &OverrideInput, scope: OverrideScope) -> Result<Overrides, String> {
        let mut layer = self.session.overrides(scope).clone();
        let text = input.text.as_str();
        match &input.target {
            Target::Search | Target::ResultsDir => {}
            Target::Setting(key) => {
                let Some(option) = robot_options::by_key(key) else {
                    return Ok(layer);
                };
                let text = text.trim();
                let values = if option.kind == Kind::List {
                    split_words(text)?
                } else {
                    (!text.is_empty())
                        .then(|| text.to_owned())
                        .into_iter()
                        .collect()
                };
                layer.set_values(option, values);
            }
            // An empty value removes this layer's override.
            Target::Variable(name) => {
                if text.is_empty() {
                    layer.variables.remove(name);
                } else {
                    layer.variables.insert(name.clone(), text.to_owned());
                }
            }
            Target::Env(name) => {
                if text.is_empty() {
                    layer.env.remove(name);
                } else {
                    layer.env.insert(name.clone(), text.to_owned());
                }
                layer.unset_env.remove(name);
            }
            Target::NewVariable | Target::NewEnv => {
                let Some((name, value)) =
                    split_assignment(text).filter(|(name, _)| !name.is_empty())
                else {
                    return Err("Type NAME=value".into());
                };
                if input.target == Target::NewVariable {
                    layer.variables.insert(name.to_owned(), value.to_owned());
                } else {
                    // `:` belongs to the value of an environment variable.
                    let (name, value) = text.split_once('=').ok_or("Type NAME=value")?;
                    let name = name.trim();
                    layer.env.insert(name.to_owned(), value.to_owned());
                    layer.unset_env.remove(name);
                }
            }
        }
        layer.validate().map_err(|error| format!("{error:#}"))?;
        Ok(layer)
    }

    // ---- runs in progress ----

    /// Open the list of other runs in progress, if there are any.
    pub(crate) fn open_attach(&mut self) {
        if self.session.live_runs().is_empty() {
            self.toast_info("No other run of this project is in progress".into());
            return;
        }
        self.attach = Some(0);
    }

    /// The keys of the list of runs in progress.
    pub(crate) fn attach_action(&mut self, action: Action) -> Vec<Command> {
        let Some(cursor) = self.attach else {
            return vec![];
        };
        let runs = self.session.live_runs();
        let length = runs.len();
        let cursor = cursor.min(length.saturating_sub(1));
        match action {
            Action::Down if length > 0 => self.attach = Some((cursor + 1) % length),
            Action::Up if length > 0 => self.attach = Some((cursor + length - 1) % length),
            Action::AttachRun => {
                self.attach = None;
                if let Some(run) = runs.get(cursor) {
                    return vec![Command::AttachRun { id: run.id.clone() }];
                }
            }
            Action::CloseAttach => self.attach = None,
            _ => {}
        }
        vec![]
    }
}

fn set(scope: OverrideScope, layer: Overrides) -> Command {
    Command::SetOverrides {
        scope,
        overrides: Box::new(layer),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_words_round_trip() {
        let items: Vec<String> = ["smoke", "NOT slow", "it's", "a\"b", ""]
            .map(String::from)
            .to_vec();
        let line = join_words(&items);
        assert_eq!(line, r#"smoke 'NOT slow' 'it'\''s' 'a"b' ''"#);
        assert_eq!(split_words(&line).unwrap(), items);
        assert_eq!(
            split_words(r#"--name "My \"suite\"" a\ b"#).unwrap(),
            ["--name", "My \"suite\"", "a b"]
        );
        assert!(split_words("'open").is_err());
        assert!(split_words("").unwrap().is_empty());
    }

    #[test]
    fn a_secret_is_typed_masked() {
        let input = OverrideInput {
            target: Target::NewEnv,
            text: "API_TOKEN=abc".into(),
            error: None,
        };
        assert!(input.secret());
        assert_eq!(input.shown(), "API_TOKEN=•••");
        let input = OverrideInput {
            target: Target::Env("GREETING".into()),
            text: "hello".into(),
            error: None,
        };
        assert_eq!(input.shown(), "hello");
        let input = OverrideInput {
            target: Target::Variable("PASSWORD".into()),
            text: "hunter2".into(),
            error: None,
        };
        assert_eq!(input.shown(), "•••••••");
    }

    // ---- the editor, through its keys ----

    use crate::testing::{live_runs, press, screen, small, typing};
    use robotrun_core::protocol::{CoreEvent, Effect};
    use std::time::Instant;

    fn run_layer(app: &App) -> &Overrides {
        app.session.overrides(OverrideScope::Run)
    }
    /// Put the cursor on the setting labelled `label`.
    fn to_setting(app: &mut App, label: &str) {
        press(app, KeyCode::Char('g'));
        while !matches!(
            app.override_rows().get(app.overrides.as_ref().unwrap().cursor),
            Some(Row::Setting(row)) if row.label == label
        ) {
            press(app, KeyCode::Down);
        }
    }

    #[test]
    fn settings_are_edited_in_the_layer_tab_chooses() {
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('E'));
        assert_eq!(app.mode(), "RUN ENV");
        to_setting(&mut app, "Log title");
        press(&mut app, KeyCode::Enter);
        typing(&mut app, "Nightly");
        press(&mut app, KeyCode::Enter);
        assert_eq!(run_layer(&app).log_title.as_deref(), Some("Nightly"));
        // Every run: saved with the project state.
        press(&mut app, KeyCode::Tab);
        to_setting(&mut app, "Include tags");
        press(&mut app, KeyCode::Enter);
        typing(&mut app, "smoke 'NOT slow'");
        // (Saving it with the project state is the core's: tests/overrides.rs.)
        press(&mut app, KeyCode::Enter);
        let saved = app.session.overrides(OverrideScope::Persistent);
        assert_eq!(saved.include, ["smoke", "NOT slow"]);
        assert!(run_layer(&app).include.is_empty());
        // Editing it again starts from the words as they are.
        press(&mut app, KeyCode::Enter);
        let input = app.overrides.as_ref().unwrap().input.as_ref().unwrap();
        assert_eq!(input.text, "smoke 'NOT slow'");
        press(&mut app, KeyCode::Esc);
        // A switch cycles: on, off, unset.
        to_setting(&mut app, "Split log");
        for expected in [Some(true), Some(false), None] {
            press(&mut app, KeyCode::Enter);
            let saved = app.session.overrides(OverrideScope::Persistent);
            assert_eq!(saved.split_log, expected);
        }
        // `x` resets the row in this layer; `X` restores the original.
        to_setting(&mut app, "Include tags");
        press(&mut app, KeyCode::Char('x'));
        assert!(
            app.session
                .overrides(OverrideScope::Persistent)
                .include
                .is_empty()
        );
        press(&mut app, KeyCode::Char('X'));
        assert!(run_layer(&app).is_empty());
        press(&mut app, KeyCode::Esc);
        assert!(app.overrides.is_none());
    }

    #[test]
    fn an_invalid_value_keeps_the_field_open_with_the_reason() {
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('E'));
        to_setting(&mut app, "Log level");
        press(&mut app, KeyCode::Enter);
        typing(&mut app, "LOUD");
        press(&mut app, KeyCode::Enter);
        let input = app.overrides.as_ref().unwrap().input.as_ref().unwrap();
        assert!(
            input.error.as_deref().is_some_and(|e| e.contains("LOUD")),
            "{input:?}"
        );
        assert!(run_layer(&app).loglevel.is_none());
        assert!(screen(&mut app, 120, 35).contains("LOUD"));
        // Fixing it clears the reason and applies.
        for _ in 0..4 {
            press(&mut app, KeyCode::Backspace);
        }
        typing(&mut app, "DEBUG");
        press(&mut app, KeyCode::Enter);
        assert_eq!(run_layer(&app).loglevel.as_deref(), Some("DEBUG"));
        // An unclosed quote in a list is refused the same way.
        to_setting(&mut app, "Other Robot options");
        press(&mut app, KeyCode::Enter);
        typing(&mut app, "--name 'open");
        press(&mut app, KeyCode::Enter);
        let input = app.overrides.as_ref().unwrap().input.as_ref().unwrap();
        assert!(input.error.is_some());
    }

    #[test]
    fn variables_are_added_and_secrets_never_drawn() {
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('E'));
        // In the settings, `a` adds a Robot variable.
        press(&mut app, KeyCode::Char('a'));
        typing(&mut app, "PASSWORD=hunter2");
        let drawn = screen(&mut app, 120, 35);
        assert!(
            !drawn.contains("hunter2") && drawn.contains("PASSWORD=•••••••"),
            "{drawn}"
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(run_layer(&app).variables["PASSWORD"], "hunter2");
        // On an environment variable, `a` adds one of those.
        press(&mut app, KeyCode::Char('G'));
        press(&mut app, KeyCode::Char('a'));
        typing(&mut app, "API_TOKEN=s3cr3t:value");
        press(&mut app, KeyCode::Enter);
        assert_eq!(run_layer(&app).env["API_TOKEN"], "s3cr3t:value");
        let drawn = screen(&mut app, 120, 35);
        assert!(
            !drawn.contains("hunter2") && !drawn.contains("s3cr3t"),
            "{drawn}"
        );
        // Only overridden rows: the two variables.
        press(&mut app, KeyCode::Char('o'));
        let rows = app.override_rows();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(matches!(&rows[0], Row::Variable(row) if row.name == "PASSWORD"));
        // `u` removes an environment variable from what the run inherits.
        press(&mut app, KeyCode::Char('j'));
        press(&mut app, KeyCode::Char('u'));
        assert!(run_layer(&app).unset_env.contains("API_TOKEN"));
        assert!(!run_layer(&app).env.contains_key("API_TOKEN"));
        // Editing a secret starts empty; an empty value removes it.
        press(&mut app, KeyCode::Char('k'));
        press(&mut app, KeyCode::Enter);
        assert_eq!(
            app.overrides.as_ref().unwrap().input.as_ref().unwrap().text,
            ""
        );
        press(&mut app, KeyCode::Enter);
        assert!(run_layer(&app).variables.is_empty());
    }

    #[test]
    fn the_filter_narrows_the_options_and_the_variables() {
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('E'));
        press(&mut app, KeyCode::Char('/'));
        typing(&mut app, "zz-no-such-variable");
        assert!(app.override_rows().is_empty());
        // Esc clears it.
        press(&mut app, KeyCode::Esc);
        assert!(app.override_rows().len() > 50);
        // An option is found by the name Robot gives it too.
        press(&mut app, KeyCode::Char('/'));
        typing(&mut app, "--dryrun");
        let rows = app.override_rows();
        assert!(matches!(&rows[..], [Row::Setting(row)] if row.label == "Dry run"));
    }

    #[test]
    fn every_robot_option_is_listed_with_what_it_does() {
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('E'));
        to_setting(&mut app, "Dry run");
        let drawn = screen(&mut app, 120, 35);
        assert!(drawn.contains("--dryrun"), "{drawn}");
        assert!(
            drawn.contains("without running library keywords"),
            "{drawn}"
        );
        press(&mut app, KeyCode::Enter);
        assert_eq!(run_layer(&app).options["dryrun"], ["on"]);
        press(&mut app, KeyCode::Char('x'));
        assert!(run_layer(&app).is_empty());
        // One that RobotRun manages says why, and opens no field.
        to_setting(&mut app, "Pre-run modifiers");
        press(&mut app, KeyCode::Enter);
        assert!(app.notice.contains("--prerunmodifier"), "{}", app.notice);
        assert!(app.overrides.as_ref().unwrap().input.is_none());
        assert!(run_layer(&app).is_empty());
    }

    #[test]
    fn the_results_folder_is_changed_for_the_project() {
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('E'));
        to_setting(&mut app, "Results folder");
        press(&mut app, KeyCode::Enter);
        for _ in 0..500 {
            press(&mut app, KeyCode::Backspace);
        }
        typing(&mut app, "results");
        let effects = app.key(KeyEvent::from(KeyCode::Enter), Instant::now());
        assert!(
            matches!(&effects[..], [Effect::ResolveResultsDir { dir, .. }] if dir == "results"),
            "{effects:?}"
        );
        app.handle(
            CoreEvent::ResultsDirResolved {
                dir: "results".into(),
                result: Ok("/work/results".into()),
            },
            Instant::now(),
        );
        assert!(screen(&mut app, 120, 35).contains("/work/results"));
        // `x` goes back to the configuration's.
        press(&mut app, KeyCode::Char('x'));
        assert_eq!(app.session.results_dir().1, None);
    }

    #[test]
    fn other_runs_in_progress_are_listed_and_attached_to() {
        let (_directory, mut app) = small();
        live_runs(&mut app, 2);
        assert!(app.notice.contains("1 other run"), "{}", app.notice);
        // The newest is being adopted; once that settles, Attach works.
        app.handle(
            CoreEvent::AdoptFailed {
                error: "gone".into(),
            },
            Instant::now(),
        );
        press(&mut app, KeyCode::Char('3'));
        assert!(screen(&mut app, 120, 35).contains("1 other run in progress"));
        press(&mut app, KeyCode::Char('a'));
        assert_eq!(app.mode(), "ATTACH");
        let id = app.session.live_runs()[0].id.clone();
        let effects = app.key(KeyEvent::from(KeyCode::Enter), Instant::now());
        assert!(app.attach.is_none());
        assert!(
            effects
                .iter()
                .any(|e| matches!(e, Effect::AdoptRun { dir } if dir.ends_with(&id))),
            "{effects:?}"
        );
        // Without runs in progress, `a` says so.
        let (_directory, mut app) = small();
        press(&mut app, KeyCode::Char('3'));
        press(&mut app, KeyCode::Char('a'));
        assert!(app.attach.is_none());
        assert!(app.notice.contains("No other run"));
    }
}
