//! Provisional, console-derived progress for live feedback while Robot runs.
//!
//! Robot's verbose console frames every suite with `=` rules and ends each
//! test line with `| PASS |`, `| FAIL |` or `| SKIP |`. This tracker reads
//! those markers to animate the explorer during a run. It is deliberately
//! advisory: final statuses and counters always come from `output.xml`, which
//! replaces everything reported here when the run finishes.
use super::results::Status;

/// A test line observed on the console, in the suite that was open at the time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleTest {
    /// Long suite name as printed in the header; may be a truncated prefix.
    pub suite: Name,
    pub test: Name,
    pub status: Status,
}

/// Robot truncates names to the console width with a trailing `...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    Exact(String),
    Prefix(String),
}
impl Name {
    fn parse(text: &str) -> Self {
        // "Name :: documentation" — the documentation is never part of the name.
        let text = text.split(" :: ").next().unwrap_or(text).trim();
        // Robot pads the name to its console width; what follows the padding
        // on the same line is the test's own console output (`Log To Console`).
        // Names never hold two spaces in a row (two spaces separate cells).
        let text = text.split("  ").next().unwrap_or(text);
        match text.strip_suffix("...") {
            // A name with documentation can be cut inside its ` :: `
            // (`Name ::...`, `Name :...`, `Name ...`): what is left of the
            // separator is not part of the name. A shorter prefix still is.
            Some(prefix) => Self::Prefix(prefix.trim_end_matches([' ', ':']).to_owned()),
            None => Self::Exact(text.to_owned()),
        }
    }
    pub fn matches(&self, full: &str) -> bool {
        match self {
            Self::Exact(name) => name == full,
            Self::Prefix(prefix) => full.starts_with(prefix.as_str()),
        }
    }
}

#[derive(Debug, Default)]
pub struct ProgressTracker {
    suites: Vec<Name>,
    after_rule: bool,
    header: Option<Name>,
}

impl ProgressTracker {
    /// The innermost suite currently executing, if a header has been seen.
    pub fn current_suite(&self) -> Option<&Name> {
        self.suites.last()
    }

    /// Feed one console line; returns a test status when the line completes a test.
    pub fn feed(&mut self, line: &str) -> Option<ConsoleTest> {
        let line = line.trim_end();
        if is_rule(line, '=') {
            if let Some(header) = self.header.take() {
                self.suites.push(header);
            }
            self.after_rule = true;
            return None;
        }
        if is_rule(line, '-') {
            self.header = None;
            self.after_rule = true;
            return None;
        }
        let after_rule = std::mem::replace(&mut self.after_rule, false);
        if let Some((head, status)) = status_line(line) {
            let header = self.header.take();
            // A test that wrote to the console ends with its marker alone on
            // a line; its name opened the line after the last rule.
            let name = match header {
                Some(name) if head.is_empty() => name,
                _ => Name::parse(head),
            };
            // A suite closes with its own name; anything else is a test.
            if let Some(open) = self.suites.iter().rposition(|suite| same(suite, &name)) {
                self.suites.truncate(open);
                return None;
            }
            return Some(ConsoleTest {
                suite: self.suites.last()?.clone(),
                test: name,
                status,
            });
        }
        // A suite header is a plain line enclosed by `=` rules; a test's own
        // console lines after its name keep that name.
        if after_rule {
            self.header = (!line.is_empty()).then(|| Name::parse(line));
        }
        None
    }
}

fn is_rule(line: &str, ch: char) -> bool {
    line.len() >= 10 && line.chars().all(|c| c == ch)
}

fn status_line(line: &str) -> Option<(&str, Status)> {
    for (marker, status) in [
        ("| PASS |", Status::Pass),
        ("| FAIL |", Status::Fail),
        ("| SKIP |", Status::Skip),
    ] {
        if let Some(head) = line.strip_suffix(marker) {
            return Some((head.trim_end(), status));
        }
    }
    None
}

fn same(left: &Name, right: &Name) -> bool {
    match (left, right) {
        (Name::Exact(a), Name::Exact(b)) => a == b,
        (Name::Exact(full), prefix @ Name::Prefix(_))
        | (prefix @ Name::Prefix(_), Name::Exact(full)) => prefix.matches(full),
        (Name::Prefix(a), Name::Prefix(b)) => {
            a.starts_with(b.as_str()) || b.starts_with(a.as_str())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verbatim Robot Framework console output for an earlier examples/demo at --consolewidth 58.
    const DEMO: &str = "\
==========================================================
Demo :: RobotRun demonstration: inherited tags and suit...
==========================================================
Demo.Authentication :: Representative local tests; no e...
==========================================================
Valid Login :: A passing smoke test with stati... | PASS |
----------------------------------------------------------
Invalid Login :: A deliberate failure for the ... | FAIL |
denied != accepted
----------------------------------------------------------
Session Expired                                   | SKIP |
Demonstrates a skipped test
----------------------------------------------------------
Literal * Question ?                              | PASS |
----------------------------------------------------------
Demo.Authentication :: Representative local te... | FAIL |
4 tests, 2 passed, 1 failed, 1 skipped
==========================================================
Demo.Integration
==========================================================
Demo.Integration.System Manager
==========================================================
System Initialization :: Continuation lines ap... | PASS |
----------------------------------------------------------
Very Long Test Name That Robot Truncates In T... | PASS |
----------------------------------------------------------
Demo.Integration.System Manager                   | PASS |
3 tests, 3 passed, 0 failed
==========================================================
Demo.Integration                                  | PASS |
3 tests, 3 passed, 0 failed
==========================================================
Demo :: RobotRun demonstration: inherited tags... | FAIL |
7 tests, 5 passed, 1 failed, 1 skipped
==========================================================
Output:  /tmp/output.xml";

    #[test]
    fn demo_console_yields_tests_in_their_innermost_suite() {
        let mut tracker = ProgressTracker::default();
        let events: Vec<_> = DEMO.lines().filter_map(|l| tracker.feed(l)).collect();
        let summary: Vec<_> = events
            .iter()
            .map(|e| {
                let Name::Exact(suite) = &e.suite else {
                    panic!("suite names are not truncated here")
                };
                (suite.as_str(), e.test.clone(), e.status)
            })
            .collect();
        let exact = |s: &str| Name::Exact(s.into());
        assert_eq!(
            summary,
            vec![
                ("Demo.Authentication", exact("Valid Login"), Status::Pass),
                ("Demo.Authentication", exact("Invalid Login"), Status::Fail),
                (
                    "Demo.Authentication",
                    exact("Session Expired"),
                    Status::Skip
                ),
                (
                    "Demo.Authentication",
                    exact("Literal * Question ?"),
                    Status::Pass
                ),
                (
                    "Demo.Integration.System Manager",
                    exact("System Initialization"),
                    Status::Pass
                ),
                (
                    "Demo.Integration.System Manager",
                    Name::Prefix("Very Long Test Name That Robot Truncates In T".into()),
                    Status::Pass
                ),
            ]
        );
        assert!(tracker.current_suite().is_none(), "all suites closed");
    }

    #[test]
    fn current_suite_follows_headers_and_failure_messages_are_ignored() {
        let mut tracker = ProgressTracker::default();
        for line in DEMO.lines().take(8) {
            tracker.feed(line);
        }
        assert_eq!(
            tracker.current_suite(),
            Some(&Name::Exact("Demo.Authentication".into()))
        );
        // A failure message after a test line is never mistaken for a header.
        assert_eq!(tracker.feed("denied != accepted"), None);
        assert_eq!(
            tracker.current_suite(),
            Some(&Name::Exact("Demo.Authentication".into()))
        );
    }

    #[test]
    fn a_documented_name_cut_inside_its_separator_still_names_the_test() {
        // Verbatim Robot 7.5 lines for documented names of 62 to 66 characters.
        let name = "T01-TC64 Documented name of 64 chars xxxxxxxxxxxxxxxxxxxxxxxxxxx";
        for line in [
            "T01-TC64 Documented name of 64 chars xxxxxxxxxxxxxxxxxxxxxxxxxxx :: ... | PASS |",
            "T01-TC64 Documented name of 64 chars xxxxxxxxxxxxxxxxxxxxxxxxxxx ::... | PASS |",
            "T01-TC64 Documented name of 64 chars xxxxxxxxxxxxxxxxxxxxxxxxxxx :... | PASS |",
            "T01-TC64 Documented name of 64 chars xxxxxxxxxxxxxxxxxxxxxxxxxxx ... | PASS |",
            "T01-TC64 Documented name of 64 chars xxxxxxxxxxxxxxxxxxxxxxxxxx... | PASS |",
        ] {
            let mut tracker = ProgressTracker::default();
            for header in ["=".repeat(20).as_str(), "Root", &"=".repeat(20)] {
                tracker.feed(header);
            }
            let test = tracker.feed(line).unwrap().test;
            assert!(test.matches(name), "{line}: {test:?}");
        }
    }

    #[test]
    fn a_test_that_logs_to_the_console_ends_with_its_marker_alone() {
        let mut tracker = ProgressTracker::default();
        let rule = |c: char| c.to_string().repeat(30);
        for line in [
            rule('='),
            "Slow".into(),
            rule('='),
            "Slow.Slow".into(),
            rule('='),
        ] {
            assert_eq!(tracker.feed(&line), None);
        }
        // Robot pads the name, then the keyword's console text follows it.
        assert_eq!(tracker.feed("Two                     hello from two"), None);
        assert_eq!(tracker.feed("more output"), None);
        assert_eq!(
            tracker.feed("| PASS |"),
            Some(ConsoleTest {
                suite: Name::Exact("Slow.Slow".into()),
                test: Name::Exact("Two".into()),
                status: Status::Pass,
            })
        );
        assert_eq!(tracker.feed(&rule('-')), None);
        assert_eq!(
            tracker
                .feed("Three                   | FAIL |")
                .map(|t| t.test),
            Some(Name::Exact("Three".into()))
        );
    }

    #[test]
    fn truncated_names_match_by_prefix() {
        assert!(Name::parse("Very Long Na...").matches("Very Long Name Indeed"));
        assert!(!Name::parse("Valid Login").matches("Valid Login Twice"));
        assert!(Name::parse("Valid Login :: docs...").matches("Valid Login"));
    }
}
