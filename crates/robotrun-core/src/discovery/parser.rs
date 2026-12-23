//! Read-only parser for Robot Framework's plain text format.
//!
//! This deliberately does not resolve variables or import any resources/libraries.
use super::native;
use crate::model::{Test, normalize};
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub(crate) struct Settings {
    pub name: Option<String>,
    pub tags: Vec<String>,
    pub default_tags: Vec<String>,
    pub setup: Option<String>,
    pub teardown: Option<String>,
    pub timeout: Option<String>,
    pub template: Option<String>,
    uncertain_tags: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ParsedFile {
    pub settings: Settings,
    pub tests: Vec<Test>,
    pub warnings: Vec<String>,
    /// Robot finds exactly `tests` in this file (see `native`).
    pub exact: bool,
    pub sets_language: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Settings,
    Tests,
    Other,
}

/// Robot cells, retaining the empty first cell that denotes an indented body row.
pub(crate) fn cells(line: &str) -> Vec<String> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.starts_with('|') && line.chars().nth(1).is_none_or(char::is_whitespace) {
        let chars: Vec<(usize, char)> = line.char_indices().collect();
        let separators: Vec<usize> = chars
            .iter()
            .enumerate()
            .filter_map(|(i, (offset, ch))| {
                (*ch == '|'
                    && (i == 0 || chars[i - 1].1.is_whitespace())
                    && chars
                        .get(i + 1)
                        .is_none_or(|(_, next)| next.is_whitespace()))
                .then_some(*offset)
            })
            .collect();
        let mut result = Vec::new();
        let mut start = separators[0] + 1;
        for separator in separators.iter().skip(1) {
            result.push(line[start..*separator].trim().to_owned());
            start = separator + 1;
        }
        if !line[start..].trim().is_empty() {
            result.push(line[start..].trim().to_owned());
        }
        return remove_comments(result);
    }
    let mut result = Vec::new();
    let mut start = 0;
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let mut i = 0;
    while i < chars.len() {
        let (offset, ch) = chars[i];
        if ch == '\t' || ch == ' ' {
            let mut j = i + 1;
            while j < chars.len() && matches!(chars[j].1, ' ' | '\t') {
                j += 1;
            }
            if ch == '\t' || j - i >= 2 || chars[i..j].iter().any(|c| c.1 == '\t') {
                result.push(line[start..offset].trim().to_owned());
                start = chars.get(j).map_or(line.len(), |c| c.0);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    result.push(line[start..].trim().to_owned());
    remove_comments(result)
}

fn remove_comments(mut cells: Vec<String>) -> Vec<String> {
    if let Some(index) = cells.iter().position(|c| c.starts_with('#')) {
        cells.truncate(index);
    }
    while cells.last().is_some_and(String::is_empty) {
        cells.pop();
    }
    cells
}

fn value(cells: &[String]) -> String {
    cells.join("    ")
}

fn static_text(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(marker @ ('x' | 'u' | 'U')) => {
                let digits = match marker {
                    'x' => 2,
                    'u' => 4,
                    _ => 8,
                };
                let following: String = chars.clone().take(digits).collect();
                if following.len() == digits && following.chars().all(|c| c.is_ascii_hexdigit()) {
                    let codepoint = u32::from_str_radix(&following, 16).unwrap();
                    if let Some(decoded) = char::from_u32(codepoint) {
                        out.push(decoded);
                        for _ in 0..digits {
                            chars.next();
                        }
                    } else {
                        out.push(marker);
                    }
                } else {
                    out.push(marker);
                }
            }
            Some(next) => out.push(next),
            None => {}
        }
    }
    out
}

fn unsupported_unicode_escape(text: &str) -> bool {
    for (offset, _) in text.match_indices("\\u") {
        let digits: String = text[offset + 2..].chars().take(4).collect();
        if digits.len() == 4
            && let Ok(codepoint) = u32::from_str_radix(&digits, 16)
            && (0xD800..=0xDFFF).contains(&codepoint)
        {
            return true;
        }
    }
    false
}

fn setting(settings: &mut Settings, key: &str, values: &[String]) {
    if matches!(
        normalize(key).as_str(),
        "testtags" | "tasktags" | "forcetags" | "defaulttags"
    ) {
        settings.uncertain_tags |= values.iter().any(|value| unsupported_unicode_escape(value));
    }
    let text = static_text(&value(values));
    match normalize(key).as_str() {
        "name" => settings.name = Some(value(values)),
        "testtags" | "tasktags" | "forcetags" => settings.tags.extend(values.iter().cloned()),
        "defaulttags" => settings.default_tags = values.to_vec(),
        "testsetup" | "tasksetup" => settings.setup = Some(text),
        "testteardown" | "taskteardown" => settings.teardown = Some(text),
        "testtimeout" | "tasktimeout" => settings.timeout = Some(text),
        "testtemplate" | "tasktemplate" => settings.template = Some(text),
        _ => {}
    }
}

fn test_setting(test: &mut Test, key: &str, values: &[String], has_tags: &mut bool) {
    let text = static_text(&value(values));
    match normalize(key).as_str() {
        "[documentation]" => test.documentation = text,
        "[tags]" => {
            test.explicit_tags = values.to_vec();
            test.dynamic_metadata |= values.iter().any(|value| unsupported_unicode_escape(value));
            *has_tags = true;
        }
        "[setup]" => test.setup = Some(text),
        "[teardown]" => test.teardown = Some(text),
        "[timeout]" => test.timeout = Some(text),
        "[template]" => test.template = Some(text),
        _ => {}
    }
}

fn contains_variable(text: &str) -> bool {
    ["${", "@{", "&{", "%{"]
        .iter()
        .any(|marker| text.contains(marker))
}

/// Parse a file without evaluating its content. Errors are returned as diagnostics.
pub(crate) fn parse(path: &Path, source: &str) -> ParsedFile {
    let lines: Vec<&str> = source.lines().collect();
    let mut parsed = ParsedFile::default();
    let mut section = Section::Other;
    let mut current: Option<(Test, bool)> = None;
    let mut index = 0;
    let finish = |parsed: &mut ParsedFile, current: &mut Option<(Test, bool)>, end: usize| {
        if let Some((mut test, has_tags)) = current.take() {
            let mut end = end;
            while end > test.start_line && lines[end - 1].trim().is_empty() {
                end -= 1;
            }
            test.end_line = end;
            test.source = lines[test.start_line - 1..end].join("\n");
            // Marker used internally until inherited tags are applied.
            if !has_tags {
                test.tags = vec!["\0default".into()];
            }
            parsed.tests.push(test);
        }
    };
    while index < lines.len() {
        let line = lines[index].trim_start_matches('\u{feff}');
        let row = cells(line);
        if row.is_empty() {
            index += 1;
            continue;
        }
        let first = row[0].trim();
        if first.starts_with('*') {
            finish(&mut parsed, &mut current, index);
            let section_name = normalize(first.trim_matches('*').trim());
            section = match section_name.as_str() {
                "setting" | "settings" => Section::Settings,
                "testcase" | "testcases" | "task" | "tasks" => Section::Tests,
                "keyword" | "keywords" | "variable" | "variables" | "comment" | "comments" => {
                    Section::Other
                }
                _ => {
                    parsed.warnings.push(format!(
                        "{}:{}: unsupported section {first}",
                        path.display(),
                        index + 1
                    ));
                    Section::Other
                }
            };
            index += 1;
            continue;
        }
        if section == Section::Tests && !first.is_empty() && first != "..." {
            finish(&mut parsed, &mut current, index);
            let name = first.to_owned();
            current = Some((
                Test {
                    id: format!("{}:{}:{}", path.display(), index + 1, name),
                    name,
                    path: path.to_owned(),
                    start_line: index + 1,
                    ..Test::default()
                },
                false,
            ));
            if row.len() > 1 {
                parsed.warnings.push(format!(
                    "{}:{}: cells on test-name row are not inspected",
                    path.display(),
                    index + 1
                ));
            }
            index += 1;
            continue;
        }
        let setting_start = if first.is_empty() { 1 } else { 0 };
        if setting_start >= row.len() {
            index += 1;
            continue;
        }
        let key = row[setting_start].clone();
        if key == "..." {
            index += 1;
            continue;
        }
        let mut values = row[setting_start + 1..].to_vec();
        let mut next = index + 1;
        while next < lines.len() {
            let mut candidate = next;
            while candidate < lines.len() && cells(lines[candidate]).is_empty() {
                candidate += 1;
            }
            if candidate == lines.len() {
                break;
            }
            let continuation = cells(lines[candidate]);
            let offset = usize::from(continuation.first().is_some_and(String::is_empty));
            if continuation.get(offset).is_some_and(|s| s == "...") {
                // Robot joins documentation continuations with newlines, other settings with cells.
                if normalize(&key).contains("documentation") && !values.is_empty() {
                    let joined = continuation[offset + 1..].join("    ");
                    if let Some(last) = values.last_mut() {
                        last.push('\n');
                        last.push_str(&joined);
                    }
                } else {
                    values.extend_from_slice(&continuation[offset + 1..]);
                }
                next = candidate + 1;
            } else {
                break;
            }
        }
        match section {
            Section::Settings => setting(&mut parsed.settings, &key, &values),
            Section::Tests => {
                if let Some((test, has_tags)) = &mut current {
                    test_setting(test, &key, &values, has_tags);
                }
            }
            Section::Other => {}
        }
        index = next;
    }
    finish(&mut parsed, &mut current, lines.len());
    parsed.exact = native::finds_exactly(&parsed, source);
    parsed.sets_language = native::sets_language(source);
    parsed
}

/// Apply ancestor initialization defaults in root-to-leaf order.
pub(crate) fn apply_defaults(
    parsed: &ParsedFile,
    ancestors: &[Settings],
    suite: &str,
) -> Vec<Test> {
    parsed
        .tests
        .iter()
        .cloned()
        .map(|mut test| {
            let no_local_tags = test.tags.first().is_some_and(|tag| tag == "\0default");
            let mut tags = Vec::new();
            let mut setup = None;
            let mut teardown = None;
            let mut timeout = None;
            for inherited in ancestors {
                tags.extend(inherited.tags.iter().cloned());
                if inherited.setup.is_some() {
                    setup.clone_from(&inherited.setup);
                }
                if inherited.teardown.is_some() {
                    teardown.clone_from(&inherited.teardown);
                }
                if inherited.timeout.is_some() {
                    timeout.clone_from(&inherited.timeout);
                }
            }
            tags.extend(parsed.settings.tags.iter().cloned());
            if no_local_tags {
                tags.extend(parsed.settings.default_tags.iter().cloned());
            }
            // RF removes inherited/file tags before adding local positive tags.
            for removal in test
                .explicit_tags
                .iter()
                .filter_map(|tag| tag.strip_prefix('-'))
            {
                tags.retain(|tag| !tag_pattern(removal, tag));
            }
            tags.extend(
                test.explicit_tags
                    .iter()
                    .filter(|tag| !tag.starts_with('-'))
                    .cloned(),
            );
            test.explicit_tags = test
                .explicit_tags
                .iter()
                .map(|tag| static_text(tag))
                .collect();
            let mut unique = std::collections::BTreeMap::new();
            for tag in tags {
                let tag = static_text(&tag);
                let key = normalize(&tag);
                if !key.is_empty() && key != "none" {
                    unique.entry(key).or_insert(tag);
                }
            }
            test.tags = unique.into_values().collect();
            test.suite_name = suite.to_owned();
            test.setup = test
                .setup
                .or_else(|| parsed.settings.setup.clone())
                .or(setup);
            test.teardown = test
                .teardown
                .or_else(|| parsed.settings.teardown.clone())
                .or(teardown);
            test.timeout = test
                .timeout
                .or_else(|| parsed.settings.timeout.clone())
                .or(timeout);
            test.template = test.template.or_else(|| parsed.settings.template.clone());
            test.dynamic_metadata = test.dynamic_metadata
                || parsed.settings.uncertain_tags
                || ancestors.iter().any(|settings| settings.uncertain_tags)
                || test.name.contains('\\')
                || test.suite_name.contains('\\')
                || contains_variable(&test.name)
                || contains_variable(&test.suite_name)
                || test.tags.iter().any(|tag| contains_variable(tag))
                || test.explicit_tags.iter().any(|tag| contains_variable(tag))
                || parsed
                    .settings
                    .tags
                    .iter()
                    .any(|tag| contains_variable(tag))
                || ancestors
                    .iter()
                    .any(|settings| settings.tags.iter().any(|tag| contains_variable(tag)));
            test
        })
        .collect()
}

/// Robot glob semantics needed for static tag removal (`*`, `?`, `[chars]`).
/// Dynamic programming bounds matching time even for adversarial star patterns.
fn tag_pattern(pattern: &str, tag: &str) -> bool {
    // RF 7's tag-removal patterns use the same operators as native tag selection.
    if pattern.contains("NOT") {
        let mut terms = pattern.split("NOT");
        let first = terms.next().unwrap();
        return (normalize(first).is_empty() || tag_pattern(first, tag))
            && !terms.any(|term| tag_pattern(term, tag));
    }
    if pattern.contains("OR") {
        return pattern.split("OR").any(|term| tag_pattern(term, tag));
    }
    let pattern = pattern.replace('&', " AND ");
    if pattern.contains("AND") {
        return pattern.split("AND").all(|term| tag_pattern(term, tag));
    }
    enum Token {
        Star,
        Any,
        Literal(char),
        Class(Vec<char>, bool),
    }
    let pattern: Vec<char> = normalize(&pattern).chars().collect();
    let tag: Vec<char> = normalize(tag).chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < pattern.len() {
        match pattern[i] {
            '*' => tokens.push(Token::Star),
            '?' => tokens.push(Token::Any),
            '[' => {
                let negated = pattern.get(i + 1) == Some(&'!');
                let mut scan = i + 1 + usize::from(negated);
                if pattern.get(scan) == Some(&']') {
                    scan += 1;
                }
                if let Some(end) = pattern[scan..].iter().position(|c| *c == ']') {
                    let end = scan + end;
                    let start = i + 1 + usize::from(negated);
                    tokens.push(Token::Class(pattern[start..end].to_vec(), negated));
                    i = end;
                } else {
                    tokens.push(Token::Literal('['));
                }
            }
            c => tokens.push(Token::Literal(c)),
        }
        i += 1;
    }
    let mut previous = vec![false; tag.len() + 1];
    previous[0] = true;
    for token in tokens {
        let mut current = vec![false; tag.len() + 1];
        if matches!(token, Token::Star) {
            current[0] = previous[0];
        }
        for (index, c) in tag.iter().enumerate() {
            current[index + 1] = match &token {
                Token::Star => previous[index + 1] || current[index],
                Token::Any => previous[index],
                Token::Literal(expected) => previous[index] && c == expected,
                Token::Class(class, negated) => {
                    let mut member = false;
                    let mut position = 0;
                    while position < class.len() {
                        if position + 2 < class.len() && class[position + 1] == '-' {
                            member |= class[position] <= *c && *c <= class[position + 2];
                            position += 3;
                        } else {
                            member |= class[position] == *c;
                            position += 1;
                        }
                    }
                    previous[index] && member != *negated
                }
            };
        }
        previous = current;
    }
    previous[tag.len()]
}
