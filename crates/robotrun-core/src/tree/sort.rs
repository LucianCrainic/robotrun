//! The explorer's order: how directories and suite files are sorted at every
//! level of the tree (ADR 0003 D1). Tests keep their source order, which is
//! Robot's execution order.
//!
//! One comparator serves every strategy, so a new strategy is a `SortBy`
//! variant and one arm of `compare_by`.
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, str::FromStr, time::SystemTime};

/// What entries are compared by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SortBy {
    /// Digit runs compare by value: `T2` before `T10`.
    Natural,
    /// By character code, as earlier versions sorted: `T10` before `T2`,
    /// uppercase before lowercase.
    #[default]
    Lexical,
    /// By modification time: a suite file's own, a directory's newest suite's.
    Modified,
}

impl SortBy {
    /// Accepted spellings (TOML, the GUI), in declaration order.
    pub const VARIANTS: &'static [&'static str] = &["natural", "lexical", "modified"];
    const ALL: [Self; 3] = [Self::Natural, Self::Lexical, Self::Modified];

    pub fn name(self) -> &'static str {
        Self::VARIANTS[Self::ALL.iter().position(|&by| by == self).unwrap_or(0)]
    }
}

impl FromStr for SortBy {
    type Err = anyhow::Error;
    fn from_str(value: &str) -> anyhow::Result<Self> {
        (Self::VARIANTS.iter().position(|name| *name == value))
            .map(|index| Self::ALL[index])
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Invalid sort '{value}'; expected one of: {}",
                    Self::VARIANTS.join(", ")
                )
            })
    }
}

/// How the explorer orders directories and suite files. The default is the
/// order of every earlier version: by character code, ascending, directories
/// first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TreeSort {
    pub by: SortBy,
    pub descending: bool,
    /// Directories before suite files, whatever `by` and `descending` say.
    pub directories_first: bool,
}

impl Default for TreeSort {
    fn default() -> Self {
        Self {
            by: SortBy::Lexical,
            descending: false,
            directories_first: true,
        }
    }
}

/// One sibling in the tree, as the comparator sees it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Entry<'a> {
    /// The directory's or the suite file's name (not Robot's suite name).
    pub name: &'a str,
    pub directory: bool,
    /// A suite file's mtime; a directory's newest suite's.
    pub modified: Option<SystemTime>,
}

impl TreeSort {
    /// The order of two siblings. Total: entries that compare equal under the
    /// strategy fall back to the name, then to the kind.
    pub(crate) fn compare(&self, a: &Entry<'_>, b: &Entry<'_>) -> Ordering {
        if self.directories_first && a.directory != b.directory {
            return b.directory.cmp(&a.directory);
        }
        let order = compare_by(self.by, a, b);
        let order = if self.descending {
            order.reverse()
        } else {
            order
        };
        // A directory `x/` and a file `x` keep one order whatever the direction.
        order.then_with(|| b.directory.cmp(&a.directory))
    }
}

fn compare_by(by: SortBy, a: &Entry<'_>, b: &Entry<'_>) -> Ordering {
    match by {
        SortBy::Lexical => a.name.cmp(b.name),
        SortBy::Natural => natural_cmp(a.name, b.name),
        // Unknown times sort as the oldest; equal times by name.
        SortBy::Modified => (a.modified.cmp(&b.modified)).then_with(|| natural_cmp(a.name, b.name)),
    }
}

/// Natural order: `T1 < T2 < T10 < T20 < T123`. Names split into runs of
/// ASCII digits and of everything else; digit runs compare by value (leading
/// zeros only break ties, fewer first), other runs case-insensitively. Names
/// equal that way compare by character code, so the order is total and
/// `natural_cmp(a, b) == Equal` only when `a == b`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut left, mut right) = (a, b);
    loop {
        match (left.is_empty(), right.is_empty()) {
            (true, true) => return a.cmp(b),
            (true, false) => return Ordering::Less,
            (false, true) => return Ordering::Greater,
            _ => {}
        }
        let (l_digits, r_digits) = (starts_with_digit(left), starts_with_digit(right));
        let (l_run, l_rest) = split_run(left, l_digits);
        let (r_run, r_rest) = split_run(right, r_digits);
        let order = match (l_digits, r_digits) {
            (true, true) => compare_numbers(l_run, r_run),
            // A number sorts before text, as in most file managers.
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => compare_text(l_run, r_run),
        };
        if order != Ordering::Equal {
            return order;
        }
        (left, right) = (l_rest, r_rest);
    }
}

fn starts_with_digit(text: &str) -> bool {
    text.as_bytes().first().is_some_and(u8::is_ascii_digit)
}

/// The leading run of digits (or of non-digits) and the rest.
fn split_run(text: &str, digits: bool) -> (&str, &str) {
    let end = text
        .find(|c: char| c.is_ascii_digit() != digits)
        .unwrap_or(text.len());
    text.split_at(end)
}

/// Two runs of ASCII digits by value, without overflow: strip leading zeros,
/// then the longer is larger, then digit by digit; equal values with more
/// leading zeros come later.
fn compare_numbers(a: &str, b: &str) -> Ordering {
    let (a_value, b_value) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    (a_value.len().cmp(&b_value.len()))
        .then_with(|| a_value.cmp(b_value))
        .then_with(|| a.len().cmp(&b.len()))
}

fn compare_text(a: &str, b: &str) -> Ordering {
    let fold = |text: &str| {
        text.chars()
            .flat_map(char::to_lowercase)
            .collect::<Vec<_>>()
    };
    fold(a).cmp(&fold(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn sorted(names: &[&str], cmp: impl Fn(&str, &str) -> Ordering) -> Vec<String> {
        let mut names: Vec<String> = names.iter().map(|s| s.to_string()).collect();
        names.sort_by(|a, b| cmp(a, b));
        names
    }

    #[test]
    fn natural_order_compares_digit_runs_by_value() {
        let names = ["T123", "T20", "T2", "T10", "T1"];
        assert_eq!(
            sorted(&names, natural_cmp),
            ["T1", "T2", "T10", "T20", "T123"]
        );
        assert_eq!(
            sorted(&names, |a, b| a.cmp(b)),
            ["T1", "T10", "T123", "T2", "T20"],
            "lexical order, as the request shows it"
        );
    }

    #[test]
    fn natural_order_handles_case_zeros_huge_numbers_and_unicode() {
        assert_eq!(
            sorted(&["b", "B", "a", "A"], natural_cmp),
            ["A", "a", "B", "b"],
            "case-insensitive, ties by character code"
        );
        assert_eq!(
            sorted(&["file01", "file1", "file001", "file2"], natural_cmp),
            ["file1", "file01", "file001", "file2"]
        );
        let huge = "x99999999999999999999999999999999999999";
        assert_eq!(natural_cmp(huge, "x100"), Ordering::Greater, "no overflow");
        assert_eq!(
            sorted(&["v1.10.2", "v1.2.10", "v1.2.9"], natural_cmp),
            ["v1.2.9", "v1.2.10", "v1.10.2"]
        );
        assert_eq!(
            sorted(&["Ärger 2", "ärger 10", "Zeta"], natural_cmp),
            ["Zeta", "Ärger 2", "ärger 10"],
            "non-ASCII letters fold too and sort after ASCII"
        );
        assert_eq!(
            sorted(&["10 b", "a", "2 a", ""], natural_cmp),
            ["", "2 a", "10 b", "a"],
            "numbers before text, the empty name first"
        );
        for (a, b) in [("T1", "T01"), ("a", "A"), ("x", "x")] {
            assert_eq!(natural_cmp(a, b) == Ordering::Equal, a == b, "{a} {b}");
            assert_eq!(natural_cmp(a, b), natural_cmp(b, a).reverse());
        }
    }

    fn dir(name: &str) -> Entry<'_> {
        Entry {
            name,
            directory: true,
            modified: None,
        }
    }
    fn file(name: &str, secs: u64) -> Entry<'_> {
        Entry {
            name,
            directory: false,
            modified: Some(UNIX_EPOCH + Duration::from_secs(secs)),
        }
    }
    fn order(sort: TreeSort, entries: &[Entry<'_>]) -> Vec<String> {
        let mut entries = entries.to_vec();
        entries.sort_by(|a, b| sort.compare(a, b));
        let label = |e: &Entry<'_>| format!("{}{}", e.name, if e.directory { "/" } else { "" });
        entries.iter().map(label).collect()
    }

    #[test]
    fn directories_first_holds_in_both_directions() {
        let entries = [
            file("T2.robot", 1),
            dir("b"),
            file("T10.robot", 2),
            dir("a10"),
            dir("a9"),
        ];
        let natural = TreeSort {
            by: SortBy::Natural,
            ..TreeSort::default()
        };
        assert_eq!(
            order(natural, &entries),
            ["a9/", "a10/", "b/", "T2.robot", "T10.robot"]
        );
        let descending = TreeSort {
            descending: true,
            ..natural
        };
        assert_eq!(
            order(descending, &entries),
            ["b/", "a10/", "a9/", "T10.robot", "T2.robot"]
        );
        let mixed = TreeSort {
            directories_first: false,
            ..natural
        };
        assert_eq!(
            order(mixed, &entries),
            ["a9/", "a10/", "b/", "T2.robot", "T10.robot"]
        );
        let mixed_lexical = TreeSort {
            by: SortBy::Lexical,
            directories_first: false,
            ..TreeSort::default()
        };
        assert_eq!(
            order(mixed_lexical, &entries),
            ["T10.robot", "T2.robot", "a10/", "a9/", "b/"],
            "uppercase before lowercase, as before"
        );
    }

    #[test]
    fn modified_order_uses_times_then_names() {
        let entries = [
            file("new.robot", 30),
            file("old.robot", 10),
            file("b.robot", 20),
            file("a.robot", 20),
        ];
        let modified = TreeSort {
            by: SortBy::Modified,
            ..TreeSort::default()
        };
        assert_eq!(
            order(modified, &entries),
            ["old.robot", "a.robot", "b.robot", "new.robot"]
        );
        let newest_first = TreeSort {
            descending: true,
            ..modified
        };
        assert_eq!(
            order(newest_first, &entries),
            ["new.robot", "b.robot", "a.robot", "old.robot"]
        );
        let unknown = [dir("d"), file("f.robot", 5)];
        let mixed = TreeSort {
            directories_first: false,
            ..modified
        };
        assert_eq!(
            order(mixed, &unknown),
            ["d/", "f.robot"],
            "no time sorts as oldest"
        );
    }

    #[test]
    fn sort_names_round_trip_and_bad_ones_are_named() {
        for name in SortBy::VARIANTS {
            assert_eq!(name.parse::<SortBy>().unwrap().name(), *name);
        }
        let error = "size".parse::<SortBy>().unwrap_err().to_string();
        assert!(error.contains("natural, lexical, modified"), "{error}");
        assert_eq!(
            TreeSort::default(),
            TreeSort {
                by: SortBy::Lexical,
                descending: false,
                directories_first: true
            }
        );
    }
}
