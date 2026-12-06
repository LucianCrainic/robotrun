use robotrun_core::syntax::{LineState, Section, Token, TokenKind, tokenize};

/// Tokens must cover `line` in order, without gaps, overlap or empty tokens, on char
/// boundaries, with no two adjacent separator tokens.
fn check_coverage(line: &str, tokens: &[Token]) {
    let mut at = 0;
    for (i, token) in tokens.iter().enumerate() {
        assert_eq!(
            token.range.start, at,
            "gap or overlap in {line:?}: {tokens:?}"
        );
        assert!(
            token.range.end > token.range.start,
            "empty token in {line:?}"
        );
        assert!(
            line.is_char_boundary(token.range.start),
            "{line:?}: {tokens:?}"
        );
        assert!(
            line.is_char_boundary(token.range.end),
            "{line:?}: {tokens:?}"
        );
        if i > 0 && token.kind == TokenKind::Separator {
            assert_ne!(tokens[i - 1].kind, TokenKind::Separator, "{line:?}");
        }
        at = token.range.end;
    }
    assert_eq!(at, line.len(), "{line:?} not fully covered: {tokens:?}");
}

fn render(line: &str, tokens: &[Token], separators: bool) -> Vec<String> {
    tokens
        .iter()
        .filter(|t| separators || t.kind != TokenKind::Separator)
        .map(|t| format!("{:?}:{}", t.kind, &line[t.range.clone()]))
        .collect()
}

/// `Kind:text` for every non-separator token of `line`, advancing `state`.
fn kinds(line: &str, state: &mut LineState) -> Vec<String> {
    let tokens = tokenize(line, state);
    check_coverage(line, &tokens);
    render(line, &tokens, false)
}

/// Like [`kinds`], including separators.
fn all(line: &str, state: &mut LineState) -> Vec<String> {
    let tokens = tokenize(line, state);
    check_coverage(line, &tokens);
    render(line, &tokens, true)
}

/// Tokenize several lines from `section`, returning the last line's tokens.
fn last(section: Section, lines: &[&str]) -> Vec<String> {
    let mut state = LineState::in_section(section);
    let mut result = Vec::new();
    for line in lines {
        result = kinds(line, &mut state);
    }
    result
}

fn test(lines: &[&str]) -> Vec<String> {
    last(Section::TestCases, lines)
}

/// Every line of a fixture file, tokenized from the start of the file.
fn file(source: &str) -> Vec<Vec<String>> {
    let mut state = LineState::default();
    source.lines().map(|line| kinds(line, &mut state)).collect()
}

macro_rules! demo {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/demo/",
            $name
        ))
    };
}

#[test]
fn authentication_fixture() {
    let lines = file(demo!("T01_Authentication.robot"));
    assert_eq!(lines.len(), 24);
    assert_eq!(lines[0], ["SectionHeader:*** Settings ***"]);
    assert_eq!(
        lines[1],
        [
            "Setting:Documentation",
            "Argument:T01 · Authentication: sign-in, lockout and session handling."
        ]
    );
    assert_eq!(lines[2], ["Setting:Test Tags", "Tag:authentication"]);
    assert_eq!(
        lines[3],
        [
            "Setting:Test Setup",
            "Argument:Log",
            "Argument:Preparing authentication test"
        ]
    );
    assert!(lines[4].is_empty());
    assert_eq!(lines[5], ["SectionHeader:*** Test Cases ***"]);
    assert_eq!(lines[6], ["Name:T01-TC01 Valid Login"]);
    assert_eq!(
        lines[7],
        [
            "Setting:[Documentation]",
            "Argument:A passing smoke test with static metadata."
        ]
    );
    assert_eq!(lines[8], ["Setting:[Tags]", "Tag:smoke", "Tag:regression"]);
    assert_eq!(
        lines[9],
        [
            "Keyword:Should Be Equal",
            "Argument:welcome",
            "Argument:welcome"
        ]
    );
    assert_eq!(
        lines[18],
        [
            "Variable:${attempts}=",
            "Keyword:Set Variable",
            "Variable:${3}"
        ]
    );
    assert_eq!(
        lines[19],
        [
            "Keyword:Should Be True",
            "Variable:${attempts}",
            "Argument: >= 3"
        ]
    );
    assert_eq!(
        lines[23],
        ["Keyword:Skip", "Argument:Demonstrates a skipped test"]
    );
}

#[test]
fn data_validation_fixture() {
    let lines = file(demo!("T02_Data_Validation.robot"));
    assert_eq!(lines.len(), 27);
    assert_eq!(lines[5], ["Name:T02-TC01 Required Fields Are Enforced"]);
    assert_eq!(
        lines[7],
        ["Keyword:Should Not Be Empty", "Argument:username"]
    );
    // A templated test: its rows are data for the template keyword.
    assert_eq!(lines[12], ["Setting:[Template]", "Argument:Should Contain"]);
    assert_eq!(lines[13], ["Argument:user@example.com", "Argument:@"]);
    assert_eq!(lines[14], ["Argument:admin@example.org", "Argument:@"]);
    // The next test is not templated.
    assert_eq!(lines[16], ["Name:T02-TC03 Literal * Question ?"]);
    assert_eq!(
        lines[19],
        [
            "Keyword:Log",
            "Argument:Only this test runs, never a pattern match."
        ]
    );
    assert_eq!(
        lines[24],
        [
            "Control:FOR",
            "Variable:${value}",
            "Control:IN",
            "Argument:0",
            "Argument:100"
        ]
    );
    assert_eq!(
        lines[25],
        [
            "Keyword:Should Be True",
            "Argument:0 <= ",
            "Variable:${value}",
            "Argument: <= 100"
        ]
    );
    assert_eq!(lines[26], ["Control:END"]);
}

#[test]
fn system_integration_fixture() {
    let lines = file(demo!("T03_System_Integration.robot"));
    assert_eq!(lines.len(), 21);
    assert_eq!(lines[2], ["Setting:Resource", "Argument:common.resource"]);
    assert_eq!(lines[4], ["Setting:Test Timeout", "Argument:10 seconds"]);
    assert_eq!(
        lines[9],
        [
            "Continuation:...",
            "Argument:The test uses only Robot's BuiltIn library."
        ]
    );
    assert_eq!(lines[10], ["Setting:[Tags]", "Tag:smoke"]);
    assert_eq!(lines[15], ["Keyword:Should Be True", "Variable:${True}"]);
    assert_eq!(lines[20], ["Keyword:Reusable Keyword"]);
}

#[test]
fn init_and_resource_fixtures() {
    let init = file(demo!("__init__.robot"));
    assert_eq!(
        init,
        [
            vec!["SectionHeader:*** Settings ***"],
            vec![
                "Setting:Documentation",
                "Argument:RobotRun demonstration: inherited tags and suite lifecycle."
            ],
            vec!["Setting:Test Tags", "Tag:demo"],
            vec![
                "Setting:Suite Setup",
                "Argument:Log",
                "Argument:Starting demo suite"
            ],
            vec![
                "Setting:Suite Teardown",
                "Argument:Log",
                "Argument:Finished demo suite"
            ],
        ]
    );
    let resource = file(demo!("common.resource"));
    assert_eq!(
        resource,
        [
            vec!["SectionHeader:*** Keywords ***"],
            vec!["Name:Reusable Keyword"],
            vec![
                "Keyword:Log",
                "Argument:A resource file must not appear as an executable suite."
            ],
        ]
    );
}

#[test]
fn every_fixture_line_is_covered_and_names_follow_headers() {
    for source in [
        demo!("T01_Authentication.robot"),
        demo!("T02_Data_Validation.robot"),
        demo!("T03_System_Integration.robot"),
        demo!("__init__.robot"),
        demo!("common.resource"),
    ] {
        let mut state = LineState::default();
        for line in source.lines() {
            let tokens = tokenize(line, &mut state);
            check_coverage(line, &tokens);
            // Nothing in the demo is a comment or unclassified.
            assert!(
                tokens.iter().all(|t| t.kind != TokenKind::Comment),
                "{line:?}"
            );
            if !line.is_empty() && !line.starts_with([' ', '*']) {
                let expected = match state.section {
                    Section::Settings => TokenKind::Setting,
                    _ => TokenKind::Name,
                };
                assert_eq!(tokens[0].kind, expected, "{line:?}");
            }
        }
    }
}

#[test]
fn section_headers_are_case_space_and_number_insensitive() {
    let cases = [
        ("*** Settings ***", Section::Settings),
        ("*** Setting ***", Section::Settings),
        ("***settings***", Section::Settings),
        ("*** Variables ***", Section::Variables),
        ("*** variable ***", Section::Variables),
        ("*** Test Cases ***", Section::TestCases),
        ("*** test case ***", Section::TestCases),
        ("*** TestCases ***", Section::TestCases),
        ("*** Test_Cases ***", Section::TestCases),
        ("* Tasks", Section::Tasks),
        ("*** Task ***", Section::Tasks),
        ("*** KEYWORDS ***", Section::Keywords),
        ("*** Keyword ***", Section::Keywords),
        ("*** Comments ***", Section::Comments),
        ("*** Comment ***", Section::Comments),
        ("*** Unknown ***", Section::Comments),
        ("| *** Keywords *** |", Section::Keywords),
    ];
    for (line, section) in cases {
        let mut state = LineState::in_section(Section::TestCases);
        let tokens = kinds(line, &mut state);
        assert_eq!(tokens.len(), 1, "{line:?}: {tokens:?}");
        assert!(tokens[0].starts_with("SectionHeader:*"), "{line:?}");
        assert_eq!(state.section, section, "{line:?}");
    }
    let mut state = LineState::default();
    assert_eq!(
        kinds("*** Test Cases ***    Column    # note", &mut state),
        [
            "SectionHeader:*** Test Cases ***",
            "SectionHeader:Column",
            "Comment:# note"
        ]
    );
    // An indented star is not a header.
    let mut state = LineState::in_section(Section::TestCases);
    assert_eq!(
        kinds("    *** Settings ***", &mut state),
        ["Keyword:*** Settings ***"]
    );
    assert_eq!(state.section, Section::TestCases);
}

#[test]
fn comment_sections_and_lines_before_any_header() {
    let mut state = LineState::default();
    assert_eq!(
        kinds("Some text    before    ${x}", &mut state),
        ["Comment:Some text", "Comment:before", "Comment:${x}"]
    );
    kinds("*** Comments ***", &mut state);
    assert_eq!(
        kinds("    Log    ${x}", &mut state),
        ["Comment:Log", "Comment:${x}"]
    );
    assert_eq!(
        kinds("*** Keywords ***", &mut state),
        ["SectionHeader:*** Keywords ***"]
    );
    assert_eq!(kinds("My Keyword", &mut state), ["Name:My Keyword"]);
}

#[test]
fn settings_section() {
    let s = Section::Settings;
    assert_eq!(
        last(s, &["Library    Collections"]),
        ["Setting:Library", "Argument:Collections"]
    );
    for setting in [
        "Test Tags",
        "Force Tags",
        "Default Tags",
        "Keyword Tags",
        "Task Tags",
    ] {
        let line = format!("{setting}    a    b-${{x}}");
        assert_eq!(
            last(s, &[line.as_str()]),
            [
                format!("Setting:{setting}"),
                "Tag:a".into(),
                "Tag:b-".into(),
                "Variable:${x}".into()
            ]
        );
    }
    assert_eq!(
        last(s, &["Suite Setup    Open    ${URL}"]),
        ["Setting:Suite Setup", "Argument:Open", "Variable:${URL}"]
    );
    // Continuation in Settings keeps the setting's context.
    assert_eq!(
        last(s, &["Test Tags    a", "...    b    c"]),
        ["Continuation:...", "Tag:b", "Tag:c"]
    );
    assert_eq!(
        last(s, &["Documentation    first", "...    second"]),
        ["Continuation:...", "Argument:second"]
    );
    assert_eq!(
        last(s, &["Test Tags    a", "", "# a comment", "...    b"]),
        ["Continuation:...", "Tag:b"]
    );
    assert_eq!(
        last(s, &["...    orphan"]),
        ["Continuation:...", "Argument:orphan"]
    );
}

#[test]
fn variables_section() {
    let v = Section::Variables;
    assert_eq!(
        last(v, &["${NAME}    Robot"]),
        ["Variable:${NAME}", "Argument:Robot"]
    );
    assert_eq!(
        last(v, &["@{LIST} =    a    ${b}"]),
        ["Variable:@{LIST} =", "Argument:a", "Variable:${b}"]
    );
    assert_eq!(
        last(v, &["&{DICT}    k=v", "...    k2=${v}"]),
        ["Continuation:...", "Argument:k2=", "Variable:${v}"]
    );
}

#[test]
fn names_with_embedded_variables_and_a_body_on_the_name_row() {
    let k = Section::Keywords;
    assert_eq!(
        last(k, &["Open ${page} Page"]),
        ["Name:Open ", "Variable:${page}", "Name: Page"]
    );
    assert_eq!(
        last(k, &["Keyword    [Arguments]    ${a}    ${b}=default"]),
        [
            "Name:Keyword",
            "Setting:[Arguments]",
            "Variable:${a}",
            "Variable:${b}",
            "Argument:=default"
        ]
    );
    assert_eq!(
        test(&["Test    Log    hello"]),
        ["Name:Test", "Keyword:Log", "Argument:hello"]
    );
    assert_eq!(
        test(&["Test", "...    Log    hello"]),
        ["Continuation:...", "Keyword:Log", "Argument:hello"]
    );
    assert_eq!(
        last(Section::Tasks, &["Task    [Tags]    t"]),
        ["Name:Task", "Setting:[Tags]", "Tag:t"]
    );
}

#[test]
fn body_settings() {
    for setting in [
        "[Documentation]",
        "[Setup]",
        "[Teardown]",
        "[Template]",
        "[Timeout]",
        "[Arguments]",
        "[Return]",
        "[tags]",
        "[ Tags ]",
    ] {
        let line = format!("    {setting}    value");
        let expected = if setting.to_lowercase().contains("tags") {
            "Tag:value"
        } else {
            "Argument:value"
        };
        assert_eq!(
            test(&[line.as_str()]),
            [format!("Setting:{setting}"), expected.into()],
            "{line}"
        );
    }
}

#[test]
fn continuation_keeps_the_previous_context() {
    assert_eq!(
        test(&["    [Tags]    a", "    ...    b    c"]),
        ["Continuation:...", "Tag:b", "Tag:c"]
    );
    assert_eq!(
        test(&["    Log Many    a", "    ...    b    ${c}"]),
        ["Continuation:...", "Argument:b", "Variable:${c}"]
    );
    assert_eq!(
        test(&["    [Documentation]    a", "    ...    more text"]),
        ["Continuation:...", "Argument:more text"]
    );
    // Assignments continued onto the next row still precede the keyword.
    assert_eq!(
        test(&["    ${a}    ${b}=", "    ...    Get Values    x"]),
        ["Continuation:...", "Keyword:Get Values", "Argument:x"]
    );
    // The IN marker of a FOR header continued onto the next row.
    assert_eq!(
        test(&["    FOR    ${x}", "    ...    IN    a    b"]),
        ["Continuation:...", "Control:IN", "Argument:a", "Argument:b"]
    );
    // A new statement ends the continuation context.
    assert_eq!(
        test(&["    [Tags]    a", "    Log    b"]),
        ["Keyword:Log", "Argument:b"]
    );
    // Blank and comment-only rows do not.
    assert_eq!(
        test(&["    [Tags]    a", "", "    # note", "    ...    b"]),
        ["Continuation:...", "Tag:b"]
    );
}

#[test]
fn assignments() {
    assert_eq!(
        test(&["    ${x}=    Get Value"]),
        ["Variable:${x}=", "Keyword:Get Value"]
    );
    assert_eq!(
        test(&["    ${x} =    Get Value"]),
        ["Variable:${x} =", "Keyword:Get Value"]
    );
    assert_eq!(
        test(&["    ${a}    ${b}=    Split    ${s}"]),
        [
            "Variable:${a}",
            "Variable:${b}=",
            "Keyword:Split",
            "Variable:${s}"
        ]
    );
    assert_eq!(
        test(&["    @{items}    &{map}=    Get Both"]),
        ["Variable:@{items}", "Variable:&{map}=", "Keyword:Get Both"]
    );
    assert_eq!(
        test(&["    ${d}[key]=    Set Variable    1"]),
        ["Variable:${d}[key]=", "Keyword:Set Variable", "Argument:1"]
    );
    // An environment variable cannot be assigned; a keyword name may embed variables.
    assert_eq!(test(&["    %{HOME}"]), ["Variable:%{HOME}"]);
    assert_eq!(
        test(&["    ${x}y    a"]),
        ["Variable:${x}", "Keyword:y", "Argument:a"]
    );
    // Inline IF with assignment.
    assert_eq!(
        test(&["    ${v}=    IF    $x    Get A    ELSE    Get B"]),
        [
            "Variable:${v}=",
            "Control:IF",
            "Argument:$x",
            "Keyword:Get A",
            "Control:ELSE",
            "Keyword:Get B"
        ]
    );
}

#[test]
fn control_words() {
    for word in [
        "FOR",
        "IN",
        "IN RANGE",
        "IN ENUMERATE",
        "IN ZIP",
        "IF",
        "ELSE",
        "ELSE IF",
        "END",
        "WHILE",
        "TRY",
        "EXCEPT",
        "FINALLY",
        "BREAK",
        "CONTINUE",
        "RETURN",
        "VAR",
        "GROUP",
    ] {
        let line = format!("    {word}");
        assert_eq!(test(&[line.as_str()]), [format!("Control:{word}")]);
    }
    // Control words are case-sensitive, as in Robot Framework.
    assert_eq!(test(&["    End"]), ["Keyword:End"]);
    for marker in ["IN", "IN RANGE", "IN ENUMERATE", "IN ZIP"] {
        let line = format!("    FOR    ${{i}}    ${{v}}    {marker}    10    ${{n}}");
        assert_eq!(
            test(&[line.as_str()]),
            [
                "Control:FOR".to_owned(),
                "Variable:${i}".into(),
                "Variable:${v}".into(),
                format!("Control:{marker}"),
                "Argument:10".into(),
                "Variable:${n}".into()
            ]
        );
    }
    assert_eq!(
        test(&["    WHILE    $i < 3    limit=10"]),
        ["Control:WHILE", "Argument:$i < 3", "Argument:limit=10"]
    );
    assert_eq!(
        test(&["    EXCEPT    Error*    type=glob    AS    ${err}"]),
        [
            "Control:EXCEPT",
            "Argument:Error*",
            "Argument:type=glob",
            "Control:AS",
            "Variable:${err}"
        ]
    );
    assert_eq!(
        test(&["    RETURN    ${x}"]),
        ["Control:RETURN", "Variable:${x}"]
    );
    assert_eq!(
        test(&["    VAR    ${x}    value    scope=TEST"]),
        [
            "Control:VAR",
            "Variable:${x}",
            "Argument:value",
            "Argument:scope=TEST"
        ]
    );
    assert_eq!(
        test(&["    GROUP    Setup steps"]),
        ["Control:GROUP", "Argument:Setup steps"]
    );
    // IN is only a marker in a FOR header; AND is just an argument.
    assert_eq!(
        test(&["    Run Keywords    Log    IN    AND    No Operation"]),
        [
            "Keyword:Run Keywords",
            "Argument:Log",
            "Argument:IN",
            "Argument:AND",
            "Argument:No Operation"
        ]
    );
}

#[test]
fn if_else_if_else() {
    assert_eq!(
        test(&["    IF    ${x} > 1"]),
        ["Control:IF", "Variable:${x}", "Argument: > 1"]
    );
    assert_eq!(
        test(&["    ELSE IF    $x == 'a'"]),
        ["Control:ELSE IF", "Argument:$x == 'a'"]
    );
    assert_eq!(test(&["    ELSE"]), ["Control:ELSE"]);
    assert_eq!(
        test(&["    IF    $a    Log    a    ELSE IF    $b    RETURN    ELSE    Fail    no"]),
        [
            "Control:IF",
            "Argument:$a",
            "Keyword:Log",
            "Argument:a",
            "Control:ELSE IF",
            "Argument:$b",
            "Control:RETURN",
            "Control:ELSE",
            "Keyword:Fail",
            "Argument:no"
        ]
    );
    // Outside an IF row, ELSE is an ordinary argument.
    assert_eq!(test(&["    Log    ELSE"]), ["Keyword:Log", "Argument:ELSE"]);
}

#[test]
fn variables_inside_cells() {
    assert_eq!(
        test(&["    Log    ${var}[item]"]),
        ["Keyword:Log", "Variable:${var}[item]"]
    );
    assert_eq!(
        test(&["    Log    x${d}[key][0]y"]),
        [
            "Keyword:Log",
            "Argument:x",
            "Variable:${d}[key][0]",
            "Argument:y"
        ]
    );
    assert_eq!(
        test(&["    Log    ${d}[${k}]"]),
        ["Keyword:Log", "Variable:${d}[${k}]"]
    );
    assert_eq!(
        test(&["    Log    ${a${b}}!"]),
        ["Keyword:Log", "Variable:${a${b}}", "Argument:!"]
    );
    assert_eq!(
        test(&["    Log    ${{ {'a': 1} }}"]),
        ["Keyword:Log", "Variable:${{ {'a': 1} }}"]
    );
    assert_eq!(
        test(&["    Log    @{l}&{d}%{ENV}[x]"]),
        [
            "Keyword:Log",
            "Variable:@{l}",
            "Variable:&{d}",
            "Variable:%{ENV}",
            "Argument:[x]"
        ]
    );
    // Escaped and unterminated variables are plain text.
    assert_eq!(
        test(&["    Log    \\${not}"]),
        ["Keyword:Log", "Argument:\\${not}"]
    );
    assert_eq!(
        test(&["    Log    \\\\${yes}"]),
        ["Keyword:Log", "Argument:\\\\", "Variable:${yes}"]
    );
    assert_eq!(
        test(&["    Log    ${open    ${x"]),
        ["Keyword:Log", "Argument:${open", "Argument:${x"]
    );
    assert_eq!(
        test(&["    Log    ${a}[unclosed"]),
        ["Keyword:Log", "Variable:${a}", "Argument:[unclosed"]
    );
    assert_eq!(
        test(&["    Log    ${a\\}b}"]),
        ["Keyword:Log", "Variable:${a\\}b}"]
    );
    assert_eq!(
        test(&["    Log    \u{20ac}${€}é"]),
        ["Keyword:Log", "Argument:€", "Variable:${€}", "Argument:é"]
    );
}

#[test]
fn comments() {
    assert_eq!(
        test(&["    Log    a    # trailing comment    more"]),
        [
            "Keyword:Log",
            "Argument:a",
            "Comment:# trailing comment",
            "Comment:more"
        ]
    );
    assert_eq!(test(&["# column zero"]), ["Comment:# column zero"]);
    assert_eq!(test(&["    #indented"]), ["Comment:#indented"]);
    // `#` only starts a comment at the start of a cell; `\#` is escaped.
    assert_eq!(
        test(&["    Log    a#b    \\#not"]),
        ["Keyword:Log", "Argument:a#b", "Argument:\\#not"]
    );
    assert_eq!(
        test(&["    [Tags]    a    #b"]),
        ["Setting:[Tags]", "Tag:a", "Comment:#b"]
    );
    assert_eq!(test(&["Name    # about"]), ["Name:Name", "Comment:# about"]);
    let mut state = LineState::in_section(Section::TestCases);
    assert_eq!(
        all("    Log    # a  b", &mut state),
        [
            "Separator:    ",
            "Keyword:Log",
            "Separator:    ",
            "Comment:# a",
            "Separator:  ",
            "Comment:b"
        ]
    );
}

#[test]
fn pipes() {
    let mut state = LineState::default();
    assert_eq!(
        all("| *** Test Cases *** |", &mut state),
        [
            "Separator:| ",
            "SectionHeader:*** Test Cases ***",
            "Separator: |"
        ]
    );
    assert_eq!(
        all("| My Test | [Tags] | a b |", &mut state),
        [
            "Separator:| ",
            "Name:My Test",
            "Separator: | ",
            "Setting:[Tags]",
            "Separator: | ",
            "Tag:a b",
            "Separator: |"
        ]
    );
    assert_eq!(
        all("|  | Log | x|y  |   ${v} |  ", &mut state),
        [
            "Separator:|  | ",
            "Keyword:Log",
            "Separator: | ",
            "Argument:x|y",
            "Separator:  |   ",
            "Variable:${v}",
            "Separator: |  "
        ]
    );
    assert_eq!(
        kinds("| | ... | more |", &mut state),
        ["Continuation:...", "Argument:more"]
    );
    assert_eq!(
        kinds("| | ${x}= | Get | # c |", &mut state),
        ["Variable:${x}=", "Keyword:Get", "Comment:# c"]
    );
    // A pipe not followed by whitespace does not start pipe syntax.
    assert_eq!(kinds("|name", &mut state), ["Name:|name"]);
    assert_eq!(all("|", &mut state), ["Separator:|"]);
    assert_eq!(all("| |", &mut state), ["Separator:| |"]);
}

#[test]
fn tabs_and_whitespace() {
    let mut state = LineState::in_section(Section::TestCases);
    assert_eq!(all("", &mut state), Vec::<String>::new());
    assert_eq!(all("    ", &mut state), ["Separator:    "]);
    assert_eq!(all("\t", &mut state), ["Separator:\t"]);
    assert_eq!(
        all("\tLog\tone two\t \tthree  \r", &mut state),
        [
            "Separator:\t",
            "Keyword:Log",
            "Separator:\t",
            "Argument:one two",
            "Separator:\t \t",
            "Argument:three",
            "Separator:  \r"
        ]
    );
    // A single space separates nothing, and a single leading space indents.
    assert_eq!(all(" Log a", &mut state), ["Separator: ", "Keyword:Log a"]);
    assert_eq!(
        all("\u{feff}*** Settings ***", &mut state),
        ["Separator:\u{feff}", "SectionHeader:*** Settings ***"]
    );
}

#[test]
fn templates() {
    // A `Test Template` in Settings templates every test; `[Template]    NONE` opts out.
    let mut state = LineState::default();
    for line in [
        "*** Settings ***",
        "Test Template    Check",
        "*** Test Cases ***",
    ] {
        kinds(line, &mut state);
    }
    assert_eq!(kinds("First", &mut state), ["Name:First"]);
    assert_eq!(
        kinds("    a    b", &mut state),
        ["Argument:a", "Argument:b"]
    );
    assert_eq!(
        kinds("    FOR    ${x}    IN    1", &mut state),
        ["Control:FOR", "Variable:${x}", "Control:IN", "Argument:1"]
    );
    assert_eq!(kinds("Second", &mut state), ["Name:Second"]);
    assert_eq!(
        kinds("    [Template]    NONE", &mut state),
        ["Setting:[Template]", "Argument:NONE"]
    );
    assert_eq!(
        kinds("    Log    x", &mut state),
        ["Keyword:Log", "Argument:x"]
    );
    assert_eq!(kinds("Third", &mut state), ["Name:Third"]);
    assert_eq!(
        kinds("    x    y", &mut state),
        ["Argument:x", "Argument:y"]
    );
}

#[test]
fn in_section_sets_only_the_section() {
    let state = LineState::in_section(Section::Keywords);
    assert_eq!(state.section, Section::Keywords);
    assert_eq!(LineState::default().section, Section::None);
    assert_eq!(LineState::in_section(Section::None), LineState::default());
}

/// A tiny deterministic generator (xorshift) for the property test.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as usize
    }
}

#[test]
fn never_panics_and_always_covers_the_line() {
    const PIECES: [&str; 40] = [
        "",
        " ",
        "  ",
        "    ",
        "\t",
        "\r",
        "\n",
        "|",
        "| ",
        " | ",
        "...",
        "#",
        "\\#",
        "\\",
        "${",
        "}",
        "${x}",
        "@{",
        "&{d}",
        "%{",
        "[",
        "]",
        "[Tags]",
        "=",
        "*",
        "***",
        "FOR",
        "IN",
        "ELSE IF",
        "IF",
        "END",
        "EXCEPT",
        "AS",
        "é",
        "€",
        "𝄞",
        "\u{feff}",
        "a",
        "Log",
        "${a${b}}[c][",
    ];
    let sections = [
        Section::None,
        Section::Settings,
        Section::Variables,
        Section::TestCases,
        Section::Tasks,
        Section::Keywords,
        Section::Comments,
    ];
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut line = String::new();
    for round in 0..20_000 {
        line.clear();
        for _ in 0..rng.next() % 12 {
            line.push_str(PIECES[rng.next() % PIECES.len()]);
        }
        let mut state = LineState::in_section(sections[round % sections.len()]);
        // Tokenize twice so the second line starts from a non-trivial state.
        for _ in 0..2 {
            let tokens = tokenize(&line, &mut state);
            check_coverage(&line, &tokens);
        }
    }
    for weird in [
        "",
        " ",
        "|",
        "||",
        "| ",
        "|\t|",
        "${",
        "${}",
        "$",
        "${x",
        "x}",
        "\\",
        "\\$",
        "#",
        "...",
        "*",
        "**",
        "[",
        "[]",
        "\u{feff}",
        "\u{feff}  ",
        "é",
        "  é  é",
        "| é | ${é",
    ] {
        for section in sections {
            let mut state = LineState::in_section(section);
            let tokens = tokenize(weird, &mut state);
            check_coverage(weird, &tokens);
        }
    }
}

#[test]
fn a_long_line_of_unclosed_variables_tokenizes_in_linear_time() {
    // The TUI tokenizes every visible line on each frame: searching for each
    // `${`'s closing brace separately took over a second for 40k of them.
    let generous = if cfg!(debug_assertions) { 1_000 } else { 100 };
    for body in [
        "${".repeat(50_000),
        "${x}[".repeat(20_000),
        "@{".repeat(50_000),
    ] {
        let line = format!("    Log    {body}");
        let mut state = LineState::in_section(Section::TestCases);
        let started = std::time::Instant::now();
        let tokens = tokenize(&line, &mut state);
        let elapsed = started.elapsed();
        check_coverage(&line, &tokens);
        assert!(
            elapsed.as_millis() < generous,
            "{} chars of {:?}: {elapsed:?}",
            line.len(),
            &body[..5]
        );
    }
}
