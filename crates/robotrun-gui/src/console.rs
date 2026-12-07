//! Robot Framework's console as structured rows. The text is never changed;
//! the classification only decides how a line is drawn (a rule as a hairline,
//! a test's `| PASS |` as a pill at the row's end, `Log: /path` as a link).
//! Like the TUI, these colours annotate the console only: counts and statuses
//! always come from the session, never from matching these words.
use crate::view_model::Role;
use robotrun_core::session::RunState;
use std::collections::VecDeque;

/// How to draw one console line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row<'a> {
    /// `====` (heavy, between suites) or `----` (between tests).
    Rule {
        heavy: bool,
    },
    /// The suite name Robot prints between two `====` rules.
    Suite {
        name: &'a str,
        doc: &'a str,
    },
    /// A test's verdict line; `suite` marks a suite's closing verdict.
    Status {
        name: &'a str,
        doc: &'a str,
        role: Role,
        suite: bool,
    },
    /// `4 tests, 2 passed, 1 failed, 1 skipped`.
    Statistics(Statistics),
    /// `Output:  /path/output.xml` and friends.
    Artifact {
        label: &'a str,
        path: &'a str,
    },
    /// The unfinished line of the test running now: its name, then one
    /// marker per finished keyword (`.` passed, `F` failed).
    Running {
        name: &'a str,
        markers: &'a str,
    },
    /// A failed or skipped test's message, below its verdict line.
    Message {
        text: &'a str,
        role: Role,
    },
    Stderr(&'a str),
    Text(&'a str),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Statistics {
    pub tests: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
}

/// A line of the console: complete lines, then the stream's unfinished one.
pub struct Console<'a> {
    logs: &'a VecDeque<(bool, String)>,
    pending: Option<(bool, &'a str)>,
}

impl<'a> Console<'a> {
    pub fn new(run: &'a RunState) -> Self {
        Self::from_parts(&run.logs, run.pending.as_ref())
    }

    pub fn from_parts(
        logs: &'a VecDeque<(bool, String)>,
        pending: Option<&'a (bool, String)>,
    ) -> Self {
        Self {
            logs,
            pending: pending.map(|(e, l)| (*e, l.as_str())),
        }
    }

    pub fn len(&self) -> usize {
        self.logs.len() + usize::from(self.pending.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `(stderr, text)` of line `ix`.
    pub fn line(&self, ix: usize) -> Option<(bool, &'a str)> {
        match self.logs.get(ix) {
            Some((stderr, text)) => Some((*stderr, text.as_str())),
            None if ix == self.logs.len() => self.pending,
            None => None,
        }
    }

    /// Whether `ix` is the unfinished last line.
    pub fn is_pending(&self, ix: usize) -> bool {
        ix == self.logs.len() && self.pending.is_some()
    }

    /// The full text of every line, for copying.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for ix in 0..self.len() {
            if let Some((_, line)) = self.line(ix) {
                out.push_str(line);
                out.push('\n');
            }
        }
        out
    }

    /// Classify line `ix`, looking at its neighbours where Robot's layout
    /// needs them (a suite header follows a `====` rule; a suite verdict is
    /// followed by its statistics; a message follows a failed test).
    pub fn row(&self, ix: usize) -> Option<Row<'a>> {
        let (stderr, line) = self.line(ix)?;
        if stderr {
            return Some(Row::Stderr(line));
        }
        let trimmed = line.trim_end();
        // Robot's only unfinished stdout line is the running test's name,
        // with no markers until its first keyword ends.
        if self.is_pending(ix) && !trimmed.is_empty() {
            let (name, markers) = running(trimmed).unwrap_or((split_doc(trimmed).0, ""));
            return Some(Row::Running { name, markers });
        }
        if is_rule(trimmed) {
            return Some(Row::Rule {
                heavy: trimmed.starts_with('='),
            });
        }
        if let Some(statistics) = statistics(trimmed) {
            return Some(Row::Statistics(statistics));
        }
        if let Some((label, path)) = artifact(trimmed) {
            return Some(Row::Artifact { label, path });
        }
        if let Some((rest, role)) = status_marker(trimmed) {
            let (name, doc) = split_doc(rest.trim_end());
            let suite = self
                .line(ix + 1)
                .is_some_and(|(e, next)| !e && statistics(next.trim_end()).is_some());
            return Some(Row::Status {
                name,
                doc,
                role,
                suite,
            });
        }
        let previous = ix.checked_sub(1).and_then(|p| self.line(p));
        if previous.is_some_and(|(e, prev)| !e && prev.trim_end().starts_with("====="))
            && !trimmed.is_empty()
        {
            let (name, doc) = split_doc(trimmed);
            return Some(Row::Suite { name, doc });
        }
        if let Some(role) = self.message_of(ix) {
            return Some(Row::Message { text: line, role });
        }
        Some(Row::Text(line))
    }

    /// The verdict a message belongs to, when the plain lines above `ix`
    /// lead back to a failed or skipped test's verdict line.
    fn message_of(&self, ix: usize) -> Option<Role> {
        // Robot prints a message right below the verdict; give up after a
        // screenful so a long log stays cheap to classify.
        for back in (ix.saturating_sub(40)..ix).rev() {
            let (stderr, line) = self.line(back)?;
            if stderr {
                continue;
            }
            let trimmed = line.trim_end();
            if let Some((_, role)) = status_marker(trimmed) {
                return matches!(role, Role::Fail | Role::Skip).then_some(role);
            }
            if is_rule(trimmed) || statistics(trimmed).is_some() {
                return None;
            }
        }
        None
    }
}

/// `====` / `----` frames at least ten wide.
pub fn is_rule(line: &str) -> bool {
    line.len() >= 10 && (line.bytes().all(|b| b == b'=') || line.bytes().all(|b| b == b'-'))
}

/// The text before a trailing `| PASS |`, `| FAIL |` or `| SKIP |`.
fn status_marker(line: &str) -> Option<(&str, Role)> {
    [
        ("| PASS |", Role::Pass),
        ("| FAIL |", Role::Fail),
        ("| SKIP |", Role::Skip),
    ]
    .into_iter()
    .find_map(|(marker, role)| line.strip_suffix(marker).map(|rest| (rest, role)))
}

/// Robot's `Name :: Documentation` (the doc may be cut with `...`).
fn split_doc(text: &str) -> (&str, &str) {
    match text.split_once(" :: ") {
        Some((name, doc)) => (name.trim_end(), doc.trim()),
        None => (text.trim_end(), ""),
    }
}

/// `N tests, a passed, b failed[, c skipped]`.
pub fn statistics(line: &str) -> Option<Statistics> {
    let mut stats = Statistics::default();
    let mut parts = line.split(", ");
    let (count, unit) = parts.next()?.split_once(' ')?;
    if !matches!(unit, "test" | "tests") {
        return None;
    }
    stats.tests = count.parse().ok()?;
    let mut saw_passed = false;
    let mut saw_failed = false;
    for part in parts {
        let (count, word) = part.split_once(' ')?;
        let count = count.parse().ok()?;
        match word {
            "passed" => (stats.passed, saw_passed) = (count, true),
            "failed" => (stats.failed, saw_failed) = (count, true),
            "skipped" => stats.skipped = count,
            _ => return None,
        }
    }
    (saw_passed && saw_failed).then_some(stats)
}

/// Robot's closing `Output:  /path/output.xml` lines.
fn artifact(line: &str) -> Option<(&str, &str)> {
    ["Output:", "Log:", "Report:", "XUnit:", "Debug:"]
        .into_iter()
        .find_map(|label| {
            let rest = line.strip_prefix(label)?;
            let path = rest.trim_start();
            (rest.len() > path.len() && !path.is_empty()).then_some((label, path))
        })
}

/// `Name<padding>..F.`: the running test's name and its keyword markers.
fn running(line: &str) -> Option<(&str, &str)> {
    let gap = line.rfind("  ")?;
    let markers = line[gap..].trim_start();
    let name = line[..gap].trim_end();
    (!name.is_empty() && !markers.is_empty() && markers.bytes().all(|b| matches!(b, b'.' | b'F')))
        .then(|| (split_doc(name).0, markers))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAVY: &str =
        "==============================================================================";
    const LIGHT: &str =
        "------------------------------------------------------------------------------";

    struct Lines {
        logs: VecDeque<(bool, String)>,
        pending: Option<(bool, String)>,
    }

    impl Lines {
        fn console(&self) -> Console<'_> {
            Console::from_parts(&self.logs, self.pending.as_ref())
        }
    }

    fn console(lines: &[&str], pending: Option<&str>) -> Lines {
        Lines {
            logs: lines.iter().map(|line| (false, line.to_string())).collect(),
            pending: pending.map(|line| (false, line.to_string())),
        }
    }

    #[test]
    fn robots_layout_becomes_structured_rows() {
        let run = console(
            &[
                HEAVY,
                "Demo :: Shows the console",
                HEAVY,
                "Passes                                                        | PASS |",
                LIGHT,
                "Fails :: with a doc                                           | FAIL |",
                "boom",
                "  second line",
                LIGHT,
                "Demo :: Shows the console                                     | FAIL |",
                "2 tests, 1 passed, 1 failed",
                HEAVY,
                "Output:  /tmp/out/output.xml",
                "Log:     /tmp/out/log.html",
            ],
            None,
        );
        let console = run.console();
        let rows: Vec<_> = (0..console.len())
            .map(|ix| console.row(ix).unwrap())
            .collect();
        assert_eq!(rows[0], Row::Rule { heavy: true });
        assert_eq!(
            rows[1],
            Row::Suite {
                name: "Demo",
                doc: "Shows the console"
            }
        );
        assert_eq!(
            rows[3],
            Row::Status {
                name: "Passes",
                doc: "",
                role: Role::Pass,
                suite: false
            }
        );
        assert_eq!(rows[4], Row::Rule { heavy: false });
        assert!(matches!(
            rows[5],
            Row::Status {
                name: "Fails",
                doc: "with a doc",
                role: Role::Fail,
                suite: false
            }
        ));
        let message = |text| Row::Message {
            text,
            role: Role::Fail,
        };
        assert_eq!(rows[6], message("boom"));
        assert_eq!(rows[7], message("  second line"));
        assert!(matches!(
            rows[9],
            Row::Status {
                name: "Demo",
                role: Role::Fail,
                suite: true,
                ..
            }
        ));
        assert_eq!(
            rows[10],
            Row::Statistics(Statistics {
                tests: 2,
                passed: 1,
                failed: 1,
                skipped: 0
            })
        );
        assert_eq!(
            rows[13],
            Row::Artifact {
                label: "Log:",
                path: "/tmp/out/log.html"
            }
        );
    }

    #[test]
    fn the_unfinished_line_is_the_running_test_with_its_markers() {
        let run = console(
            &[HEAVY, "Demo", HEAVY],
            Some("Slow test :: doc         ..F."),
        );
        let console = run.console();
        assert_eq!(console.len(), 4);
        assert!(console.is_pending(3));
        assert_eq!(
            console.row(3),
            Some(Row::Running {
                name: "Slow test",
                markers: "..F."
            })
        );
        // Before its first keyword ends, the name alone (not a suite header,
        // though it follows a `====` rule).
        let run = self::console(&[HEAVY, "Demo", HEAVY], Some("Slow test :: doc        "));
        let console = run.console();
        assert_eq!(
            console.row(3),
            Some(Row::Running {
                name: "Slow test",
                markers: ""
            })
        );
    }

    #[test]
    fn statistics_need_passed_and_failed_counts() {
        assert_eq!(
            statistics("1 test, 0 passed, 0 failed, 1 skipped"),
            Some(Statistics {
                tests: 1,
                passed: 0,
                failed: 0,
                skipped: 1
            })
        );
        assert_eq!(statistics("3 tests, 3 passed"), None);
        assert_eq!(statistics("2 apples, 1 passed, 1 failed"), None);
        assert!(!is_rule("====="));
        assert!(is_rule("----------"));
        assert_eq!(artifact("Log:"), None);
        assert_eq!(artifact("Logging: on"), None);
    }

    #[test]
    fn stderr_and_text_after_a_pass_are_not_failure_messages() {
        let mut run = console(
            &[
                "Ok                                       | PASS |",
                "note",
                "Later                                    | SKIP |",
                "Not ready yet",
            ],
            None,
        );
        run.logs.push_back((true, "[ WARN ] careful".into()));
        let console = run.console();
        assert_eq!(console.row(1), Some(Row::Text("note")));
        assert_eq!(
            console.row(3),
            Some(Row::Message {
                text: "Not ready yet",
                role: Role::Skip
            })
        );
        assert_eq!(console.row(4), Some(Row::Stderr("[ WARN ] careful")));
        assert!(console.text().ends_with("careful\n"));
    }
}
