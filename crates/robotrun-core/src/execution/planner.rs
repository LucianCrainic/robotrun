//! Resolve the browsing model into an explicit, shell-free native Robot selection.
use crate::{
    config::Config,
    execution::tags::TagSelection,
    filter::CompiledFilter,
    model::{Project, Test, normalize},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{HashMap, HashSet},
    fmt,
    path::{Path, PathBuf},
    time::SystemTime,
};
use unicode_casefold::UnicodeCaseFold;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Selected,
    Matching,
    SelectedMatching,
    Project,
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Selected => "Explicit selection",
            Self::Matching => "All matching tests",
            Self::SelectedMatching => "Selected matching tests",
            Self::Project => "Whole project",
        })
    }
}

/// What a plan runs: tests with `robot`, or a `rebot --merge` of earlier runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PlanKind {
    #[default]
    Run,
    /// History run ids, oldest first by run start.
    Merge { sources: Vec<String> },
}

#[derive(Clone, Debug)]
pub struct ExecutionPlan {
    pub root: PathBuf,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub output_dir: PathBuf,
    pub test_ids: Vec<String>,
    pub scope: Scope,
    pub selected_suites: Vec<String>,
    pub filter_expression: String,
    pub expected_tests: Vec<(String, PathBuf)>,
    pub source_stamps: Vec<(PathBuf, Option<SystemTime>, u64)>,
    pub selection_file: Option<(PathBuf, String)>,
    pub kind: PlanKind,
    /// The selected environment's root: the child gets `VIRTUAL_ENV` and its
    /// scripts directory first on `PATH`.
    pub virtual_env: Option<PathBuf>,
    /// Environment changes for the child only (execution overrides), by name:
    /// `None` removes the variable. Applied before what RobotRun manages.
    pub env: Vec<(String, Option<String>)>,
    /// What the session says about the run (its label, its environment), for
    /// the run directory's manifest; `restored` for a plan read back from one.
    pub info: super::live::RunInfo,
}

impl ExecutionPlan {
    /// Repeat this exact selection without overwriting earlier Robot artifacts.
    pub fn fresh_run(&self) -> Result<Self> {
        let parent = self
            .output_dir
            .parent()
            .context("Execution output directory has no parent")?;
        let mut next = self.clone();
        next.output_dir = unique_output_dir(parent)?;
        let option = next
            .args
            .iter()
            .position(|arg| arg == "--outputdir")
            .context("Execution plan is missing its output directory option")?;
        *next
            .args
            .get_mut(option + 1)
            .context("Execution plan has no output directory argument")? =
            path_argument(&next.output_dir)?;
        if let Some((path, _)) = &mut next.selection_file {
            let new_path = next.output_dir.join("selection.args");
            let old = path_argument(path)?;
            let index = next
                .args
                .iter()
                .position(|arg| arg == &old)
                .context("Execution plan is missing selection argument file")?;
            next.args[index] = path_argument(&new_path)?;
            *path = new_path;
        }
        Ok(next)
    }
    /// A readable preview only. Execution always passes the original arguments
    /// separately. Values of variables with sensitive names are masked.
    pub fn command_display(&self) -> String {
        let mut previous = "";
        let mut shown = vec![display_arg(&self.program)];
        for arg in &self.args {
            shown.push(if previous == "--variable" {
                display_arg(&crate::overrides::masked_variable(arg))
            } else {
                display_arg(arg)
            });
            previous = arg;
        }
        shown.join(" ")
    }
}

fn display_arg(value: &str) -> String {
    if !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_alphanumeric() || "_./:-=".contains(c))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\"'\"'"))
    }
}

pub fn plan(
    project: &Project,
    config: &Config,
    selected: &HashSet<String>,
    filter: &CompiledFilter,
    scope: Scope,
) -> Result<ExecutionPlan> {
    validate_source_stamps(&project.source_stamps)?;
    validate_extra_args(&config.extra_args)?;
    if std::env::var_os("ROBOT_OPTIONS").is_some_and(|s| !s.is_empty()) {
        bail!(
            "ROBOT_OPTIONS is set and can change the confirmed execution plan. Unset it and configure supported options in [robot] of the robotrun configuration instead"
        );
    }
    let mut ids = HashSet::new();
    for test in &project.tests {
        if !ids.insert(test.id.as_str()) {
            bail!("Duplicate discovered test identity: {}", test.id);
        }
    }
    if selected.iter().any(|id| !ids.contains(id.as_str()))
        && matches!(scope, Scope::Selected | Scope::SelectedMatching)
    {
        bail!("Selection contains tests no longer present in discovery; refresh and select again");
    }
    if filter.has_tag_expression() && matches!(scope, Scope::Matching | Scope::SelectedMatching) {
        for test in &project.tests {
            if filter.matches_names(test)
                && (scope != Scope::SelectedMatching || selected.contains(&test.id))
                && test.dynamic_metadata
            {
                bail!(
                    "Cannot resolve tag filter safely for '{}' ({}:{}): metadata contains variables or unsupported static syntax",
                    test.name,
                    test.path.display(),
                    test.start_line
                );
            }
        }
    }
    let tests: Vec<_> = project
        .tests
        .iter()
        .filter(|test| match scope {
            Scope::Selected => selected.contains(&test.id),
            Scope::Matching => filter.matches(test),
            Scope::SelectedMatching => selected.contains(&test.id) && filter.matches(test),
            Scope::Project => true,
        })
        .collect();
    if tests.is_empty() {
        bail!("Execution scope contains zero tests. No process was started");
    }
    // Include and exclude tags are resolved here, as Robot would, so the plan
    // names exactly the tests that run and results reconcile against it.
    let tags = TagSelection::new(&config.include_tags, &config.exclude_tags)?;
    let tests = if tags.is_empty() {
        tests
    } else {
        if let Some(test) = tests.iter().find(|test| test.dynamic_metadata) {
            bail!(
                "Cannot apply include/exclude tags safely for '{}' ({}:{}): metadata contains variables or unsupported static syntax",
                test.name,
                test.path.display(),
                test.start_line
            );
        }
        let kept: Vec<_> = tests
            .into_iter()
            .filter(|test| tags.allows(&test.tags))
            .collect();
        if kept.is_empty() {
            bail!(
                "The include/exclude tag overrides leave zero tests in the execution scope. No process was started"
            );
        }
        kept
    };

    // Robot's --test matches both a short and a fully qualified name, ignoring case,
    // spaces and underscores. Check both indexes, including unselected tests.
    let mut identities: HashMap<String, HashSet<&str>> = HashMap::new();
    for test in &project.tests {
        if [test.name.as_str(), test.suite_name.as_str()]
            .iter()
            .any(|name| has_dynamic_name(name))
        {
            bail!(
                "Cannot safely select from a project containing dynamically resolved or escaped test/suite names: {}.{}",
                test.suite_name,
                test.name
            );
        }
        identities
            .entry(normalize(&test.name))
            .or_default()
            .insert(&test.id);
        identities
            .entry(normalize(&format!("{}.{}", test.suite_name, test.name)))
            .or_default()
            .insert(&test.id);
    }
    for test in &tests {
        let full = format!("{}.{}", test.suite_name, test.name);
        if [test.name.as_str(), test.suite_name.as_str()]
            .iter()
            .any(|v| has_dynamic_name(v))
        {
            bail!("Cannot safely select dynamically resolved or escaped test/suite name: {full}");
        }
        let matches = identities
            .get(&normalize(&full))
            .expect("identity indexed above");
        if matches.len() != 1 {
            bail!(
                "Ambiguous Robot selector '{full}': {} tests share its normalized identity. Rename the conflicting test or suite",
                matches.len()
            );
        }
    }
    let base = if project.root.is_dir() {
        &project.root
    } else {
        project
            .root
            .parent()
            .context("Suite path has no parent directory")?
    };
    let cwd = resolve(base, config.working_dir.as_deref().unwrap_or(base));
    let cwd = cwd
        .canonicalize()
        .with_context(|| format!("Invalid working directory: {}", cwd.display()))?;
    if !cwd.is_dir() {
        bail!("Working directory is not a directory: {}", cwd.display());
    }
    let output_root = resolve(&cwd, &config.output_dir);
    let output_dir = unique_output_dir(&output_root)?;
    let included_paths: HashSet<PathBuf> = tests.iter().map(|test| test.path.clone()).collect();
    audit_parseinclude_paths(&project.root, &included_paths)?;
    let patterns = test_patterns(project, &tests, &included_paths);
    let mut args = Vec::new();
    let program = if let Some(python) = &config.python {
        args.extend(["-m".into(), "robot".into()]);
        python.clone()
    } else {
        config.robot.clone()
    };
    if program.trim().is_empty() {
        bail!("Robot/Python executable must not be empty");
    }
    args.extend([
        "--outputdir".into(),
        path_argument(&output_dir)?,
        "--output".into(),
        "output.xml".into(),
        "--log".into(),
        "log.html".into(),
        "--report".into(),
        "report.html".into(),
    ]);
    // Robot draws a `.` (or `F`) as each of a test's keywords ends, but only
    // on a terminal; asked for, it does so into the pipe too, so the Output
    // tab shows a running test advance as a terminal would.
    args.extend(["--consolemarkers".into(), "on".into()]);
    args.extend(["--extension".into(), "robot".into()]);
    let mut paths: Vec<_> = included_paths.iter().collect();
    paths.sort();
    for path in paths {
        args.extend([
            "--parseinclude".into(),
            escape_selector(&path_argument(path)?),
        ]);
    }
    for path in &config.python_paths {
        args.extend(["--pythonpath".into(), path_argument(&resolve(&cwd, path))?]);
    }
    for variable in &config.variables {
        if variable
            .split_once(':')
            .is_none_or(|(name, _)| name.trim().is_empty())
        {
            bail!("Robot variables must use NAME:VALUE format: {variable:?}");
        }
        args.extend(["--variable".into(), variable.clone()]);
    }
    for listener in &config.listeners {
        if listener.trim().is_empty() || listener.chars().any(char::is_control) {
            bail!("Invalid listener {listener:?}");
        }
        args.extend(["--listener".into(), listener.clone()]);
    }
    args.extend(config.extra_args.iter().cloned());
    for pattern in patterns {
        args.extend(["--test".into(), pattern]);
    }
    // Robot walks every directory under its input before the first test
    // starts, so start it where the suites are. Named with the long name it
    // has under the root, that suite keeps every test's full name, and every
    // run of the project keeps the same root suite, so runs still merge.
    let input = match &project.robot_root {
        Some((directory, name)) => {
            args.extend(["--name".into(), name.clone()]);
            directory
        }
        None => &project.root,
    };
    args.extend(["--".into(), path_argument(input)?]);
    if program.contains('\0') || args.iter().any(|arg| arg.contains('\0')) {
        bail!("Executable and arguments cannot contain NUL bytes");
    }
    let mut selected_suites: Vec<_> = tests.iter().map(|test| test.suite_name.clone()).collect();
    selected_suites.sort();
    selected_suites.dedup();
    let selection_file = compact_selection(&mut args, &output_dir)?;
    Ok(ExecutionPlan {
        root: project.root.clone(),
        program,
        args,
        cwd,
        output_dir,
        test_ids: tests.iter().map(|test| test.id.clone()).collect(),
        scope,
        selected_suites,
        filter_expression: if matches!(scope, Scope::Matching | Scope::SelectedMatching) {
            filter.expression_source().to_owned()
        } else {
            String::new()
        },
        expected_tests: tests
            .iter()
            .map(|test| {
                (
                    format!("{}.{}", test.suite_name, test.name),
                    test.path.clone(),
                )
            })
            .collect(),
        source_stamps: project.source_stamps.clone(),
        selection_file,
        kind: PlanKind::Run,
        virtual_env: None,
        env: config.env.clone(),
        info: Default::default(),
    })
}

/// The `--test` patterns that pick exactly `tests` out of the included files.
///
/// Robot tries every pattern on every test it parsed, so one per test makes a
/// large run wait minutes before it starts. None are needed when the included
/// files hold nothing else, and a complete suite needs one, `Suite.*`. (Not
/// `--suite`: Robot runs only tests matching both it and `--test`.) Either
/// would also run a test discovery did not see, so both need every included
/// file to be exact; otherwise each test is named.
fn test_patterns(project: &Project, tests: &[&Test], included: &HashSet<PathBuf>) -> Vec<String> {
    let name = |test: &Test| escape_selector(&format!("{}.{}", test.suite_name, test.name));
    if !included
        .iter()
        .all(|path| project.exact_files.contains(path))
    {
        return tests.iter().map(|test| name(test)).collect();
    }
    let selected: HashSet<&str> = tests.iter().map(|test| test.id.as_str()).collect();
    let mut partial: HashSet<&Path> = HashSet::new();
    // Every name Robot could match a pattern to that must not match, sorted.
    let mut unselected = Vec::new();
    for test in &project.tests {
        if included.contains(&test.path) && !selected.contains(test.id.as_str()) {
            partial.insert(&test.path);
            unselected.push(normalize(&test.name));
            unselected.push(normalize(&format!("{}.{}", test.suite_name, test.name)));
        }
    }
    if unselected.is_empty() {
        return Vec::new();
    }
    unselected.sort();
    let matches_unselected = |suite: &str| {
        let prefix = normalize(&format!("{suite}."));
        let first = unselected.partition_point(|name| *name < prefix);
        unselected
            .get(first)
            .is_some_and(|name| name.starts_with(&prefix))
    };
    let mut suites: HashMap<&str, bool> = HashMap::new();
    let mut patterns = Vec::new();
    for test in tests {
        if partial.contains(test.path.as_path()) {
            patterns.push(name(test));
            continue;
        }
        let suite = test.suite_name.as_str();
        match suites.get(suite) {
            Some(true) => {}
            Some(false) => patterns.push(name(test)),
            None => {
                let whole = !matches_unselected(suite);
                suites.insert(suite, whole);
                patterns.push(if whole {
                    format!("{}.*", escape_selector(suite))
                } else {
                    name(test)
                });
            }
        }
    }
    patterns
}

fn has_dynamic_name(name: &str) -> bool {
    name.contains(['\\', '\r', '\n'])
        || ["${", "@{", "&{", "%{"]
            .iter()
            .any(|marker| name.contains(marker))
}

/// Robot uses Python fnmatch-style patterns. Literal brackets and wildcards must
/// be wrapped in character classes, rather than backslash escaped.
pub fn escape_selector(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '*' => "[*]".to_owned(),
            '?' => "[?]".to_owned(),
            '[' => "[[]".to_owned(),
            ']' => "[]]".to_owned(),
            _ => c.to_string(),
        })
        .collect()
}

fn path_argument(path: &Path) -> Result<String> {
    if path.to_string_lossy().contains(['\r', '\n']) {
        bail!(
            "Robot command paths cannot contain CR or LF: {}",
            path.display()
        );
    }
    if path.to_string_lossy().contains('\\') {
        bail!(
            "Backslashes in paths cannot be represented safely by Robot path patterns: {}",
            path.display()
        );
    }
    path.to_str().map(str::to_owned).with_context(|| {
        format!(
            "Robot command paths must be valid UTF-8: {}",
            path.display()
        )
    })
}
fn resolve(base: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_owned()
    } else {
        base.join(path)
    }
}

/// Only complete, documented non-selection options are accepted. Robot accepts
/// abbreviations; a denylist cannot safely cover those or argument files.
pub fn validate_extra_args(args: &[String]) -> Result<()> {
    const VALUES: &[&str] = &[
        "--loglevel",
        "--console",
        "--consolewidth",
        "--consolecolors",
        "--consolemarkers",
        "--maxassignlength",
        "--maxerrorlines",
        "--reporttitle",
        "--logtitle",
        "--tagdoc",
        "--tagstatinclude",
        "--tagstatexclude",
        "--tagstatcombine",
        "--tagstatlink",
        "--removekeywords",
        "--flattenkeywords",
    ];
    const FLAGS: &[&str] = &["--splitlog", "--nostatusrc"];
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if FLAGS.contains(&arg.as_str()) {
            i += 1;
            continue;
        }
        if let Some((option, value)) = arg.split_once('=') {
            if VALUES.contains(&option) && !value.is_empty() {
                validate_extra_value(option, value)?;
                i += 1;
                continue;
            }
        } else if VALUES.contains(&arg.as_str()) {
            let value = args
                .get(i + 1)
                .with_context(|| format!("Missing value for {arg}"))?;
            if value.starts_with('-') || value.is_empty() {
                bail!("Missing or invalid value for {arg}");
            }
            validate_extra_value(arg, value)?;
            i += 2;
            continue;
        }
        bail!(
            "Unsupported additional Robot argument '{arg}'. Use complete safe long options; selection, input files, listeners, argument files and output paths are managed by RobotRun"
        );
    }
    Ok(())
}

// --parseinclude is case insensitive, even on a case-sensitive filesystem.
// Walk only matching ancestor paths to detect otherwise undiscovered aliases.
// This also catches ignored files with paths differing only by case.
fn audit_parseinclude_paths(root: &Path, included: &HashSet<PathBuf>) -> Result<()> {
    if root.is_file() {
        return Ok(());
    }
    let folded: HashSet<String> = included
        .iter()
        .map(|path| path_fold(&path.to_string_lossy()))
        .collect();
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)
            .with_context(|| format!("Cannot audit suite directory {}", directory.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            let fold = path_fold(&path_argument(&path)?);
            if path.is_file() && folded.contains(&fold) && !included.contains(&path) {
                bail!(
                    "Case-insensitive --parseinclude would also load undiscovered file {}. Rename case-conflicting files or discover both",
                    path.display()
                );
            }
            if path.is_dir()
                && folded
                    .iter()
                    .any(|target| target.starts_with(&format!("{fold}/")))
            {
                if entry.file_type()?.is_symlink() {
                    bail!(
                        "Cannot safely plan through a matching symbolic-link directory: {}",
                        path.display()
                    );
                }
                pending.push(path);
            }
        }
    }
    Ok(())
}

fn path_fold(path: &str) -> String {
    path.replace(['\u{130}', '\u{131}'], "i")
        .case_fold()
        .collect()
}

/// A fresh, unused history run directory (`run-YYYYMMDD-HHMMSS-NNNN`); not created.
fn unique_output_dir(parent: &Path) -> Result<PathBuf> {
    crate::history::new_run_dir(parent)
}

/// Check that the source snapshot used for static discovery is still current.
pub fn validate_source_stamps(stamps: &[(PathBuf, Option<SystemTime>, u64)]) -> Result<()> {
    for (path, modified, length) in stamps {
        let metadata = std::fs::metadata(path).with_context(|| {
            format!(
                "Project source changed or disappeared: {}. Refresh before running",
                path.display()
            )
        })?;
        let current = if metadata.is_dir() {
            (None, crate::discovery::directory_signature(path)?)
        } else {
            (metadata.modified().ok(), metadata.len())
        };
        if current != (*modified, *length) {
            bail!(
                "Project source changed since discovery: {}. Refresh before running",
                path.display()
            );
        }
    }
    Ok(())
}

/// Revalidate the snapshot and case-insensitive parse boundaries immediately
/// before starting a previously confirmed execution plan.
pub fn validate_plan(plan: &ExecutionPlan) -> Result<()> {
    validate_source_stamps(&plan.source_stamps)?;
    let included: HashSet<PathBuf> = plan
        .expected_tests
        .iter()
        .map(|(_, path)| path.clone())
        .collect();
    audit_parseinclude_paths(&plan.root, &included)
}

// macOS has a relatively small ARG_MAX. Robot's own UTF-8 argument-file
// mechanism preserves the same selectors without command-length limits.
fn compact_selection(
    args: &mut Vec<String>,
    output_dir: &Path,
) -> Result<Option<(PathBuf, String)>> {
    const DIRECT_LIMIT: usize = 48 * 1024;
    if args.iter().map(|arg| arg.len() + 1).sum::<usize>() <= DIRECT_LIMIT {
        return Ok(None);
    }
    let mut direct = Vec::new();
    let mut content = String::new();
    let mut index = 0;
    while index < args.len() {
        let option = &args[index];
        if matches!(option.as_str(), "--test" | "--parseinclude") {
            let value = args
                .get(index + 1)
                .context("Missing native selection value")?;
            if value.contains(['\r', '\n']) {
                bail!("Test selectors and source paths cannot contain CR or LF");
            }
            content.push_str(option);
            content.push('=');
            content.push_str(value);
            content.push('\n');
            index += 2;
        } else {
            direct.push(option.clone());
            index += 1;
        }
    }
    if content.is_empty() {
        return Ok(None);
    }
    let path = output_dir.join("selection.args");
    // Insert before the end-of-options marker and Robot's input directory.
    let index = direct
        .iter()
        .position(|arg| arg == "--")
        .context("Execution plan has no input boundary")?;
    direct.splice(
        index..index,
        ["--argumentfile".into(), path_argument(&path)?],
    );
    *args = direct;
    Ok(Some((path, content)))
}

fn validate_extra_value(option: &str, value: &str) -> Result<()> {
    if option == "--console" && !["verbose", "dotted", "quiet", "none"].contains(&value) {
        bail!(
            "Custom Robot console classes are not supported because they can alter the confirmed selection. Use verbose, dotted, quiet or none"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Scope;
    #[test]
    fn scope_labels_are_short_enough_for_a_history_row() {
        let labels = [
            Scope::Selected,
            Scope::Matching,
            Scope::SelectedMatching,
            Scope::Project,
        ]
        .map(|scope| scope.to_string());
        assert_eq!(
            labels,
            [
                "Explicit selection",
                "All matching tests",
                "Selected matching tests",
                "Whole project",
            ]
        );
        // A History row gives the scope about 24 cells at 122 columns.
        assert!(labels.iter().all(|label| label.len() <= 24), "{labels:?}");
    }
}
