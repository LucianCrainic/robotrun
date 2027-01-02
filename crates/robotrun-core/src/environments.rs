//! Python environments: pure discovery, probing for Robot Framework, and the
//! environment a run uses (ADR 0002 D4).
use crate::{
    config::EnvironmentsConfig,
    dirs::{Dirs, expand_tilde},
    sys,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncReadExt};

/// Where an environment was found, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvSource {
    Project,
    Active,
    Virtualenvwrapper,
    Pyenv,
    Poetry,
    Pipenv,
    Conda,
    Hatch,
    /// `environments.search_paths`.
    Configured,
}

/// What probing an interpreter found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Probe {
    Pending,
    /// `robot` is `None` when `import robot` failed.
    Ready {
        python: String,
        robot: Option<String>,
    },
    Failed(String),
}

/// A discovered Python environment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Environment {
    pub name: String,
    pub source: EnvSource,
    pub root: PathBuf,
    pub interpreter: PathBuf,
    pub probe: Probe,
}

/// Everything discovery reads besides the filesystem, so tests can fake it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveryInput {
    pub project: PathBuf,
    pub home: PathBuf,
    /// `VIRTUAL_ENV`, `CONDA_PREFIX`, `WORKON_HOME`, `PYENV_ROOT` when set.
    pub vars: BTreeMap<String, String>,
    /// Tilde-expanded `environments.search_paths`.
    pub search_paths: Vec<PathBuf>,
    pub include: Vec<EnvSource>,
}

/// Why the active environment was chosen (ADR 0002 D4, highest precedence first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EnvReason {
    Cli,
    Remembered,
    Default,
    Project,
    Active,
    Path,
    Picked,
}

/// What a run uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveEnvironment {
    /// Waiting for project-local probes; a run uses the next fallback.
    Resolving,
    /// Looked up in `Session::environments()`.
    Environment {
        interpreter: PathBuf,
        reason: EnvReason,
    },
    /// `--robot`/`--python` or `robot.command` on `PATH`; `python` runs `program -m robot`.
    Command {
        program: String,
        python: bool,
        reason: EnvReason,
    },
}

/// The environment variables discovery reads.
const VARS: [&str; 4] = ["VIRTUAL_ENV", "CONDA_PREFIX", "WORKON_HOME", "PYENV_ROOT"];

impl DiscoveryInput {
    /// Read the process environment. Without `auto_detect` only `search_paths`
    /// are searched; non-empty `search_paths` imply the `configured` source.
    /// Search paths expand `~`; relative ones are inside `project`.
    pub fn from_env(project: &Path, config: &EnvironmentsConfig, dirs: &Dirs) -> Self {
        let vars = VARS
            .iter()
            .filter_map(|name| {
                let value = std::env::var(name).ok().filter(|value| !value.is_empty())?;
                Some((name.to_string(), value))
            })
            .collect();
        let search_paths: Vec<_> = config
            .search_paths
            .iter()
            .map(|path| {
                let path = expand_tilde(path, &dirs.home);
                if path.is_absolute() {
                    path
                } else {
                    project.join(path)
                }
            })
            .collect();
        let mut include = if config.auto_detect {
            config.include.clone()
        } else {
            vec![]
        };
        if !search_paths.is_empty() && !include.contains(&EnvSource::Configured) {
            include.push(EnvSource::Configured);
        }
        Self {
            project: project.to_path_buf(),
            home: dirs.home.clone(),
            vars,
            search_paths,
            include,
        }
    }
}

/// Probes running at once.
pub const PROBE_PARALLELISM: usize = 8;
/// How long one probe may take.
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

/// Every environment the included sources find, deduplicated by canonical
/// interpreter (the first source wins). Probes are `Pending`.
///
/// Sources are searched in display order; within a source, environments are
/// sorted by name. An environment needs an existing interpreter. Missing
/// directories and unreadable entries are skipped silently.
///
/// "Canonical interpreter" is the canonical environment root plus the
/// interpreter's path inside it, not the interpreter's canonical path: a
/// venv's `bin/python` is usually a symlink to its base interpreter, and
/// following it would merge every venv into its base.
pub fn discover(input: &DiscoveryInput) -> Vec<Environment> {
    const ORDER: [EnvSource; 9] = [
        EnvSource::Project,
        EnvSource::Active,
        EnvSource::Virtualenvwrapper,
        EnvSource::Pyenv,
        EnvSource::Poetry,
        EnvSource::Pipenv,
        EnvSource::Conda,
        EnvSource::Hatch,
        EnvSource::Configured,
    ];
    let mut seen = HashSet::new();
    let mut found = vec![];
    for source in ORDER {
        if !input.include.contains(&source) {
            continue;
        }
        let mut candidates = candidates(source, input);
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        for (name, root) in candidates {
            let interpreter = interpreter(&root);
            if !interpreter.is_file() {
                continue;
            }
            let inside = interpreter
                .strip_prefix(&root)
                .map(Path::to_path_buf)
                .unwrap_or_default();
            let key = (
                sys::canonicalize(&root).unwrap_or_else(|_| root.clone()),
                inside,
            );
            if seen.insert(key) {
                found.push(Environment {
                    name,
                    source,
                    root,
                    interpreter,
                    probe: Probe::Pending,
                });
            }
        }
    }
    found
}

/// Directory names never searched below the project root (`.robotrun` holds
/// the default history directory).
const PROJECT_SKIP: [&str; 4] = [".git", "node_modules", ".robotrun", "__pycache__"];
/// How many directory levels below hatch's environment root are searched.
const HATCH_DEPTH: usize = 4;
/// Conda, mamba and micromamba installations below `home`; the installers for
/// Windows also offer `AppData/Local`.
const CONDA_BASES: [&str; 9] = [
    "miniconda3",
    "anaconda3",
    "miniforge3",
    "mambaforge",
    "micromamba",
    ".conda",
    "AppData/Local/miniconda3",
    "AppData/Local/anaconda3",
    "AppData/Local/miniforge3",
];

/// The `(name, root)` pairs a source offers; the caller drops roots without
/// an interpreter.
fn candidates(source: EnvSource, input: &DiscoveryInput) -> Vec<(String, PathBuf)> {
    // Without a known home, home-relative places would be below the current
    // directory: they are not searched (a variable such as `WORKON_HOME` is).
    let home = |path: &str| {
        (input.home.is_absolute())
            // Part by part, so a path has one kind of separator.
            .then(|| {
                path.split('/')
                    .fold(input.home.clone(), |dir, part| dir.join(part))
            })
            .into_iter()
    };
    let var = |name: &str| {
        input
            .vars
            .get(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    match source {
        EnvSource::Project => project_environments(&input.project),
        EnvSource::Active => ["VIRTUAL_ENV", "CONDA_PREFIX"]
            .into_iter()
            .filter_map(var)
            .map(|root| (dir_name(&root), root))
            .collect(),
        EnvSource::Virtualenvwrapper => {
            // virtualenvwrapper-win has a default of its own.
            let windows = cfg!(windows).then(|| home("Envs")).into_iter().flatten();
            let workon = var("WORKON_HOME").map_or_else(|| home(".virtualenvs").next(), Some);
            (workon
                .into_iter()
                .chain(windows)
                .chain(home(".venvs"))
                .chain(home("venvs")))
            .flat_map(|dir| children(&dir))
            .collect()
        }
        EnvSource::Pyenv => {
            let default = if cfg!(windows) {
                ".pyenv/pyenv-win"
            } else {
                ".pyenv"
            };
            let root = var("PYENV_ROOT").map_or_else(|| home(default).next(), Some);
            let mut found = vec![];
            if let Some(versions) = root.map(|root| root.join("versions")) {
                found.extend(children(&versions));
                for version in subdirectories(&versions) {
                    found.extend(children(&version.join("envs")));
                }
            }
            found
        }
        EnvSource::Poetry => {
            let mut dirs: Vec<_> = home(".cache/pypoetry/virtualenvs").collect();
            if cfg!(target_os = "macos") {
                dirs.extend(home("Library/Caches/pypoetry/virtualenvs"));
            }
            if cfg!(windows) {
                dirs.extend(home("AppData/Local/pypoetry/Cache/virtualenvs"));
            }
            dirs.iter().flat_map(|dir| children(dir)).collect()
        }
        EnvSource::Pipenv => home(".local/share/virtualenvs")
            .flat_map(|dir| children(&dir))
            .collect(),
        EnvSource::Conda => {
            let mut found = vec![];
            for base in CONDA_BASES.into_iter().flat_map(home) {
                if base.join("conda-meta").is_dir() {
                    found.push((dir_name(&base), base.clone()));
                }
                found.extend(
                    children(&base.join("envs"))
                        .into_iter()
                        .filter(|(_, root)| root.join("conda-meta").is_dir()),
                );
            }
            found
        }
        EnvSource::Hatch => {
            let mut roots: Vec<_> = home(".local/share/hatch/env/virtual").collect();
            if cfg!(target_os = "macos") {
                roots.extend(home("Library/Application Support/hatch/env/virtual"));
            }
            if cfg!(windows) {
                roots.extend(home("AppData/Local/hatch/env/virtual"));
            }
            let mut found = vec![];
            for root in &roots {
                hatch_environments(root, root, HATCH_DEPTH, &mut found);
            }
            found
        }
        EnvSource::Configured => input
            .search_paths
            .iter()
            .flat_map(|path| {
                if is_environment(path) {
                    vec![(dir_name(path), path.clone())]
                } else {
                    children(path)
                }
            })
            .collect(),
    }
}

/// Directories at depth 1 holding `pyvenv.cfg` (or named `.venv`), and
/// `*/.venv` at depth 2. A `.env` file (dotenv) is not a directory.
fn project_environments(project: &Path) -> Vec<(String, PathBuf)> {
    let mut found = vec![];
    for dir in subdirectories(project) {
        let name = dir_name(&dir);
        if PROJECT_SKIP.contains(&name.as_str()) {
            continue;
        }
        if name == ".venv" || dir.join("pyvenv.cfg").is_file() {
            found.push((name, dir));
            continue;
        }
        let nested = dir.join(".venv");
        if nested.is_dir() {
            found.push((format!("{name}/.venv"), nested));
        }
    }
    found
}

/// Venvs below hatch's environment root (`<project>/<hash>/<env>`), at most
/// `depth` levels down, named by their path below `root`.
fn hatch_environments(root: &Path, dir: &Path, depth: usize, found: &mut Vec<(String, PathBuf)>) {
    if depth == 0 {
        return;
    }
    for child in subdirectories(dir) {
        if child.join("pyvenv.cfg").is_file() {
            let name = child
                .strip_prefix(root)
                .unwrap_or(&child)
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            found.push((name, child));
        } else {
            hatch_environments(root, &child, depth - 1, found);
        }
    }
}

/// A venv (`pyvenv.cfg`), a conda environment (`conda-meta/`) or any
/// directory with an interpreter.
fn is_environment(root: &Path) -> bool {
    root.join("pyvenv.cfg").is_file()
        || root.join("conda-meta").is_dir()
        || interpreter(root).is_file()
}

/// `(name, path)` of each readable subdirectory of `dir`.
fn children(dir: &Path) -> Vec<(String, PathBuf)> {
    subdirectories(dir)
        .into_iter()
        .map(|path| (dir_name(&path), path))
        .collect()
}

/// Readable subdirectories of `dir`, symlinks followed, unsorted.
fn subdirectories(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return vec![];
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

fn dir_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// The interpreter of a venv, conda environment or Python installation
/// rooted at `root`: `bin/python`. On Windows a venv has it in `Scripts`, and
/// a conda environment or an installation in `root` itself.
pub fn interpreter(root: &Path) -> PathBuf {
    if !cfg!(windows) {
        return root.join("bin").join("python");
    }
    let scripts = root.join("Scripts").join("python.exe");
    let own = root.join("python.exe");
    if !scripts.is_file() && own.is_file() {
        own
    } else {
        scripts
    }
}

/// The root of the environment `interpreter` is in, by where it is: the
/// inverse of `interpreter`.
pub fn root_of(interpreter: &Path) -> Option<&Path> {
    let dir = interpreter.parent()?;
    let programs = if cfg!(windows) { "Scripts" } else { "bin" };
    if (dir.file_name()).is_some_and(|name| name.eq_ignore_ascii_case(programs)) {
        dir.parent()
    } else {
        cfg!(windows).then_some(dir)
    }
}

/// Prints the Python version, then the Robot Framework version; when
/// `import robot` fails only the first line is printed (one process).
///
/// `python -c` puts the current directory first on `sys.path`; the script
/// drops that entry before importing, so a `robot.py` in the directory the
/// probe runs in is never imported (unless `-P`/`PYTHONSAFEPATH` already left
/// it out, Python 3.11+). `-I` would do it too but also drops the user
/// site-packages, where Robot Framework may be installed.
const PROBE_SCRIPT: &str = "import sys; getattr(sys.flags, 'safe_path', 0) or sys.path.pop(0); print(sys.version.split()[0], flush=True); import robot; print(robot.__version__)";
/// Probe output beyond this many bytes per pipe is rejected.
const PROBE_MAX_BYTES: usize = 32 * 1024;

/// Ask `interpreter` for its Python and Robot Framework versions.
///
/// No shell, stdin null, `ROBOT_OPTIONS`/`REBOT_OPTIONS` removed, bounded
/// output; the probe and what it started are killed when it exits and when
/// `timeout` passes.
pub async fn probe(interpreter: &Path, timeout: Duration) -> Probe {
    // The probe runs in a neutral directory: the interpreter's own, else the
    // temporary directory; a relative interpreter path is resolved first.
    let interpreter = if interpreter.components().count() > 1 && interpreter.is_relative() {
        std::env::current_dir()
            .map_or_else(|_| interpreter.to_path_buf(), |cwd| cwd.join(interpreter))
    } else {
        interpreter.to_path_buf()
    };
    let interpreter = interpreter.as_path();
    let neutral = (interpreter.parent())
        .filter(|parent| parent.is_absolute() && parent.is_dir())
        .map_or_else(std::env::temp_dir, Path::to_path_buf);
    let mut command = tokio::process::Command::new(interpreter);
    command
        .args(["-c", PROBE_SCRIPT])
        .current_dir(neutral)
        .env_remove("ROBOT_OPTIONS")
        .env_remove("REBOT_OPTIONS")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    sys::own_tree(command.as_std_mut());
    crate::child_env::apply(command.as_std_mut());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return Probe::Failed(format!("cannot run {}: {error}", interpreter.display()));
        }
    };
    let mut tree = sys::Tree::of(&child);
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        return Probe::Failed("the probe has no output pipes".into());
    };
    let outcome = tokio::time::timeout(timeout, async {
        tokio::join!(
            async {
                let status = child.wait().await;
                // Descendants holding the pipes open must not stall the probe.
                tree.kill();
                status
            },
            bounded(stdout),
            bounded(stderr),
        )
    })
    .await;
    tree.kill();
    let (status, stdout, stderr) = match outcome {
        Ok(output) => output,
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            return Probe::Failed(format!("no answer within {} s", timeout.as_secs_f64()));
        }
    };
    let status = match status {
        Ok(status) => status,
        Err(error) => return Probe::Failed(format!("cannot wait for the probe: {error}")),
    };
    let (Some(stdout), Some(stderr)) = (stdout, stderr) else {
        return Probe::Failed(format!("output exceeded {PROBE_MAX_BYTES} bytes"));
    };
    parse_probe(
        status.success(),
        &String::from_utf8_lossy(&stdout),
        &String::from_utf8_lossy(&stderr),
    )
}

/// Interpret what `PROBE_SCRIPT` printed: two versions and success → Robot;
/// only the Python version and failure → no Robot; anything else → failed.
fn parse_probe(success: bool, stdout: &str, stderr: &str) -> Probe {
    let mut lines = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let (first, second, rest) = (lines.next(), lines.next(), lines.next());
    match (first.filter(|line| is_version(line)), second, rest, success) {
        (Some(python), Some(robot), None, true) if is_version(robot) => Probe::Ready {
            python: python.into(),
            robot: Some(robot.into()),
        },
        (Some(python), None, None, false) => Probe::Ready {
            python: python.into(),
            robot: None,
        },
        _ => {
            let detail = [stdout.trim(), stderr.trim()]
                .into_iter()
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            Probe::Failed(if detail.is_empty() {
                "no version reported".into()
            } else {
                let detail: String = detail.chars().take(200).collect();
                format!("unexpected output: {detail}")
            })
        }
    }
}

/// `3.12.3`, `7.1.1`, `7.0rc1`, `3.13.0a1+`: a digit first, a dot, no spaces.
fn is_version(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit())
        && text.contains('.')
        && !text.contains(char::is_whitespace)
        && text.len() <= 40
}

/// At most `PROBE_MAX_BYTES` of a pipe; `None` when there was more or it failed.
async fn bounded(input: impl AsyncRead + Unpin) -> Option<Vec<u8>> {
    let mut output = Vec::new();
    input
        .take((PROBE_MAX_BYTES + 1) as u64)
        .read_to_end(&mut output)
        .await
        .ok()?;
    (output.len() <= PROBE_MAX_BYTES).then_some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_interpreter_is_where_the_system_keeps_it_and_names_its_environment() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let venv = if cfg!(windows) {
            root.join("Scripts").join("python.exe")
        } else {
            root.join("bin").join("python")
        };
        assert_eq!(interpreter(root), venv);
        assert_eq!(root_of(&venv), Some(root));
        // Conda on Windows keeps it in the root, and has a `Scripts` too.
        let own = root.join("python.exe");
        std::fs::write(&own, "").unwrap();
        std::fs::create_dir(root.join("Scripts")).unwrap();
        if cfg!(windows) {
            assert_eq!(interpreter(root), own);
            assert_eq!(root_of(&own), Some(root));
        } else {
            assert_eq!(interpreter(root), venv);
            assert_eq!(root_of(&own), None);
        }
    }

    #[test]
    fn discovery_input_expands_search_paths_and_implies_configured() {
        let dirs = Dirs {
            home: PathBuf::from("/home/me"),
            config_home: PathBuf::from("/home/me/.config"),
            state_home: PathBuf::from("/home/me/.local/state"),
        };
        let config = EnvironmentsConfig {
            search_paths: vec![PathBuf::from("~/venvs")],
            ..EnvironmentsConfig::default()
        };
        let input = DiscoveryInput::from_env(Path::new("/project"), &config, &dirs);
        assert_eq!(input.project, Path::new("/project"));
        assert_eq!(input.home, dirs.home);
        assert_eq!(input.search_paths, [dirs.home.join("venvs")]);
        assert_eq!(input.include.last(), Some(&EnvSource::Configured));
        assert_eq!(
            input.include[..8],
            EnvironmentsConfig::default().include[..]
        );
        assert!(input.vars.keys().all(|name| VARS.contains(&name.as_str())));

        let manual = EnvironmentsConfig {
            auto_detect: false,
            ..EnvironmentsConfig::default()
        };
        let input = DiscoveryInput::from_env(Path::new("/project"), &manual, &dirs);
        assert!(input.include.is_empty());
    }

    #[test]
    fn relative_search_paths_are_inside_the_project() {
        let dirs = Dirs {
            home: PathBuf::from("/home/me"),
            config_home: PathBuf::from("/home/me/.config"),
            state_home: PathBuf::from("/home/me/.local/state"),
        };
        let absolute = if cfg!(windows) {
            "C:/opt/envs"
        } else {
            "/opt/envs"
        };
        let config = EnvironmentsConfig {
            search_paths: vec!["envs".into(), "./more/../venvs".into(), absolute.into()],
            ..EnvironmentsConfig::default()
        };
        let project = Path::new("/project");
        let input = DiscoveryInput::from_env(project, &config, &dirs);
        assert_eq!(
            input.search_paths,
            [
                project.join("envs"),
                project.join("./more/../venvs"),
                PathBuf::from(absolute)
            ]
        );
    }

    // On Windows the two directories can be on different drives.
    #[cfg(unix)]
    #[test]
    fn home_sources_are_not_searched_without_a_known_home() {
        let temp = tempfile::tempdir().unwrap();
        let home = crate::dirs::canonicalize(temp.path()).unwrap();
        let python = home.join(".virtualenvs/one/bin/python");
        std::fs::create_dir_all(python.parent().unwrap()).unwrap();
        std::fs::write(&python, "").unwrap();
        // The same directory as a path relative to the current directory,
        // which is where a relative home would be looked up.
        let current = crate::dirs::canonicalize(&std::env::current_dir().unwrap()).unwrap();
        let up = "../".repeat(current.components().count() - 1);
        let relative = PathBuf::from(up).join(home.strip_prefix("/").unwrap());
        assert!(relative.is_relative() && relative.join(".virtualenvs").is_dir());
        let input = |home: PathBuf| DiscoveryInput {
            project: home.join("project"),
            home,
            vars: Default::default(),
            search_paths: vec![],
            include: vec![EnvSource::Virtualenvwrapper],
        };
        assert_eq!(discover(&input(home.clone())).len(), 1);
        assert!(discover(&input(relative)).is_empty());
        assert!(discover(&input(PathBuf::new())).is_empty());
    }

    #[test]
    fn probe_output_is_parsed_into_versions_or_a_failure() {
        let ready = |robot: Option<&str>| Probe::Ready {
            python: "3.12.3".into(),
            robot: robot.map(Into::into),
        };
        assert_eq!(
            parse_probe(true, "3.12.3\n7.1.1\n", ""),
            ready(Some("7.1.1"))
        );
        assert_eq!(
            parse_probe(true, "3.12.3\r\n7.0rc1\r\n", ""),
            ready(Some("7.0rc1"))
        );
        assert_eq!(
            parse_probe(
                false,
                "3.12.3\n",
                "ModuleNotFoundError: No module named 'robot'"
            ),
            ready(None)
        );
        for (success, stdout) in [
            (true, ""),
            (false, ""),
            (true, "3.12.3\n"),
            (true, "Python 3.12.3\n7.1.1\n"),
            (true, "3.12.3\n7.1.1\nextra\n"),
            (true, "3.12.3\nnot a version\n"),
            (false, "3.12.3\n7.1.1\n"),
        ] {
            assert!(
                matches!(parse_probe(success, stdout, ""), Probe::Failed(_)),
                "{success} {stdout:?}"
            );
        }
        let Probe::Failed(reason) = parse_probe(false, "", "boom") else {
            panic!("expected a failure");
        };
        assert_eq!(reason, "unexpected output: boom");
        let Probe::Failed(reason) = parse_probe(false, "", "") else {
            panic!("expected a failure");
        };
        assert_eq!(reason, "no version reported");
    }

    #[test]
    fn versions_start_with_a_digit_and_have_no_spaces() {
        for version in ["3.12.3", "7.1.1", "7.0rc1", "3.13.0a1+"] {
            assert!(is_version(version), "{version}");
        }
        for text in ["", "7", "v7.1", "Robot 7.1", "7.1 extra"] {
            assert!(!is_version(text), "{text}");
        }
    }

    #[tokio::test]
    async fn probe_output_beyond_the_limit_is_rejected() {
        let data = vec![b'x'; PROBE_MAX_BYTES + 1];
        assert_eq!(bounded(&data[..]).await, None);
        assert_eq!(
            bounded(&data[..PROBE_MAX_BYTES]).await.map(|out| out.len()),
            Some(PROBE_MAX_BYTES)
        );
    }

    #[tokio::test]
    async fn a_missing_interpreter_fails_the_probe() {
        let missing = Path::new("/robotrun-missing-interpreter-4c1e/bin/python");
        let Probe::Failed(reason) = probe(missing, PROBE_TIMEOUT).await else {
            panic!("expected a failure");
        };
        assert!(reason.starts_with("cannot run"), "{reason}");
    }

    #[test]
    fn sources_serialize_in_lowercase() {
        #[derive(Serialize, Deserialize)]
        struct Wrapper {
            source: EnvSource,
        }
        let text = toml::to_string(&Wrapper {
            source: EnvSource::Virtualenvwrapper,
        })
        .unwrap();
        assert_eq!(text.trim(), r#"source = "virtualenvwrapper""#);
        let back: Wrapper = toml::from_str(r#"source = "configured""#).unwrap();
        assert_eq!(back.source, EnvSource::Configured);
    }
}
