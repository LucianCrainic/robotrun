//! Robot Framework's tag patterns (`--include`, `--exclude`), evaluated
//! statically by the planner (ADR 0003 D2): RobotRun resolves the tests a run
//! includes itself, so the reviewed plan names exactly the tests that run.
//!
//! The rules are Robot's (`robot.model.tags.TagPattern`): a pattern holding
//! `NOT` is `must NOT a NOT b…` (an empty `must` matches every test), else one
//! holding `OR` matches when any part does, else one holding `AND` (or `&`)
//! when every part does, else it is one tag pattern. Tags and patterns compare
//! case-insensitively, ignoring spaces and underscores; `*` matches any
//! characters and `?` one.
use anyhow::{Result, bail};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TagPattern {
    /// Normalized glob.
    Single(String),
    And(Vec<TagPattern>),
    Or(Vec<TagPattern>),
    Not {
        /// `None`: the pattern started with `NOT`.
        must: Option<Box<TagPattern>>,
        not: Vec<TagPattern>,
    },
}

impl TagPattern {
    pub fn parse(pattern: &str) -> Result<Self> {
        if pattern.trim().is_empty() {
            bail!("A tag pattern must not be empty");
        }
        if pattern.contains(['\0', '\r', '\n']) {
            bail!("A tag pattern cannot contain control characters: {pattern:?}");
        }
        Ok(Self::build(&pattern.replace(' ', "")))
    }

    fn build(pattern: &str) -> Self {
        if pattern.contains("NOT") {
            let mut parts = pattern.split("NOT");
            let must = parts.next().unwrap_or_default();
            return Self::Not {
                must: (!must.is_empty()).then(|| Box::new(Self::build(must))),
                not: parts
                    .filter(|part| !part.is_empty())
                    .map(Self::build)
                    .collect(),
            };
        }
        if pattern.contains("OR") {
            return Self::Or(pattern.split("OR").map(Self::build).collect());
        }
        if pattern.contains("AND") || pattern.contains('&') {
            let pattern = pattern.replace('&', "AND");
            return Self::And(pattern.split("AND").map(Self::build).collect());
        }
        Self::Single(normalize(pattern))
    }

    /// Whether a test with these tags matches.
    pub fn matches(&self, tags: &[String]) -> bool {
        match self {
            Self::Single(glob) => tags.iter().any(|tag| glob_match(glob, &normalize(tag))),
            Self::And(parts) => parts.iter().all(|part| part.matches(tags)),
            Self::Or(parts) => parts.iter().any(|part| part.matches(tags)),
            Self::Not { must, not } => {
                must.as_ref().is_none_or(|must| must.matches(tags))
                    && !not.iter().any(|part| part.matches(tags))
            }
        }
    }
}

/// `--include` and `--exclude` together: a test runs when it matches an
/// include pattern (or there are none) and no exclude pattern.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagSelection {
    include: Vec<TagPattern>,
    exclude: Vec<TagPattern>,
}

impl TagSelection {
    pub fn new(include: &[String], exclude: &[String]) -> Result<Self> {
        let parse = |patterns: &[String]| -> Result<Vec<_>> {
            patterns.iter().map(|p| TagPattern::parse(p)).collect()
        };
        Ok(Self {
            include: parse(include)?,
            exclude: parse(exclude)?,
        })
    }
    pub fn is_empty(&self) -> bool {
        self.include.is_empty() && self.exclude.is_empty()
    }
    pub fn allows(&self, tags: &[String]) -> bool {
        (self.include.is_empty() || self.include.iter().any(|p| p.matches(tags)))
            && !self.exclude.iter().any(|p| p.matches(tags))
    }
}

/// Lowercase, without spaces and underscores, as Robot compares tags.
fn normalize(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// `*` and `?` globbing over characters, iteratively (no backtracking blowup).
fn glob_match(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }
    fn matches(pattern: &str, list: &[&str]) -> bool {
        TagPattern::parse(pattern).unwrap().matches(&tags(list))
    }

    #[test]
    fn single_patterns_ignore_case_spaces_and_underscores_and_glob() {
        assert!(matches("smoke", &["Smoke"]));
        assert!(matches("Owner John", &["owner_john"]));
        assert!(matches("req-*", &["REQ-42"]));
        assert!(matches("t?", &["t1"]));
        assert!(!matches("t?", &["t12"]));
        assert!(matches("*", &["anything"]));
        assert!(!matches("*", &[]), "no tags: nothing matches");
        assert!(matches("a*b*c", &["axxbyyc"]));
        assert!(!matches("a*b*c", &["axxbyy"]));
    }

    #[test]
    fn operators_follow_robots_precedence() {
        assert!(matches("aANDb", &["a", "b"]));
        assert!(!matches("aANDb", &["a"]));
        assert!(matches("a&b", &["b", "a"]));
        assert!(matches("aORb", &["b"]));
        // OR binds looser than AND: a OR (b AND c).
        assert!(matches("aORbANDc", &["a"]));
        assert!(matches("aORbANDc", &["b", "c"]));
        assert!(!matches("aORbANDc", &["b"]));
        // NOT is loosest: (a OR b) NOT c.
        assert!(matches("aORbNOTc", &["b"]));
        assert!(!matches("aORbNOTc", &["b", "c"]));
        assert!(matches("aNOTbNOTc", &["a"]));
        assert!(!matches("aNOTbNOTc", &["a", "c"]));
        // A leading NOT matches every test without the tag.
        assert!(matches("NOTwip", &[]));
        assert!(!matches("NOT wip", &["WIP"]));
        assert!(TagPattern::parse("  ").is_err());
    }

    #[test]
    fn a_selection_includes_any_and_excludes_every_match() {
        let selection = TagSelection::new(&tags(&["smoke", "api"]), &tags(&["slow"])).unwrap();
        assert!(selection.allows(&tags(&["smoke"])));
        assert!(selection.allows(&tags(&["api", "fast"])));
        assert!(!selection.allows(&tags(&["api", "slow"])));
        assert!(!selection.allows(&tags(&["ui"])));
        let exclude_only = TagSelection::new(&[], &tags(&["wip"])).unwrap();
        assert!(exclude_only.allows(&[]));
        assert!(!exclude_only.allows(&tags(&["wip"])));
        assert!(TagSelection::new(&[], &[]).unwrap().is_empty());
    }
}
