use super::parser::{self, ParsedFile, Settings};
use crate::{
    model::{Project, Suite, normalize},
    sys,
};
use anyhow::{Context, Result, bail};
use ignore::WalkBuilder;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{Instant, SystemTime},
};

#[derive(Clone)]
struct CacheEntry {
    modified: Option<SystemTime>,
    length: u64,
    parsed: ParsedFile,
}

/// Reuses parsed files across refreshes; no file I/O is done while rendering.
#[derive(Default)]
pub struct DiscoveryCache {
    files: HashMap<PathBuf, CacheEntry>,
}

impl DiscoveryCache {
    fn parse(&mut self, path: &Path) -> Result<ParsedFile> {
        let metadata =
            fs::metadata(path).with_context(|| format!("Cannot inspect {}", path.display()))?;
        let modified = metadata.modified().ok();
        if let Some(entry) = self.files.get(path)
            && modified.is_some()
            && entry.modified == modified
            && entry.length == metadata.len()
        {
            return Ok(entry.parsed.clone());
        }
        let source = fs::read_to_string(path)
            .with_context(|| format!("Cannot read UTF-8 Robot source {}", path.display()))?;
        let parsed = parser::parse(path, &source);
        self.files.insert(
            path.to_owned(),
            CacheEntry {
                modified,
                length: metadata.len(),
                parsed: parsed.clone(),
            },
        );
        Ok(parsed)
    }

    pub fn discover(&mut self, path: &Path, respect_gitignore: bool) -> Result<Project> {
        let started = Instant::now();
        let root =
            sys::canonicalize(path).with_context(|| format!("Cannot open {}", path.display()))?;
        if !root.is_dir() && !is_robot(&root) {
            bail!("{} is not a .robot suite or directory", root.display());
        }
        let mut project = Project {
            root: root.clone(),
            ..Project::default()
        };
        let paths = if root.is_file() {
            vec![root.clone()]
        } else {
            let mut builder = WalkBuilder::new(&root);
            builder
                .follow_links(false)
                .require_git(false)
                .git_ignore(respect_gitignore)
                .git_exclude(respect_gitignore)
                .git_global(respect_gitignore)
                .filter_entry(|entry| {
                    if entry.depth() == 0 {
                        return true;
                    }
                    let name = entry.file_name().to_string_lossy();
                    if entry.file_type().is_some_and(|kind| kind.is_dir()) {
                        !matches!(
                            name.as_ref(),
                            ".git"
                                | ".venv"
                                | "venv"
                                | "__pycache__"
                                | "node_modules"
                                | "CVS"
                                | "target"
                                | ".robotrun"
                                | "results"
                                | "robot-results"
                                | "robot_results"
                        ) && !name.starts_with('_')
                    } else {
                        true
                    }
                });
            let mut paths = Vec::new();
            let mut links = Vec::new();
            for entry in builder.build() {
                match entry {
                    Ok(entry)
                        if entry.file_type().is_some_and(|kind| kind.is_file())
                            && is_robot(entry.path()) =>
                    {
                        let name = entry.file_name().to_string_lossy();
                        if !name.starts_with('_') || name.eq_ignore_ascii_case("__init__.robot") {
                            paths.push(entry.path().to_owned());
                        }
                    }
                    Ok(entry) if entry.path_is_symlink() && hides_suites(&root, entry.path()) => {
                        links.push(entry.path().to_owned());
                    }
                    Ok(_) => {}
                    Err(error) => project.warnings.push(error.to_string()),
                }
            }
            paths.sort();
            links.sort();
            project.warnings.extend(links.iter().map(|link| {
                format!(
                    "{} is a symbolic link, which RobotRun does not follow: its tests are left out",
                    link.display()
                )
            }));
            paths
        };
        let mut parsed = BTreeMap::new();
        for path in paths {
            match self.parse(&path) {
                Ok(file) => {
                    project.warnings.extend(file.warnings.iter().cloned());
                    parsed.insert(path, file);
                }
                Err(error) => project.warnings.push(format!("{error:#}")),
            }
        }
        // Native Robot loads initialization files even when --parseinclude or
        // .gitignore would omit them; load every ancestor of included suites.
        if root.is_dir() {
            let mut directories = HashSet::new();
            for path in parsed.keys().filter(|path| !is_init(path)) {
                for directory in path
                    .parent()
                    .unwrap()
                    .ancestors()
                    .take_while(|dir| dir.starts_with(&root))
                {
                    directories.insert(directory.to_owned());
                }
            }
            for directory in directories {
                project.source_stamps.push((
                    directory.clone(),
                    None,
                    directory_signature(&directory)?,
                ));
                let mut initializers = Vec::new();
                for entry in fs::read_dir(&directory).with_context(|| {
                    format!(
                        "Cannot inspect initialization files in {}",
                        directory.display()
                    )
                })? {
                    let path = entry?.path();
                    if path.is_file() && is_robot(&path) && is_init(&path) {
                        initializers.push(path);
                    }
                }
                if initializers.len() > 1 {
                    bail!("Multiple initialization files in {}", directory.display());
                }
                for path in initializers {
                    if let std::collections::btree_map::Entry::Vacant(entry) =
                        parsed.entry(path.clone())
                    {
                        let file = self.parse(&path)?;
                        project.warnings.extend(file.warnings.iter().cloned());
                        entry.insert(file);
                    }
                }
            }
        }
        let live_paths: HashSet<_> = parsed.keys().cloned().collect();
        self.files.retain(|path, _| live_paths.contains(path));
        for (path, entry) in &self.files {
            project
                .source_stamps
                .push((path.clone(), entry.modified, entry.length));
        }
        project
            .source_stamps
            .sort_by(|left, right| left.0.cmp(&right.0));
        // Without a modification time an edit could go unnoticed.
        if !parsed.values().any(|file| file.sets_language) {
            project.exact_files = parsed
                .iter()
                .filter(|(path, file)| {
                    file.exact
                        && self
                            .files
                            .get(*path)
                            .is_some_and(|entry| entry.modified.is_some())
                })
                .map(|(path, _)| path.clone())
                .collect();
        }
        let mut directory_names: HashMap<PathBuf, String> = HashMap::new();
        let mut initializer_settings: HashMap<PathBuf, Settings> = HashMap::new();
        let mut tag_names: HashMap<String, String> = HashMap::new();
        if root.is_dir() {
            directory_names.insert(root.clone(), display_name(&root));
            for (path, file) in &parsed {
                if is_init(path) {
                    initializer_settings
                        .insert(path.parent().unwrap().to_owned(), file.settings.clone());
                    if let Some(name) = &file.settings.name {
                        directory_names.insert(path.parent().unwrap().to_owned(), name.clone());
                    }
                    if !file.tests.is_empty() {
                        project.warnings.push(format!(
                            "{}: tests in initialization files are ignored",
                            path.display()
                        ));
                    }
                    if !file.settings.default_tags.is_empty() || file.settings.template.is_some() {
                        project.warnings.push(format!("{}: Default Tags and Test Template are unsupported in initialization files", path.display()));
                    }
                }
            }
        }
        for (path, file) in &parsed {
            if is_init(path) || file.tests.is_empty() {
                continue;
            }
            let mut ancestors: Vec<Settings> = Vec::new();
            let suite_file_name = file
                .settings
                .name
                .clone()
                .unwrap_or_else(|| display_name(path));
            let suite_name = if root.is_file() {
                suite_file_name.clone()
            } else {
                let mut dirs: Vec<_> = path
                    .parent()
                    .unwrap()
                    .ancestors()
                    .take_while(|dir| dir.starts_with(&root))
                    .collect();
                dirs.reverse();
                let mut names = Vec::new();
                for directory in dirs {
                    if let Some(settings) = initializer_settings.get(directory) {
                        ancestors.push(settings.clone());
                    }
                    names.push(
                        directory_names
                            .get(directory)
                            .cloned()
                            .unwrap_or_else(|| display_name(directory)),
                    );
                }
                names.push(suite_file_name.clone());
                names.join(".")
            };
            let tests = parser::apply_defaults(file, &ancestors, &suite_name);
            let mut indices = Vec::with_capacity(tests.len());
            let mut occurrence = HashMap::new();
            for mut test in tests {
                let count = occurrence.entry(test.name.clone()).or_insert(0);
                *count += 1;
                test.id = format!(
                    "{}::{}::{}::{}",
                    test.path.display(),
                    test.suite_name,
                    test.name,
                    count
                );
                let index = project.tests.len();
                indices.push(index);
                for tag in &test.tags {
                    let label = tag_names
                        .entry(normalize(tag))
                        .or_insert_with(|| tag.clone());
                    project.tags.entry(label.clone()).or_default().push(index);
                }
                if test.dynamic_metadata {
                    project.warnings.push(format!("{}:{}: statically unresolved test identity or tags; filter-based execution may be unavailable", path.display(), test.start_line));
                }
                project.tests.push(test);
            }
            project.suites.push(Suite {
                name: suite_file_name,
                long_name: suite_name,
                path: path.clone(),
                tests: indices,
            });
        }
        if root.is_dir() {
            project.robot_root = robot_root(
                &root,
                project
                    .suites
                    .iter()
                    .filter_map(|suite| suite.path.parent()),
                |directory| initializer_settings.contains_key(directory),
                |directory| {
                    directory_names
                        .get(directory)
                        .cloned()
                        .unwrap_or_else(|| display_name(directory))
                },
            );
        }
        let mut identities = HashMap::new();
        for test in &project.tests {
            let identity = normalize(&format!("{}.{}", test.suite_name, test.name));
            if identities.insert(identity, test.id.clone()).is_some() {
                project.warnings.push(format!("{}:{}: duplicate normalized suite/test identity; partial execution may be ambiguous", test.path.display(), test.start_line));
            }
        }
        project.discovery_elapsed = started.elapsed();
        if project.tests.is_empty() {
            let detail = if project.warnings.is_empty() {
                String::new()
            } else {
                format!("\n{}", project.warnings.join("\n"))
            };
            bail!(
                "No executable Robot Framework tests found in {}. Resource and __init__.robot files are not executable suites. Check .gitignore or use --no-gitignore.{detail}",
                root.display()
            );
        }
        Ok(project)
    }
}

/// The deepest directory under `root` that holds every suite directory, going
/// down only through directories without an initialization file (Robot would
/// skip that file's settings if it started below it), with the long name its
/// suite has under `root`. `None` when that is `root` itself.
fn robot_root<'a>(
    root: &Path,
    suite_dirs: impl Iterator<Item = &'a Path>,
    has_initializer: impl Fn(&Path) -> bool,
    name: impl Fn(&Path) -> String,
) -> Option<(PathBuf, String)> {
    let mut common: Option<PathBuf> = None;
    for directory in suite_dirs {
        let directory = directory.strip_prefix(root).ok()?;
        common = Some(match common {
            None => directory.to_owned(),
            Some(common) => common
                .components()
                .zip(directory.components())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .collect(),
        });
    }
    let mut current = root.to_owned();
    let mut names = vec![name(root)];
    for component in common?.components() {
        if has_initializer(&current) {
            break;
        }
        current.push(component);
        names.push(name(&current));
    }
    (current != root).then(|| (current, names.join(".")))
}

fn is_robot(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("robot"))
}
/// Whether Robot would find suites through this link that the list lacks.
fn hides_suites(root: &Path, link: &Path) -> bool {
    /// How far to look into a linked directory: it can be a whole disk.
    const LOOK: usize = 1000;
    let named_out = |name: &std::ffi::OsStr| name.to_string_lossy().starts_with(['_', '.']);
    let Ok(target) = sys::canonicalize(link) else {
        return false;
    };
    if link.file_name().is_none_or(named_out) || root.starts_with(&target) {
        return false;
    }
    if target.is_file() {
        return is_robot(link);
    }
    let mut looked = WalkBuilder::new(&target);
    (looked.require_git(false).build().take(LOOK).flatten())
        .any(|entry| is_robot(entry.path()) && !named_out(entry.file_name()))
}
fn is_init(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("__init__.robot"))
}

/// Robot removes numerical ordering prefixes and title-cases all-lowercase names.
fn display_name(path: &Path) -> String {
    let raw = if path.is_file() {
        path.file_stem()
    } else {
        path.file_name()
    }
    .unwrap_or_default()
    .to_string_lossy();
    let raw = raw
        .split_once("__")
        .filter(|(_, suffix)| !suffix.is_empty())
        .map_or(raw.as_ref(), |(_, rest)| rest)
        .replace('_', " ");
    let raw = raw.trim();
    let has_cased = raw.chars().any(|c| c.is_lowercase() || c.is_uppercase());
    if has_cased && raw.chars().all(|c| !c.is_uppercase()) {
        let mut word_start = true;
        let mut name = String::new();
        for c in raw.chars() {
            if word_start {
                name.extend(c.to_uppercase());
            } else {
                name.extend(c.to_lowercase());
            }
            word_start = !c.is_alphabetic();
        }
        name
    } else {
        raw.to_owned()
    }
}

pub fn discover(path: &Path, respect_gitignore: bool) -> Result<Project> {
    DiscoveryCache::default().discover(path, respect_gitignore)
}

/// Snapshot of immediately contained Robot source filenames. Result/output directory
/// creation does not invalidate a plan, but adding/removing an initializer does.
pub fn directory_signature(directory: &Path) -> Result<u64> {
    use std::hash::{Hash, Hasher};
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() && is_robot(&path) {
            names.push(entry.file_name());
        }
    }
    names.sort();
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    names.hash(&mut hash);
    Ok(hash.finish())
}
