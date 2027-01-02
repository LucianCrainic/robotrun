//! Execution overrides (ADR 0003 D2): environment variables and Robot
//! settings that RobotRun applies to its child process only. Two layers, the
//! persistent one in the project state and the run one in session memory, are
//! merged over the configuration into each `ExecutionPlan`. Nothing here
//! touches RobotRun's own environment, the venv or a project file.
//!
//! Precedence, lowest first: the inherited environment; project and Robot
//! configuration (`[robot]` and its flags); persistent overrides; run
//! overrides; and what RobotRun manages itself (`VIRTUAL_ENV`, the venv's
//! `bin` first on `PATH`, `ROBOT_OPTIONS`/`REBOT_OPTIONS` removed, the options
//! that select tests and place output).
use crate::{
    config::Config,
    robot_options::{self, EXTRA_ARGS, Kind, OPTIONS, OUTPUT_DIR, RobotOption},
    sys,
};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// Which layer a change goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverrideScope {
    /// Kept in the project state until changed or reset.
    Persistent,
    /// The next run started (and its automatic reruns), then cleared.
    Run,
}

/// One layer. Every field is optional: an empty map or list and `None` mean
/// "not overridden here".
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Overrides {
    /// Environment variables to set.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Environment variables to remove (a set in the same layer wins).
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub unset_env: BTreeSet<String>,
    /// Robot variables, passed as `--variable NAME:VALUE` after the lower layers'.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub variables: BTreeMap<String, String>,
    /// `--loglevel`, e.g. `DEBUG` or `TRACE:INFO`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loglevel: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log_title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report_title: Option<String>,
    /// `--splitlog` when `true`; `false` overrides a lower layer's `true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub split_log: Option<bool>,
    /// Robot tag patterns; applied by the planner, not passed to Robot.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub include: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    /// Absolute, or relative to the project.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pythonpath: Vec<String>,
    /// `--listener` values: a class or module, with `:` arguments.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub listeners: Vec<String>,
    /// More Robot options, checked like `robot.extra_args`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub extra_args: Vec<String>,
    /// The other options of `robot_options::OPTIONS`, by key: a flag is `on`
    /// or `off`, a single value has one item.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub options: BTreeMap<String, Vec<String>>,
}

/// A flag's values in `Overrides::options` and in a `SettingRow`.
pub const ON: &str = "on";
pub const OFF: &str = "off";

/// Variables RobotRun sets or removes itself; overriding them would change the
/// confirmed plan or the selected environment.
pub const MANAGED_ENV: [&str; 3] = ["ROBOT_OPTIONS", "REBOT_OPTIONS", "VIRTUAL_ENV"];

impl Overrides {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    /// How many entries this layer overrides (each variable and each list
    /// item counts once), for badges.
    pub fn count(&self) -> usize {
        self.env.len()
            + self.unset_env.len()
            + self.variables.len()
            + [&self.loglevel, &self.log_title, &self.report_title]
                .iter()
                .filter(|value| value.is_some())
                .count()
            + usize::from(self.split_log.is_some())
            + self.include.len()
            + self.exclude.len()
            + self.pythonpath.len()
            + self.listeners.len()
            + self.extra_args.len()
            + self.options.values().map(Vec::len).sum::<usize>()
    }

    /// What this layer has for an option, whichever field holds it: nothing,
    /// one value (`on` or `off` for a flag) or a list. Variables are
    /// `NAME:VALUE`, unmasked.
    pub fn values(&self, option: &RobotOption) -> Vec<String> {
        let one = |value: &Option<String>| value.iter().cloned().collect();
        match option.key {
            "variables" => (self.variables.iter())
                .map(|(name, value)| format!("{name}:{value}"))
                .collect(),
            "loglevel" => one(&self.loglevel),
            "logTitle" => one(&self.log_title),
            "reportTitle" => one(&self.report_title),
            "splitLog" => (self.split_log.iter())
                .map(|&on| if on { ON } else { OFF }.to_owned())
                .collect(),
            "include" => self.include.clone(),
            "exclude" => self.exclude.clone(),
            "pythonpath" => self.pythonpath.clone(),
            "listeners" => self.listeners.clone(),
            EXTRA_ARGS => self.extra_args.clone(),
            key => self.options.get(key).cloned().unwrap_or_default(),
        }
    }

    /// Replace what this layer has for an option; no values: nothing here.
    /// Variables are edited one by one, in `variables`.
    pub fn set_values(&mut self, option: &RobotOption, values: Vec<String>) {
        let one = |values: Vec<String>| values.into_iter().next();
        match option.key {
            "variables" => {}
            "loglevel" => self.loglevel = one(values),
            "logTitle" => self.log_title = one(values),
            "reportTitle" => self.report_title = one(values),
            "splitLog" => self.split_log = one(values).map(|value| value == ON),
            "include" => self.include = values,
            "exclude" => self.exclude = values,
            "pythonpath" => self.pythonpath = values,
            "listeners" => self.listeners = values,
            EXTRA_ARGS => self.extra_args = values,
            key if values.is_empty() => {
                self.options.remove(key);
            }
            key => {
                self.options.insert(key.to_owned(), values);
            }
        }
    }

    /// Refuse what cannot be applied safely, with a message naming the entry.
    pub fn validate(&self) -> Result<()> {
        for name in self.env.keys().chain(&self.unset_env) {
            check_env_name(name)?;
        }
        for value in self.env.values() {
            if value.contains('\0') {
                bail!("Environment values cannot contain NUL bytes");
            }
        }
        for (name, value) in &self.variables {
            if name.trim().is_empty() || name.contains(':') || has_control(name) {
                bail!("Invalid Robot variable name {name:?}: it must be non-empty, without ':'");
            }
            if value.contains('\0') {
                bail!("The value of Robot variable {name} cannot contain NUL bytes");
            }
        }
        for key in self.options.keys() {
            let Some(option) = robot_options::by_key(key) else {
                bail!("RobotRun knows no Robot option {key:?}");
            };
            if let Kind::Managed(why) = option.kind {
                bail!("RobotRun manages {}. {why}", option.flag());
            }
        }
        for option in OPTIONS {
            if ["variables", EXTRA_ARGS].contains(&option.key) {
                continue;
            }
            let values = self.values(option);
            if option.kind != Kind::List && values.len() > 1 {
                bail!("{} takes one value", option.flag());
            }
            for value in &values {
                if option.kind == Kind::Flag {
                    if ![ON, OFF].contains(&value.as_str()) {
                        bail!("{} is {ON} or {OFF}, not {value:?}", option.flag());
                    }
                } else {
                    option.check_value(value)?;
                }
            }
        }
        crate::execution::tags::TagSelection::new(&self.include, &self.exclude)?;
        crate::execution::planner::validate_extra_args(&self.extra_args)?;
        Ok(())
    }

    /// The Robot arguments this layer adds after the lower layers' (Robot uses
    /// the last value of a single-value option). Flags are `apply`'s, the
    /// options with a list in `Config` go there.
    fn robot_args(&self) -> Vec<String> {
        let mut args = vec![];
        for option in OPTIONS {
            if option.kind == Kind::Flag || !option.in_extra_args() {
                continue;
            }
            for value in self.values(option) {
                let value = match option.key {
                    "loglevel" => value.trim().to_ascii_uppercase(),
                    _ => value,
                };
                args.extend(option.args(&value));
            }
        }
        args.extend(self.extra_args.iter().cloned());
        args
    }
}

fn has_control(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn check_env_name(name: &str) -> Result<()> {
    if name.is_empty() || name.contains(['=', '\0']) || has_control(name) {
        bail!("Invalid environment variable name {name:?}");
    }
    let managed = sys::env_name(name);
    if MANAGED_ENV.contains(&managed.as_str()) {
        bail!(
            "{name} is managed by RobotRun and cannot be overridden: {}",
            match managed.as_str() {
                "VIRTUAL_ENV" => "pick the Python environment instead",
                _ => "it would change the confirmed plan; use the Robot settings instead",
            }
        );
    }
    Ok(())
}

/// `config` with `layers` (lowest first) merged in: what a plan is made from.
/// Relative Python paths are inside `project_dir`.
pub fn apply(config: &Config, layers: &[&Overrides], project_dir: &Path) -> Config {
    let mut config = config.clone();
    for layer in layers {
        for (name, value) in &layer.variables {
            config.variables.push(format!("{name}:{value}"));
        }
        config
            .python_paths
            .extend(layer.pythonpath.iter().map(|path| {
                let path = PathBuf::from(path);
                if path.is_absolute() {
                    path
                } else {
                    project_dir.join(path)
                }
            }));
        config.extra_args.extend(layer.robot_args());
        config.listeners.extend(layer.listeners.iter().cloned());
        config.include_tags.extend(layer.include.iter().cloned());
        config.exclude_tags.extend(layer.exclude.iter().cloned());
    }
    // Of a flag, the highest layer that says decides.
    for option in OPTIONS.iter().filter(|option| option.kind == Kind::Flag) {
        let flag = option.flag();
        let said = (layers.iter().rev()).find_map(|layer| layer.values(option).pop());
        match said.as_deref() {
            Some(ON) if !config.extra_args.contains(&flag) => config.extra_args.push(flag),
            Some(OFF) => config.extra_args.retain(|arg| *arg != flag),
            _ => {}
        }
    }
    config.env = env_changes(layers);
    config
}

/// The environment changes of `layers` (lowest first), one per name in name
/// order: `Some(value)` sets it, `None` removes it.
pub fn env_changes(layers: &[&Overrides]) -> Vec<(String, Option<String>)> {
    // By the name the system tells variables apart by.
    let mut changes = BTreeMap::new();
    for layer in layers {
        for name in &layer.unset_env {
            changes.insert(sys::env_name(name), (name.clone(), None));
        }
        for (name, value) in &layer.env {
            changes.insert(sys::env_name(name), (name.clone(), Some(value.clone())));
        }
    }
    changes.into_values().collect()
}

/// Whether a variable's value should stay out of sight: its name has a word
/// such as `PASSWORD`, `SECRET`, `TOKEN` or `KEY` (`GITHUB_TOKEN`,
/// `AWS_SECRET_ACCESS_KEY`, `dbPassword`). Matching is by word, so `KEYBOARD`
/// and `PWD` (the working directory) are not hidden.
pub fn is_sensitive(name: &str) -> bool {
    const WORDS: [&str; 16] = [
        "PASSWORD",
        "PASSWD",
        "PASS",
        "PASSPHRASE",
        "SECRET",
        "SECRETS",
        "TOKEN",
        "TOKENS",
        "KEY",
        "APIKEY",
        "CREDENTIAL",
        "CREDENTIALS",
        "AUTH",
        "COOKIE",
        "SESSION",
        "PRIVATE",
    ];
    // Long markers count inside a word too (`DBPASSWORD`, `MYTOKEN`).
    const INSIDE: [&str; 5] = ["PASSWORD", "PASSWD", "SECRET", "TOKEN", "CREDENTIAL"];
    let upper = name.to_ascii_uppercase();
    if INSIDE.iter().any(|marker| upper.contains(marker)) {
        return true;
    }
    words(name).any(|word| WORDS.contains(&word.as_str()))
}

/// The words of an identifier: split at non-alphanumerics and before an
/// uppercase letter that follows a lowercase one (`dbPassword` → DB, PASSWORD).
fn words(name: &str) -> impl Iterator<Item = String> + '_ {
    let mut words = vec![];
    let mut word = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        if !c.is_ascii_alphanumeric() {
            words.push(std::mem::take(&mut word));
            previous_lower = false;
            continue;
        }
        if c.is_ascii_uppercase() && previous_lower {
            words.push(std::mem::take(&mut word));
        }
        previous_lower = c.is_ascii_lowercase();
        word.push(c.to_ascii_uppercase());
    }
    words.push(word);
    words.into_iter().filter(|word| !word.is_empty())
}

/// What a sensitive value is shown as.
pub const MASK: &str = "••••••";

/// `layer` with the values of sensitive environment and Robot variables
/// replaced by [`MASK`], for a front-end that must not show them.
pub fn masked(layer: &Overrides) -> Overrides {
    let mask = |map: &BTreeMap<String, String>| {
        (map.iter())
            .map(|(name, value)| {
                let value = if is_sensitive(name) {
                    MASK.to_owned()
                } else {
                    value.clone()
                };
                (name.clone(), value)
            })
            .collect()
    };
    Overrides {
        env: mask(&layer.env),
        variables: mask(&layer.variables),
        ..layer.clone()
    }
}

/// The inverse of [`masked`] for an edited layer: a sensitive value still
/// equal to [`MASK`] keeps the value it has in `current`, so a front-end can
/// send a layer back without ever having seen its secrets. A masked value
/// with nothing to keep is dropped.
pub fn unmask(next: &mut Overrides, current: &Overrides) {
    fn restore(next: &mut BTreeMap<String, String>, current: &BTreeMap<String, String>) {
        next.retain(|name, value| {
            if value != MASK || !is_sensitive(name) {
                return true;
            }
            match current.get(name) {
                Some(kept) => {
                    value.clone_from(kept);
                    true
                }
                None => false,
            }
        });
    }
    restore(&mut next.env, &current.env);
    restore(&mut next.variables, &current.variables);
}

/// `NAME:VALUE` with the value masked when the name is sensitive.
pub fn masked_variable(variable: &str) -> String {
    match variable.split_once(':') {
        Some((name, _)) if is_sensitive(name) => format!("{name}:{MASK}"),
        _ => variable.to_owned(),
    }
}

/// Where an effective environment value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    Inherited,
    Persistent,
    Run,
    /// Set or removed by RobotRun itself.
    Managed,
}

/// One variable of the next run's environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvEntry {
    pub name: String,
    /// What the child gets; `None` when it is removed.
    pub value: Option<String>,
    /// What RobotRun inherited, before any override.
    pub inherited: Option<String>,
    pub origin: Origin,
    /// This layer's change: `Some(Some(v))` sets, `Some(None)` unsets.
    pub persistent: Option<Option<String>>,
    pub run: Option<Option<String>>,
    pub sensitive: bool,
}

/// The environment the next run gets, by name: `inherited` (what the child
/// would get from RobotRun, see `child_env::vars`), the two layers, then the
/// managed variables for the environment at `venv` (its programs first on `PATH`,
/// after the overrides).
pub fn environment(
    inherited: impl IntoIterator<Item = (String, String)>,
    persistent: &Overrides,
    run: &Overrides,
    venv: Option<&Path>,
) -> Vec<EnvEntry> {
    // By the name the system tells variables apart by.
    let mut entries: BTreeMap<String, EnvEntry> = BTreeMap::new();
    for (name, value) in inherited {
        entries.insert(
            sys::env_name(&name),
            EnvEntry {
                sensitive: is_sensitive(&name),
                name,
                value: Some(value.clone()),
                inherited: Some(value),
                origin: Origin::Inherited,
                persistent: None,
                run: None,
            },
        );
    }
    let change = |layer: &Overrides, name: &str| {
        let same = |other: &String| sys::env_name(other) == sys::env_name(name);
        (layer.env.iter().find(|(other, _)| same(other)))
            .map(|(_, value)| Some(value.clone()))
            .or_else(|| layer.unset_env.iter().any(same).then_some(None))
    };
    let names: BTreeSet<String> = [persistent, run]
        .iter()
        .flat_map(|layer| layer.env.keys().chain(&layer.unset_env))
        .cloned()
        .collect();
    for name in names {
        let entry = entries
            .entry(sys::env_name(&name))
            .or_insert_with(|| EnvEntry {
                sensitive: is_sensitive(&name),
                name: name.clone(),
                value: None,
                inherited: None,
                origin: Origin::Inherited,
                persistent: None,
                run: None,
            });
        entry.sensitive |= is_sensitive(&name);
        entry.persistent = change(persistent, &name);
        entry.run = change(run, &name);
        if let Some(value) = &entry.run {
            entry.value = value.clone();
            entry.origin = Origin::Run;
        } else if let Some(value) = &entry.persistent {
            entry.value = value.clone();
            entry.origin = Origin::Persistent;
        }
    }
    fn managed(entries: &mut BTreeMap<String, EnvEntry>, name: &str, value: Option<String>) {
        let entry = entries.entry(name.to_owned()).or_insert_with(|| EnvEntry {
            name: name.to_owned(),
            value: None,
            inherited: None,
            origin: Origin::Managed,
            persistent: None,
            run: None,
            sensitive: false,
        });
        entry.value = value;
        entry.origin = Origin::Managed;
    }
    managed(&mut entries, "ROBOT_OPTIONS", None);
    managed(&mut entries, "REBOT_OPTIONS", None);
    if let Some(root) = venv {
        let path = (entries.get("PATH").and_then(|entry| entry.value.clone()))
            .map(std::ffi::OsString::from);
        let joined = crate::execution::runner::venv_path(root, path)
            .map(|path| path.to_string_lossy().into_owned())
            .ok();
        managed(
            &mut entries,
            "VIRTUAL_ENV",
            Some(root.display().to_string()),
        );
        managed(&mut entries, "PATH", joined);
    }
    // A managed removal of a variable nobody set is not worth a row.
    entries
        .into_values()
        .filter(|entry| {
            entry.value.is_some()
                || entry.inherited.is_some()
                || entry.persistent.is_some()
                || entry.run.is_some()
        })
        .collect()
}

/// One Robot option as each layer has it, for the settings. Values are display
/// strings; sensitive variable values are masked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingRow {
    pub key: &'static str,
    pub label: &'static str,
    /// `--loglevel`; empty for "Other Robot options".
    pub option: String,
    pub help: &'static str,
    pub group: &'static str,
    pub kind: Kind,
    /// From `[robot]` of the configuration and the command line.
    pub base: Vec<String>,
    pub persistent: Vec<String>,
    pub run: Vec<String>,
    /// What the next run uses.
    pub effective: Vec<String>,
    /// `true`: lists extend the layers below; `false`: the highest layer wins.
    pub list: bool,
}

/// Every Robot option with its value per layer, in the table's order. One
/// RobotRun manages has none, but for the results folder.
pub fn settings(config: &Config, persistent: &Overrides, run: &Overrides) -> Vec<SettingRow> {
    let shown = |option: &RobotOption, values: Vec<String>| match option.key {
        "variables" => values.iter().map(|v| masked_variable(v)).collect(),
        _ => values,
    };
    let mut rows: Vec<SettingRow> = (OPTIONS.iter())
        .map(|option| {
            let base = shown(option, base_values(config, option));
            let (persistent, run) = (
                shown(option, persistent.values(option)),
                shown(option, run.values(option)),
            );
            let list = option.kind == Kind::List;
            let effective = if list {
                [&base[..], &persistent, &run].concat()
            } else {
                [&run, &persistent, &base]
                    .into_iter()
                    .find(|values| !values.is_empty())
                    .cloned()
                    .unwrap_or_default()
            };
            SettingRow {
                key: option.key,
                label: option.label,
                option: option.flag(),
                help: option.help,
                group: option.group.title(),
                kind: option.kind,
                base,
                persistent,
                run,
                effective,
                list,
            }
        })
        .collect();
    // Variables of the same name: the effective list shows the last value only.
    let Some(row) = rows.iter_mut().find(|row| row.key == "variables") else {
        return rows;
    };
    let effective = &mut row.effective;
    let mut seen = BTreeSet::new();
    let mut kept: Vec<String> = effective
        .iter()
        .rev()
        .filter(|variable| {
            let name = variable
                .split_once(':')
                .map_or(variable.as_str(), |(n, _)| n);
            seen.insert(crate::model::normalize(name))
        })
        .cloned()
        .collect();
    kept.reverse();
    *effective = kept;
    rows
}

/// What the configuration has for an option.
fn base_values(config: &Config, option: &RobotOption) -> Vec<String> {
    let paths = |paths: &[PathBuf]| {
        paths
            .iter()
            .map(|path| path.display().to_string())
            .collect()
    };
    match option.key {
        "variables" => config.variables.clone(),
        "include" => config.include_tags.clone(),
        "exclude" => config.exclude_tags.clone(),
        "pythonpath" => paths(&config.python_paths),
        "listeners" => config.listeners.clone(),
        EXTRA_ARGS => config.extra_args.clone(),
        OUTPUT_DIR => vec![config.output_dir.display().to_string()],
        _ => {
            let flag = option.flag();
            let mut values = match option.kind {
                Kind::Managed(_) => vec![],
                Kind::Flag if config.extra_args.contains(&flag) => vec![ON.to_owned()],
                Kind::Flag => vec![OFF.to_owned()],
                _ => option_values(&config.extra_args, &flag),
            };
            if option.kind != Kind::List {
                // Robot uses the last one.
                values.drain(..values.len().saturating_sub(1));
            }
            values
        }
    }
}

/// The values of `option` in `args` (`--x v` or `--x=v`), in order.
fn option_values(args: &[String], option: &str) -> Vec<String> {
    let mut values = vec![];
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == option {
            values.extend(iter.next().cloned());
        } else if let Some(rest) = arg.strip_prefix(option).and_then(|r| r.strip_prefix('=')) {
            values.push(rest.to_owned());
        }
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(env: &[(&str, &str)], unset: &[&str]) -> Overrides {
        Overrides {
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            unset_env: unset.iter().map(|k| k.to_string()).collect(),
            ..Overrides::default()
        }
    }

    #[test]
    fn sensitive_names_are_found_by_word() {
        for name in [
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "dbPassword",
            "DB_PASS",
            "API_KEY",
            "apiKey",
            "MYTOKEN",
            "SSH_AUTH_SOCK",
            "SESSION_ID",
            "client-credentials",
        ] {
            assert!(is_sensitive(name), "{name}");
        }
        for name in [
            "PATH",
            "HOME",
            "PWD",
            "KEYBOARD_LAYOUT",
            "PASSENGER",
            "BROWSER",
            "USER",
        ] {
            assert!(!is_sensitive(name), "{name}");
        }
        assert_eq!(masked_variable("TOKEN:abc"), format!("TOKEN:{MASK}"));
        assert_eq!(masked_variable("ENV:prod:eu"), "ENV:prod:eu");
    }

    #[test]
    fn masked_layers_round_trip_without_their_secrets() {
        let mut current = layer(&[("API_TOKEN", "s3cret"), ("BASE_URL", "http://x")], &[]);
        current
            .variables
            .insert("PASSWORD".into(), "hunter2".into());
        let shown = masked(&current);
        assert_eq!(shown.env["API_TOKEN"], MASK);
        assert_eq!(shown.env["BASE_URL"], "http://x");
        assert_eq!(shown.variables["PASSWORD"], MASK);
        // Sent back with one value changed and a new masked name: the secret
        // is kept, the unknown mask is dropped.
        let mut next = shown.clone();
        next.env.insert("BASE_URL".into(), "http://y".into());
        next.env.insert("NEW_TOKEN".into(), MASK.into());
        unmask(&mut next, &current);
        assert_eq!(next.env["API_TOKEN"], "s3cret");
        assert_eq!(next.env["BASE_URL"], "http://y");
        assert!(!next.env.contains_key("NEW_TOKEN"));
        assert_eq!(next.variables["PASSWORD"], "hunter2");
        // A new secret value replaces the old one.
        let mut next = shown;
        next.env.insert("API_TOKEN".into(), "rotated".into());
        unmask(&mut next, &current);
        assert_eq!(next.env["API_TOKEN"], "rotated");
    }

    #[test]
    fn validation_names_the_bad_entry() {
        let error = |overrides: Overrides| overrides.validate().unwrap_err().to_string();
        assert!(error(layer(&[("A=B", "x")], &[])).contains("A=B"));
        assert!(error(layer(&[], &["ROBOT_OPTIONS"])).contains("managed by RobotRun"));
        assert!(error(layer(&[("VIRTUAL_ENV", "/x")], &[])).contains("Python environment"));
        let mut robot = Overrides::default();
        robot.variables.insert("A:B".into(), "x".into());
        assert!(error(robot).contains("A:B"));
        let robot = Overrides {
            loglevel: Some("LOUD".into()),
            ..Overrides::default()
        };
        assert!(error(robot).contains("LOUD"));
        let robot = Overrides {
            extra_args: vec!["--outputdir".into(), "/tmp".into()],
            ..Overrides::default()
        };
        assert!(error(robot).contains("--outputdir"));
        let robot = Overrides {
            include: vec![" ".into()],
            ..Overrides::default()
        };
        assert!(error(robot).contains("include"));
        let fine = Overrides {
            loglevel: Some("debug:info".into()),
            listeners: vec!["Listener.py:arg".into()],
            split_log: Some(true),
            ..layer(&[("BASE_URL", "http://x")], &["HTTP_PROXY"])
        };
        fine.validate().unwrap();
        assert_eq!(fine.count(), 5);
        assert!(Overrides::default().is_empty());
    }

    #[test]
    fn layers_merge_in_order_and_robot_gets_the_last_value() {
        let config = Config {
            variables: vec!["ENV:file".into(), "TOKEN:file".into()],
            extra_args: vec!["--loglevel".into(), "INFO".into(), "--splitlog".into()],
            python_paths: vec![PathBuf::from("/lib")],
            ..Config::default()
        };
        let mut persistent = Overrides {
            loglevel: Some("debug".into()),
            pythonpath: vec!["libs".into()],
            include: vec!["smoke".into()],
            ..layer(&[("A", "persistent"), ("B", "persistent")], &["C"])
        };
        persistent
            .variables
            .insert("ENV".into(), "persistent".into());
        let mut run = Overrides {
            split_log: Some(false),
            listeners: vec!["Listener.py".into()],
            exclude: vec!["wip".into()],
            ..layer(&[("A", "run"), ("C", "run")], &["B"])
        };
        run.variables.insert("ENV".into(), "run".into());
        let merged = apply(&config, &[&persistent, &run], Path::new("/project"));
        assert_eq!(
            merged.variables,
            ["ENV:file", "TOKEN:file", "ENV:persistent", "ENV:run"]
        );
        assert_eq!(
            merged.extra_args,
            ["--loglevel", "INFO", "--loglevel", "DEBUG"],
            "split log off"
        );
        assert_eq!(
            merged.python_paths,
            [PathBuf::from("/lib"), PathBuf::from("/project/libs")]
        );
        assert_eq!(
            (merged.listeners, merged.include_tags, merged.exclude_tags),
            (
                vec!["Listener.py".to_string()],
                vec!["smoke".to_string()],
                vec!["wip".to_string()]
            )
        );
        assert_eq!(
            merged.env,
            [
                ("A".to_string(), Some("run".to_string())),
                ("B".to_string(), None),
                ("C".to_string(), Some("run".to_string())),
            ]
        );
        let rows = settings(&config, &persistent, &run);
        let row = |key: &str| rows.iter().find(|row| row.key == key).unwrap();
        assert_eq!(
            row("variables").effective,
            [format!("TOKEN:{MASK}"), "ENV:run".into()]
        );
        assert_eq!(row("loglevel").effective, ["debug"]);
        assert_eq!(row("loglevel").base, ["INFO"]);
        assert_eq!(row("splitLog").effective, ["off"]);
        assert!(row("listeners").list && !row("loglevel").list);
    }

    #[test]
    fn variable_names_are_told_apart_as_the_system_does() {
        let persistent = layer(&[("Proxy", "a")], &[]);
        let run = layer(&[("PROXY", "b")], &[]);
        let changes = env_changes(&[&persistent, &run]);
        let inherited = [("proxy".to_string(), "c".to_string())];
        let shown = environment(inherited, &persistent, &run, None);
        if cfg!(windows) {
            assert_eq!(changes, [("PROXY".into(), Some("b".into()))]);
            let [only] = &shown[..] else {
                panic!("one variable: {shown:?}");
            };
            assert_eq!(only.value.as_deref(), Some("b"));
            assert_eq!(only.inherited.as_deref(), Some("c"));
        } else {
            assert_eq!(changes.len(), 2);
            assert_eq!(shown.len(), 3);
        }
        assert_eq!(
            layer(&[("virtual_env", "x")], &[]).validate().is_err(),
            cfg!(windows)
        );
    }

    #[test]
    fn the_environment_shows_each_value_and_where_it_comes_from() {
        let inherited = [
            ("PATH", "/usr/bin"),
            ("HOME", "/home/me"),
            ("API_TOKEN", "s3cret"),
            ("ROBOT_OPTIONS", "--dryrun"),
            ("PROXY", "http://proxy"),
        ]
        .map(|(k, v)| (k.to_string(), v.to_string()));
        let persistent = layer(
            &[("BASE_URL", "http://persistent"), ("HOME", "/tmp/home")],
            &["PROXY"],
        );
        let run = layer(&[("BASE_URL", "http://run")], &[]);
        let entries = environment(inherited, &persistent, &run, Some(Path::new("/venv")));
        let entry = |name: &str| {
            entries
                .iter()
                .find(|entry| entry.name == name)
                .unwrap()
                .clone()
        };
        let base = entry("BASE_URL");
        assert_eq!(
            (base.value.as_deref(), base.origin),
            (Some("http://run"), Origin::Run)
        );
        assert_eq!(base.persistent, Some(Some("http://persistent".into())));
        assert_eq!(base.inherited, None);
        let home = entry("HOME");
        assert_eq!(
            (home.value.as_deref(), home.origin),
            (Some("/tmp/home"), Origin::Persistent)
        );
        assert_eq!(home.inherited.as_deref(), Some("/home/me"));
        let proxy = entry("PROXY");
        assert_eq!((proxy.value, proxy.origin), (None, Origin::Persistent));
        assert!(entry("API_TOKEN").sensitive);
        assert_eq!(entry("ROBOT_OPTIONS").value, None);
        assert_eq!(entry("ROBOT_OPTIONS").origin, Origin::Managed);
        let path = crate::execution::runner::venv_path(Path::new("/venv"), Some("/usr/bin".into()));
        assert_eq!(entry("PATH").value, path.unwrap().into_string().ok());
        assert_eq!(entry("VIRTUAL_ENV").value.as_deref(), Some("/venv"));
        assert!(
            entries.iter().all(|entry| entry.name != "REBOT_OPTIONS"),
            "nothing to show"
        );
    }
}
