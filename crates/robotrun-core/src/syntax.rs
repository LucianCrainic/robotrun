//! A small, style-free tokenizer for Robot Framework's plain-text format (ADR 0002 D7).
//!
//! [`tokenize`] works one line at a time. Everything it needs to know about the lines
//! before it (the current section, an open `...` continuation, a templated test) is
//! carried in a [`LineState`], so a renderer can tokenize only the visible lines given
//! the state at the first one. For a test's source snippet, start with
//! `LineState::in_section(Section::TestCases)`.
//!
//! The returned tokens are byte ranges into the line. They cover the whole line, in
//! order, without gaps or overlap, and always start and end on char boundaries; runs of
//! separating whitespace and pipes are [`TokenKind::Separator`] tokens, so a renderer
//! can paint every byte. No regex is used and nothing is allocated besides the returned
//! vector. Malformed input (an unterminated `${`, a lone `|`, …) never panics; it is
//! simply tokenized as plain text.
//!
//! Lines before the first section header, in a `*** Comments ***` section, or under an
//! unrecognized section header are comments, as in Robot Framework.
use std::ops::Range;

/// What a token is, for highlighting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// `*** Test Cases ***` and the rest of a header row.
    SectionHeader,
    /// A setting name: `Test Tags` in `*** Settings ***`, `[Tags]` in a test or keyword.
    Setting,
    /// A test, task or keyword name in column 0.
    Name,
    /// A keyword call.
    Keyword,
    /// A keyword or setting argument.
    Argument,
    /// A `${scalar}`, `@{list}`, `&{dict}` or `%{ENV}` variable, with any item access.
    Variable,
    /// A `#` comment cell, or a line in a comment section.
    Comment,
    /// `...` starting a continuation row.
    Continuation,
    /// A control-structure marker: `FOR`, `IN RANGE`, `IF`, `ELSE IF`, `END`, `TRY`, …
    Control,
    /// A tag value of `[Tags]` or of the `Test Tags`-like settings.
    Tag,
    /// Whitespace or pipes between cells, indentation, and trailing whitespace.
    Separator,
}

/// One token: a byte range into the tokenized line and its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

/// A data section of a `.robot` or `.resource` file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    /// Before the first section header; its content is a comment.
    #[default]
    None,
    Settings,
    Variables,
    TestCases,
    Tasks,
    Keywords,
    Comments,
}

/// What the tokenizer knows about the lines before the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LineState {
    /// The section the next line is in; section headers update it.
    pub section: Section,
    /// What the next data cell of the current statement is (for `...` rows).
    expect: Expect,
    /// The current test is templated: body rows are data, not keyword calls.
    template: bool,
    /// `Test Template`/`Task Template` is set in the Settings section.
    suite_template: bool,
}

impl LineState {
    /// The state at the start of a line inside `section`.
    pub fn in_section(section: Section) -> Self {
        Self {
            section,
            ..Self::default()
        }
    }
}

/// The role of the next data cell in the current statement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Expect {
    /// A new body statement starts: a setting, a control word, assignments or a keyword.
    #[default]
    Statement,
    /// After assignments: more assignments, inline `IF`, or the keyword.
    Keyword,
    Arguments,
    Tags,
    /// The value of `[Template]` / `Test Template`, then arguments.
    Template {
        suite: bool,
    },
    /// `FOR` loop variables until an `IN …` marker.
    ForVariables,
    /// The condition of `IF` / `ELSE IF`.
    Condition,
    /// The keyword (or `RETURN`/`BREAK`/`CONTINUE`) of an inline `IF` branch.
    BranchKeyword,
    /// Arguments of an inline `IF` branch, until `ELSE IF` / `ELSE`.
    BranchArguments,
    /// `EXCEPT` patterns until `AS`.
    Except,
}

/// Tokenize one line (without its line terminator; a trailing `\r` or `\n` is a
/// separator) and advance `state` past it.
pub fn tokenize(line: &str, state: &mut LineState) -> Vec<Token> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let start = if line.starts_with('\u{feff}') {
        push(&mut out, 0..3, TokenKind::Separator);
        3
    } else {
        0
    };
    let mut end = bytes.len();
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    if end > start {
        let pipes = bytes[start] == b'|' && (start + 1 == end || is_space(bytes[start + 1]));
        let mut line_cx = Cx::default();
        split(bytes, start..end, pipes, |range, separator| {
            if separator {
                push(&mut out, range, TokenKind::Separator);
            } else {
                cell(&mut out, line, range, state, &mut line_cx);
            }
        });
    }
    push(&mut out, end..bytes.len(), TokenKind::Separator);
    out
}

/// Per-line progress through the cells.
#[derive(Default)]
struct Cx {
    cells: usize,
    indented: bool,
    started: bool,
    comment: bool,
    header: bool,
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n')
}

/// Call `f(range, is_separator)` for every cell and separator of `bytes[range]`, in
/// order. An indented row starts with an empty cell, as in Robot's own tokenizer.
fn split(bytes: &[u8], range: Range<usize>, pipes: bool, mut f: impl FnMut(Range<usize>, bool)) {
    let Range { start, end } = range;
    let mut pos = start;
    if pipes {
        let mut after = start + 1;
        while after < end && is_space(bytes[after]) {
            after += 1;
        }
        f(start..after, true);
        pos = after;
        let mut i = pos;
        while i < end {
            let opens = i == pos || is_space(bytes[i - 1]);
            let closes = i + 1 == end || is_space(bytes[i + 1]);
            if bytes[i] == b'|' && opens && closes {
                let mut first = i;
                while first > pos && is_space(bytes[first - 1]) {
                    first -= 1;
                }
                let mut after = i + 1;
                while after < end && is_space(bytes[after]) {
                    after += 1;
                }
                f(pos..first, false);
                f(first..after, true);
                pos = after;
                i = after;
            } else {
                i += 1;
            }
        }
        f(pos..end, false);
        return;
    }
    let mut i = start;
    while i < end {
        if !is_space(bytes[i]) {
            i += 1;
            continue;
        }
        let mut after = i;
        let mut hard = false;
        while after < end && is_space(bytes[after]) {
            hard |= bytes[after] != b' ';
            after += 1;
        }
        if i == start || hard || after - i >= 2 {
            f(pos..i, false);
            f(i..after, true);
            pos = after;
        }
        i = after;
    }
    f(pos..end, false);
}

fn push(out: &mut Vec<Token>, range: Range<usize>, kind: TokenKind) {
    if range.is_empty() {
        return;
    }
    if kind == TokenKind::Separator
        && let Some(last) = out.last_mut()
        && last.kind == TokenKind::Separator
        && last.range.end == range.start
    {
        last.range.end = range.end;
        return;
    }
    out.push(Token { range, kind });
}

fn cell(out: &mut Vec<Token>, line: &str, range: Range<usize>, state: &mut LineState, cx: &mut Cx) {
    let index = cx.cells;
    cx.cells += 1;
    if range.is_empty() {
        cx.indented |= index == 0;
        return;
    }
    let text = &line[range.clone()];
    if cx.comment || text.starts_with('#') {
        cx.comment = true;
        return push(out, range, TokenKind::Comment);
    }
    if cx.header {
        return push(out, range, TokenKind::SectionHeader);
    }
    let body = matches!(
        state.section,
        Section::TestCases | Section::Tasks | Section::Keywords
    );
    if !cx.started {
        cx.started = true;
        if !cx.indented && text.starts_with('*') {
            cx.header = true;
            *state = LineState {
                section: section(text.trim_matches('*')),
                suite_template: state.suite_template,
                ..LineState::default()
            };
            return push(out, range, TokenKind::SectionHeader);
        }
        if matches!(state.section, Section::None | Section::Comments) {
            cx.comment = true;
            return push(out, range, TokenKind::Comment);
        }
        if text == "..." {
            if !body && state.expect == Expect::Statement {
                state.expect = Expect::Arguments;
            }
            return push(out, range, TokenKind::Continuation);
        }
        state.expect = Expect::Statement;
        match state.section {
            Section::Settings => {
                state.expect = if TAG_SETTINGS.iter().any(|s| eq_normalized(text, s)) {
                    Expect::Tags
                } else if ["testtemplate", "tasktemplate"]
                    .iter()
                    .any(|s| eq_normalized(text, s))
                {
                    Expect::Template { suite: true }
                } else {
                    Expect::Arguments
                };
                return push(out, range, TokenKind::Setting);
            }
            Section::Variables => {
                state.expect = Expect::Arguments;
                return push(out, range, TokenKind::Variable);
            }
            _ if !cx.indented => {
                if state.section != Section::Keywords {
                    state.template = state.suite_template;
                }
                return scan(out, line, range, TokenKind::Name);
            }
            _ => {}
        }
    }
    let kind = classify(text, state);
    scan(out, line, range, kind)
}

const TAG_SETTINGS: [&str; 5] = [
    "testtags",
    "tasktags",
    "forcetags",
    "defaulttags",
    "keywordtags",
];

fn section(name: &str) -> Section {
    const NAMES: [(&str, Section); 12] = [
        ("settings", Section::Settings),
        ("setting", Section::Settings),
        ("variables", Section::Variables),
        ("variable", Section::Variables),
        ("testcases", Section::TestCases),
        ("testcase", Section::TestCases),
        ("tasks", Section::Tasks),
        ("task", Section::Tasks),
        ("keywords", Section::Keywords),
        ("keyword", Section::Keywords),
        ("comments", Section::Comments),
        ("comment", Section::Comments),
    ];
    NAMES
        .iter()
        .find(|(normalized, _)| eq_normalized(name, normalized))
        .map_or(Section::Comments, |(_, section)| *section)
}

/// `text` equals the lowercase, space-free `target` ignoring ASCII case, spaces and `_`.
fn eq_normalized(text: &str, target: &str) -> bool {
    let mut target = target.bytes();
    for byte in text.bytes() {
        if matches!(byte, b' ' | b'\t' | b'_') {
            continue;
        }
        if target.next() != Some(byte.to_ascii_lowercase()) {
            return false;
        }
    }
    target.next().is_none()
}

/// The kind of a data cell in the current statement; advances `state.expect`.
fn classify(text: &str, state: &mut LineState) -> TokenKind {
    use TokenKind::*;
    let (kind, next) = match state.expect {
        Expect::Statement => {
            if text.len() >= 2 && text.starts_with('[') && text.ends_with(']') {
                let next = if eq_normalized(text, "[tags]") {
                    Expect::Tags
                } else if eq_normalized(text, "[template]") {
                    Expect::Template { suite: false }
                } else {
                    Expect::Arguments
                };
                (Setting, next)
            } else if let Some(next) = control(text) {
                (Control, next)
            } else if state.template {
                (Argument, Expect::Arguments)
            } else if is_assignment(text) {
                (Variable, Expect::Keyword)
            } else {
                (Keyword, Expect::Arguments)
            }
        }
        Expect::Keyword => {
            if is_assignment(text) {
                (Variable, Expect::Keyword)
            } else if text == "IF" {
                (Control, Expect::Condition)
            } else {
                (Keyword, Expect::Arguments)
            }
        }
        Expect::Arguments => (Argument, Expect::Arguments),
        Expect::Tags => (Tag, Expect::Tags),
        Expect::Template { suite } => {
            let templated = !eq_normalized(text, "none");
            if suite {
                state.suite_template = templated;
            }
            state.template = templated;
            (Argument, Expect::Arguments)
        }
        Expect::ForVariables => match text {
            "IN" | "IN RANGE" | "IN ENUMERATE" | "IN ZIP" => (Control, Expect::Arguments),
            _ => (Argument, Expect::ForVariables),
        },
        Expect::Condition => (Argument, Expect::BranchKeyword),
        Expect::BranchKeyword => match text {
            "ELSE IF" => (Control, Expect::Condition),
            "ELSE" => (Control, Expect::BranchKeyword),
            "RETURN" | "BREAK" | "CONTINUE" => (Control, Expect::BranchArguments),
            _ => (Keyword, Expect::BranchArguments),
        },
        Expect::BranchArguments => match text {
            "ELSE IF" => (Control, Expect::Condition),
            "ELSE" => (Control, Expect::BranchKeyword),
            _ => (Argument, Expect::BranchArguments),
        },
        Expect::Except => match text {
            "AS" => (Control, Expect::Arguments),
            _ => (Argument, Expect::Except),
        },
    };
    state.expect = next;
    kind
}

/// The expectation after a control word starting a statement, or `None` for a keyword.
fn control(text: &str) -> Option<Expect> {
    Some(match text {
        "FOR" => Expect::ForVariables,
        "IF" | "ELSE IF" => Expect::Condition,
        "ELSE" => Expect::BranchKeyword,
        "EXCEPT" => Expect::Except,
        "IN" | "IN RANGE" | "IN ENUMERATE" | "IN ZIP" | "END" | "WHILE" | "TRY" | "FINALLY"
        | "BREAK" | "CONTINUE" | "RETURN" | "VAR" | "GROUP" => Expect::Arguments,
        _ => return None,
    })
}

/// `${x}`, `@{list} =`, `&{d}[key]=`: a cell that only assigns to a variable.
fn is_assignment(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 3 || !matches!(bytes[0], b'$' | b'@' | b'&') || bytes[1] != b'{' {
        return false;
    }
    variable_end(bytes, 0).is_some_and(|end| matches!(text[end..].trim_start(), "" | "="))
}

/// The end of the variable starting at `bytes[start]` (a `$@&%` followed by `{`),
/// including item access, or `None` when it is not closed within `bytes`.
fn variable_end(bytes: &[u8], start: usize) -> Option<usize> {
    variable_end_by(bytes, start, |open, at| {
        closing(bytes, at + 1, open, pair(open))
    })
}

/// `variable_end` with `close(open, at)`: the index after the bracket that
/// balances the `open` bracket at `at`.
fn variable_end_by(
    bytes: &[u8],
    start: usize,
    close: impl Fn(u8, usize) -> Option<usize>,
) -> Option<usize> {
    let mut i = close(b'{', start + 1)?;
    if bytes[start] != b'%' {
        while bytes.get(i) == Some(&b'[') {
            match close(b'[', i) {
                Some(end) => i = end,
                None => break,
            }
        }
    }
    Some(i)
}

fn pair(open: u8) -> u8 {
    if open == b'{' { b'}' } else { b']' }
}

/// Every `closing` answer of `bytes[from..]` at once, in one pass: for an
/// `open` bracket at `at`, `ends[at - from]` is `closing(bytes, at + 1, open,
/// close)`. Escapes are skipped the way `closing` and `scan` skip them, so
/// `scan`'s brackets are the ones seen here.
fn closings(bytes: &[u8], from: usize, open: u8, close: u8) -> Vec<Option<usize>> {
    let mut ends = vec![None; bytes.len().saturating_sub(from)];
    let mut opened = vec![];
    let mut i = from;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            byte if byte == open => opened.push(i),
            byte if byte == close => {
                if let Some(at) = opened.pop() {
                    ends[at - from] = Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    ends
}

/// The index after the `close` that balances an already open `open`, from `i` on.
fn closing(bytes: &[u8], mut i: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 1usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            byte if byte == open => depth += 1,
            byte if byte == close => {
                depth -= 1;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Push a cell of `kind`, with its variables as `Variable` sub-ranges.
fn scan(out: &mut Vec<Token>, line: &str, range: Range<usize>, kind: TokenKind) {
    if matches!(
        kind,
        TokenKind::Variable | TokenKind::Comment | TokenKind::Control
    ) {
        return push(out, range, kind);
    }
    let bytes = &line.as_bytes()[..range.end];
    // Brackets are matched once for the whole cell: searching for each
    // variable's closing bracket separately is quadratic on a line of
    // unclosed `${`.
    let (curly, square) = if bytes[range.start..].contains(&b'{') {
        (
            closings(bytes, range.start, b'{', b'}'),
            closings(bytes, range.start, b'[', b']'),
        )
    } else {
        (vec![], vec![])
    };
    let close = |open: u8, at: usize| {
        let ends = if open == b'{' { &curly } else { &square };
        ends.get(at - range.start).copied().flatten()
    };
    let mut plain = range.start;
    let mut i = range.start;
    while i < range.end {
        match bytes[i] {
            b'\\' => i += 2,
            b'$' | b'@' | b'&' | b'%' if bytes.get(i + 1) == Some(&b'{') => {
                match variable_end_by(bytes, i, close) {
                    Some(end) => {
                        push(out, plain..i, kind);
                        push(out, i..end, TokenKind::Variable);
                        plain = end;
                        i = end;
                    }
                    None => i += 2,
                }
            }
            _ => i += 1,
        }
    }
    push(out, plain..range.end, kind);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bracket_tables_agree_with_closing_searches() {
        // Every cell of up to six bytes of brackets, escapes and sigils: the
        // one-pass table gives what `closing` finds from each bracket.
        let alphabet = b"${}[]\\x";
        let mut cells = vec![vec![]];
        for _ in 0..6 {
            let longer: Vec<Vec<u8>> = (cells.iter())
                .filter(|cell| cell.len() == cells.last().unwrap().len())
                .flat_map(|cell| {
                    alphabet.iter().map(move |&byte| {
                        let mut next = cell.clone();
                        next.push(byte);
                        next
                    })
                })
                .collect();
            cells.extend(longer);
        }
        for cell in &cells {
            for from in 0..cell.len() {
                for (open, close) in [(b'{', b'}'), (b'[', b']')] {
                    let table = closings(cell, from, open, close);
                    // Only brackets `scan` would reach unescaped are compared.
                    let mut at = from;
                    while at < cell.len() {
                        if cell[at] == b'\\' {
                            at += 2;
                            continue;
                        }
                        if cell[at] == open {
                            assert_eq!(
                                table[at - from],
                                closing(cell, at + 1, open, close),
                                "{:?} from {from} at {at}",
                                String::from_utf8_lossy(cell)
                            );
                        }
                        at += 1;
                    }
                }
            }
        }
    }
}
