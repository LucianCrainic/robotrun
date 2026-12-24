//! Which tests Robot Framework itself finds in a file.
//!
//! The browsing parser is lenient. A run may leave out Robot's `--test`
//! selectors only when Robot finds exactly the tests discovery found, so this
//! follows Robot 7's own tokenizer and gives up on anything it does not cover.
use super::parser::ParsedFile;

/// Whether Robot finds exactly the tests in `parsed`, at the same lines.
pub(crate) fn finds_exactly(parsed: &ParsedFile, source: &str) -> bool {
    test_rows(source).is_some_and(|rows| {
        rows.len() == parsed.tests.len()
            && rows
                .iter()
                .zip(&parsed.tests)
                .all(|((line, name), test)| *line == test.start_line && *name == test.name)
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    /// Before the first header, where `Language:` rows count.
    Implicit,
    /// Tests or tasks; `named` once the first of them has started.
    Tests {
        named: bool,
    },
    Other,
}

/// The line and name of every test Robot reads, or `None` when unsure.
fn test_rows(source: &str) -> Option<Vec<(usize, &str)>> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    if has_other_line_breaks(source) {
        return None;
    }
    let mut rows = Vec::new();
    let mut section = Section::Implicit;
    for (index, line) in source.lines().enumerate() {
        let (first, lead) = leading_cells(line);
        // Empty rows, comments and continuations never start a statement.
        if lead.is_empty() || lead.starts_with('#') || lead == "..." {
            continue;
        }
        if first.starts_with('*') {
            section = section_of(first)?;
            continue;
        }
        match &mut section {
            Section::Implicit if is_language(line) => return None,
            // An indented row directly below the header is a nameless test.
            Section::Tests { named: false } if first.is_empty() => return None,
            Section::Tests { named } if !first.is_empty() => {
                *named = true;
                rows.push((index + 1, first));
            }
            _ => {}
        }
    }
    Some(rows)
}

/// Python's `str.splitlines` breaks lines at more than `\n` and `\r\n`; its
/// `\s` also covers U+001F, unlike `char::is_whitespace`.
fn has_other_line_breaks(source: &str) -> bool {
    source.contains([
        '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{1f}', '\u{85}', '\u{2028}', '\u{2029}',
    ]) || source
        .match_indices('\r')
        .any(|(at, _)| !source[at + 1..].starts_with('\n'))
}

/// A row may switch on a language, whose section names this does not know.
fn is_language(row: &str) -> bool {
    row.trim_start_matches(|c: char| c == '|' || c.is_whitespace())
        .get(..8)
        .is_some_and(|start| start.eq_ignore_ascii_case("language"))
        && row.contains(':')
}

/// A section header's name as Robot compares it: `***TestCases***` is not
/// `*** Test Cases ***`.
pub(crate) fn header_name(header: &str) -> String {
    single_spaced(header)
        .trim_matches(['*', ' '])
        .to_ascii_lowercase()
}

/// `text` with one space for every run of whitespace.
pub(crate) fn single_spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `None` for a header that is not an English one: it may be a translation.
fn section_of(header: &str) -> Option<Section> {
    match header_name(header).as_str() {
        "test cases" | "test case" | "tasks" | "task" => Some(Section::Tests { named: false }),
        "settings" | "setting" | "variables" | "variable" | "keywords" | "keyword" | "comments"
        | "comment" => Some(Section::Other),
        _ => None,
    }
}

/// A row's first cell, and its first cell that is not empty.
fn leading_cells(line: &str) -> (&str, &str) {
    let line = line.trim_end();
    if opens_pipe(line) {
        let mut rest = line[1..].trim_start();
        let first = pipe_cell(rest);
        while opens_pipe(rest) {
            rest = rest[1..].trim_start();
        }
        return (first, pipe_cell(rest));
    }
    let first = space_cell(line);
    if first.is_empty() {
        (first, space_cell(line.trim_start()))
    } else {
        // Only a first cell can keep a single leading space.
        (first, first.trim_start())
    }
}

/// Whether `text` starts with a `|` standing on its own.
fn opens_pipe(text: &str) -> bool {
    text.strip_prefix('|')
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// The text before the next ` | ` separator.
fn pipe_cell(text: &str) -> &str {
    if opens_pipe(text) {
        return "";
    }
    text.match_indices('|')
        .find(|(at, _)| text[..*at].ends_with(char::is_whitespace) && opens_pipe(&text[*at..]))
        .map_or(text, |(at, _)| text[..at].trim_end())
}

/// The text before the next tab or run of two or more whitespace characters.
fn space_cell(text: &str) -> &str {
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let wide = c.is_whitespace() && chars.peek().is_some_and(|(_, next)| next.is_whitespace());
        if c == '\t' || wide {
            return &text[..at];
        }
    }
    text
}

/// Whether a file may switch Robot to another language. Robot keeps one set of
/// languages for all files, so this concerns the files read after it as well.
pub(crate) fn sets_language(source: &str) -> bool {
    source
        .strip_prefix('\u{feff}')
        .unwrap_or(source)
        .lines()
        .take_while(|line| !line.starts_with('*'))
        .any(is_language)
}

#[cfg(test)]
mod tests {
    use super::super::parser::parse;
    use std::path::Path;

    fn exact(source: &str) -> bool {
        parse(Path::new("suite.robot"), source).exact
    }

    #[test]
    fn ordinary_files_are_exact() {
        for source in [
            "*** Test Cases ***\nOne\n    Log    x\nTwo\n    Log    y\n",
            "\u{feff}*** Settings ***\r\nName    X\r\n\r\n*** Tasks ***\r\nOne\r\n\tLog\tx\r\n",
            "# note\n*** Test Cases ***\n\n# note\nOne    Log    x\n...    y\n    # note\n",
            "*** Test Cases ***    VALUE\nOne    [Tags]    x\n...    y\n    Log    x\nTwo    z\n",
            "| *** Test Cases *** |\n| One | Log | x |\n|     | Log | y |\n| Two |\n",
            "*** Test Cases ***\nOne\n    Log\u{a0}\u{a0}x\n*** Keywords ***\nKey\n    Log    x\n",
            "*** Test Cases ***\nOne\u{a0}\u{a0}Log\n    Log    x\n",
            // Robot reads this header as a test, and so does discovery.
            "*** Test Cases ***\nOne\n    Log    x\n *** Settings ***\nTwo\n    Log    x\n",
            "*** Comments ***\nLanguage: fi\n*** Test Cases ***\nOne\n    Log    x\n",
        ] {
            assert!(exact(source), "{source:?}");
        }
    }

    #[test]
    fn files_robot_may_read_differently_are_not_exact() {
        for source in [
            // A translated header holds tests only Robot sees.
            "Language: fi\n*** Test Cases ***\nOne\n    Log    x\n*** Testit ***\nTwo\n    Log    x\n",
            "| Language: fi |\n*** Test Cases ***\nOne\n    Log    x\n",
            "*** Test Cases ***\nOne\n    Log    x\n*** Unknown ***\nTwo\n    Log    x\n",
            // Line breaks to Robot only.
            "*** Test Cases ***\nOne\n    Log    x\u{2028}Two\n    Log    x\n",
            "*** Test Cases ***\nOne\n    Log    x\rTwo\n    Log    x\n",
            // A test without a name.
            "*** Test Cases ***\n    Log    x\nOne\n    Log    x\n",
        ] {
            assert!(!exact(source), "{source:?}");
        }
    }
}
