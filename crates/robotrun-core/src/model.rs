use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    time::Duration,
};
use unicode_casefold::UnicodeCaseFold;

#[derive(Clone, Debug, Default)]
pub struct Test {
    pub id: String,
    pub name: String,
    pub suite_name: String,
    pub path: PathBuf,
    pub start_line: usize,
    pub end_line: usize,
    pub documentation: String,
    pub tags: Vec<String>,
    pub explicit_tags: Vec<String>,
    pub setup: Option<String>,
    pub teardown: Option<String>,
    pub timeout: Option<String>,
    pub template: Option<String>,
    pub source: String,
    /// Metadata containing variables or otherwise unresolved static constructs.
    pub dynamic_metadata: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Suite {
    pub name: String,
    pub long_name: String,
    pub path: PathBuf,
    pub tests: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct Project {
    /// Canonical original input; Robot's input unless `robot_root` is set.
    pub root: PathBuf,
    pub suites: Vec<Suite>,
    pub tests: Vec<Test>,
    pub tags: BTreeMap<String, Vec<usize>>,
    pub warnings: Vec<String>,
    pub discovery_elapsed: Duration,
    pub source_stamps: Vec<(PathBuf, Option<std::time::SystemTime>, u64)>,
    /// Suite files in which Robot provably finds exactly the tests listed
    /// here, so a run may include one whole instead of naming its tests.
    pub exact_files: HashSet<PathBuf>,
    /// Where Robot starts, when not at `root`: the deepest directory holding
    /// every suite with no initialization file above it, and the long name its
    /// suite has under `root`. Robot walks every directory under its input
    /// before it runs a test (it cannot skip `target/` or a `venv/`), so a
    /// project opened above its tests would otherwise wait on that walk.
    pub robot_root: Option<(PathBuf, String)>,
}
impl Project {
    /// A source path for display: relative to the root, else to the root's
    /// parent (so the root itself keeps its name), else unchanged.
    pub fn relative<'a>(&self, path: &'a Path) -> &'a Path {
        let root = &self.root;
        path.strip_prefix(root)
            .ok()
            .filter(|relative| !relative.as_os_str().is_empty())
            .or_else(|| {
                root.parent()
                    .and_then(|parent| path.strip_prefix(parent).ok())
            })
            .unwrap_or(path)
    }
}

/// A leading identifier such as `T01`, `T01-TC03`, `TC-001` or `JIRA-1234`,
/// split from the readable title that follows it. Returns the byte ranges
/// `(code_end, title_start)` within `name`, or `None` when the name has no code.
///
/// A code is the first whitespace-delimited word: an uppercase letter first,
/// then only uppercase letters, digits, `-`, `_` or `.`, with at least one
/// digit, ending in a letter or digit (an optional trailing `:` is dropped).
/// A title must follow, optionally after a `-`, `–`, `—`, `:` or `·` separator.
pub fn split_code(name: &str) -> Option<(usize, usize)> {
    let word_end = name.find(char::is_whitespace)?;
    let word = &name[..word_end];
    let code = word.strip_suffix(':').unwrap_or(word);
    let valid = code.len() <= 24
        && code.starts_with(|c: char| c.is_ascii_uppercase())
        && code.ends_with(|c: char| c.is_ascii_alphanumeric())
        && code.bytes().any(|b| b.is_ascii_digit())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"-_.".contains(&b));
    if !valid {
        return None;
    }
    let mut rest = name[word_end..].trim_start();
    for separator in ["-", "–", "—", ":", "·"] {
        if let Some(after) = rest.strip_prefix(separator)
            && after.starts_with(char::is_whitespace)
        {
            rest = after.trim_start();
            break;
        }
    }
    (!rest.is_empty()).then(|| (code.len(), name.len() - rest.len()))
}

/// Whether Robot reports a test under another name than its file has: it
/// resolves variables and escapes as the test runs (`Price ${1+1}` runs as
/// `Price 2`). It still selects the test by the name in the file, and never
/// resolves suite names.
pub(crate) fn resolved_by_robot(name: &str) -> bool {
    name.contains('\\')
        || ["${", "@{", "&{", "%{"]
            .iter()
            .any(|marker| name.contains(marker))
}

pub fn normalize(value: &str) -> String {
    value
        .case_fold()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relative_paths_show_the_root_name_and_keep_outside_paths() {
        let project = Project {
            root: PathBuf::from("/work/demo"),
            ..Default::default()
        };
        let relative = |path: &str| project.relative(Path::new(path)).to_path_buf();
        assert_eq!(relative("/work/demo/a/b.robot"), PathBuf::from("a/b.robot"));
        assert_eq!(relative("/work/demo"), PathBuf::from("demo"));
        assert_eq!(relative("/work/other.robot"), PathBuf::from("other.robot"));
        assert_eq!(
            relative("/elsewhere/x.robot"),
            PathBuf::from("/elsewhere/x.robot")
        );
    }
    fn parts(name: &str) -> Option<(&str, &str)> {
        split_code(name).map(|(end, start)| (&name[..end], &name[start..]))
    }
    #[test]
    fn codes_split_from_titles() {
        assert_eq!(
            parts("T01-TC01 Valid Login"),
            Some(("T01-TC01", "Valid Login"))
        );
        assert_eq!(parts("T01 Authentication"), Some(("T01", "Authentication")));
        assert_eq!(parts("TC-001: Checkout"), Some(("TC-001", "Checkout")));
        assert_eq!(
            parts("JIRA-1234 - Fix login"),
            Some(("JIRA-1234", "Fix login"))
        );
        assert_eq!(parts("REQ_12.3   Spaced"), Some(("REQ_12.3", "Spaced")));
        assert_eq!(parts("T02-TC03 - - x"), Some(("T02-TC03", "- x")));
    }
    #[test]
    fn ordinary_names_have_no_code() {
        for name in [
            "Valid Login",
            "OAuth2 login",
            "404 page",
            "T01-TC01",
            "T01-TC01 ",
            "T01- dangling",
            "ABC title",
            "Ünï01 title",
            "",
        ] {
            assert_eq!(split_code(name), None, "{name:?}");
        }
    }
}
