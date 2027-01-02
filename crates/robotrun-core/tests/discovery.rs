mod common;

use robotrun_core::discovery::{DiscoveryCache, discover};
use std::{fs, path::Path};
use tempfile::tempdir;

fn write(root: &Path, path: &str, data: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, data).unwrap();
}

#[test]
fn discovers_hierarchy_and_inherited_static_metadata_without_imports() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "__init__.robot",
        "*** Settings ***\nName    Root\nTest Tags    inherited\nTest Setup    Parent Setup\nTest Timeout    3 seconds\n",
    );
    write(
        dir.path(),
        "nested/__init__.robot",
        "*** Settings ***\nTest Tags    nested\nTest Teardown    Cleanup\n",
    );
    write(
        dir.path(),
        "nested/01__login_tests.robot",
        "*** Settings ***\nLibrary    DO_NOT_IMPORT\nTest Tags    smoke\nDefault Tags    default\nTest Template    Login\n*** Test Cases ***\nValid Login\n    [Documentation]    First line\n    ...    second line\n    [Tags]    own\n    ...    more    -smoke\n    Log    hello\nOther\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.suites.len(), 1);
    assert_eq!(project.suites[0].long_name, "Root.Nested.Login Tests");
    let test = &project.tests[0];
    assert_eq!(test.tags, ["inherited", "more", "nested", "own"]);
    assert_eq!(test.documentation, "First line\nsecond line");
    assert_eq!(test.setup.as_deref(), Some("Parent Setup"));
    assert_eq!(test.teardown.as_deref(), Some("Cleanup"));
    assert_eq!(test.timeout.as_deref(), Some("3 seconds"));
    assert_eq!(test.template.as_deref(), Some("Login"));
    assert_eq!(test.start_line, 7);
    assert_eq!(test.end_line, 12);
    assert!(test.source.ends_with("    Log    hello"));
    assert!(project.tests[1].tags.contains(&"default".into()));
}

#[test]
fn parses_tabs_pipes_comments_and_distinct_duplicate_names() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Test Cases ***\nSame name\n\t[Tags]\tsmoke\t# comment\n\tLog\thello\n",
    );
    write(
        dir.path(),
        "b.robot",
        "| *** Test Cases *** |\n| Same name |\n| | [Tags] | other |\n| | Log | hello |\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.tests.len(), 2);
    assert_ne!(project.tests[0].id, project.tests[1].id);
    assert_eq!(project.tests[0].tags, ["smoke"]);
    assert_eq!(project.tests[1].tags, ["other"]);
}

#[test]
fn excludes_resources_init_outputs_venvs_and_gitignored_paths() {
    let dir = tempdir().unwrap();
    write(dir.path(), ".gitignore", "ignored/\n");
    write(
        dir.path(),
        "main.robot",
        "*** Test Cases ***\nMain\n    No Operation\n",
    );
    for path in [
        ".venv/no.robot",
        "venv/no.robot",
        "target/no.robot",
        "node_modules/no.robot",
        "__pycache__/no.robot",
        "results/no.robot",
        "_private/no.robot",
        "ignored/no.robot",
    ] {
        write(dir.path(), path, "*** Test Cases ***\nIgnored\n    Fail\n");
    }
    write(
        dir.path(),
        "resource.robot",
        "*** Keywords ***\nHelper\n    No Operation\n",
    );
    write(
        dir.path(),
        "__init__.robot",
        "*** Settings ***\nTest Tags    root\n",
    );
    assert_eq!(discover(dir.path(), true).unwrap().tests.len(), 1);
    assert_eq!(discover(dir.path(), false).unwrap().tests.len(), 2);
}

#[test]
fn suites_behind_symbolic_links_are_reported_as_left_out() {
    let dir = tempdir().unwrap();
    let suite = "*** Test Cases ***\nOne\n    No Operation\n";
    write(dir.path(), "project/real.robot", suite);
    write(dir.path(), "project/sub/a.robot", suite);
    write(dir.path(), "shared/deep/more.robot", suite);
    write(dir.path(), "data/table.csv", "a,b\n");
    write(dir.path(), "data/common.resource", "*** Keywords ***\n");
    let root = dir.path().join("project");
    let link = |target: &str, name: &str| {
        common::symlink(&dir.path().join(target), &root.join(name));
    };
    link("shared", "shared");
    link("shared/deep/more.robot", "more.robot");
    // None of these holds a suite that is missing from the list.
    link("data", "data");
    link("data/common.resource", "common.resource");
    link("project", "itself");
    link("shared", "_private");
    link("nowhere", "broken");
    let project = discover(&root, true).unwrap();
    assert_eq!(project.tests.len(), 2);
    let root = robotrun_core::dirs::canonicalize(&root).unwrap();
    let left_out = |name: &str| {
        format!(
            "{} is a symbolic link, which RobotRun does not follow: its tests are left out",
            root.join(name).display()
        )
    };
    assert_eq!(
        project.warnings,
        [left_out("more.robot"), left_out("shared")]
    );
}

#[test]
fn opening_a_file_does_not_inherit_initializers_above_root() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "__init__.robot",
        "*** Settings ***\nTest Tags    excluded\n",
    );
    write(
        dir.path(),
        "my suite.robot",
        "*** Settings ***\nName    Custom Suite\n*** Test Cases ***\nTest\n    No Operation\n",
    );
    let project = discover(&dir.path().join("my suite.robot"), true).unwrap();
    assert_eq!(project.tests[0].suite_name, "Custom Suite");
    assert!(project.tests[0].tags.is_empty());
}

#[test]
fn flags_dynamic_metadata_and_duplicate_normalized_identities() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Settings ***\nTest Tags    ${DYNAMIC}\n*** Test Cases ***\nSame Name\n    No Operation\nsame_name\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert!(project.tests[0].dynamic_metadata);
    assert!(
        project
            .warnings
            .iter()
            .any(|w| w.contains("duplicate normalized"))
    );
    assert_ne!(project.tests[0].id, project.tests[1].id);
}

#[test]
fn cache_refreshes_changed_and_deleted_files() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Test Cases ***\nOld\n    No Operation\n",
    );
    let mut cache = DiscoveryCache::default();
    let initial = cache.discover(dir.path(), true).unwrap();
    assert_eq!(
        cache.discover(dir.path(), true).unwrap().tests[0].id,
        initial.tests[0].id
    );
    write(
        dir.path(),
        "a.robot",
        "*** Test Cases ***\nUpdated name\n    No Operation\n",
    );
    assert_eq!(
        cache.discover(dir.path(), true).unwrap().tests[0].name,
        "Updated name"
    );
    fs::remove_file(dir.path().join("a.robot")).unwrap();
    assert!(cache.discover(dir.path(), true).is_err());
}

#[test]
fn malformed_sections_are_diagnosed_and_non_suites_rejected() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "bad.robot",
        "*** Test Casess ***\nWrong\n    No Operation\n",
    );
    let error = discover(dir.path(), true).unwrap_err().to_string();
    assert!(error.contains("unsupported section"));
    write(dir.path(), "bad.txt", "not Robot");
    assert!(discover(&dir.path().join("bad.txt"), true).is_err());
}

#[test]
fn ignored_initializers_still_contribute_native_root_context() {
    let dir = tempdir().unwrap();
    write(dir.path(), ".gitignore", "__init__.robot\n");
    write(
        dir.path(),
        "__init__.robot",
        "*** Settings ***\nName    Native Root\nTest Tags    inherited\n",
    );
    write(
        dir.path(),
        "a.robot",
        "*** Test Cases ***\nTest\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.tests[0].suite_name, "Native Root.A");
    assert_eq!(project.tests[0].tags, ["inherited"]);
}

#[test]
fn selection_identity_survives_line_insertion_and_tag_removal_precedes_addition() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Settings ***\nTest Tags    old\n*** Test Cases ***\nTest\n    [Tags]    -old    old    \\-literal\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.tests[0].tags, ["-literal", "old"]);
    let id = project.tests[0].id.clone();
    write(
        dir.path(),
        "a.robot",
        "# inserted\n*** Settings ***\nTest Tags    old\n*** Test Cases ***\nTest\n    [Tags]    -old    old    \\-literal\n    No Operation\n",
    );
    assert_eq!(discover(dir.path(), true).unwrap().tests[0].id, id);
}

#[test]
fn pipe_literals_and_robot_suite_title_casing_match_native_rules() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "01__my-suite.robot",
        "| *** Test Cases *** |\n| Literal pipe \\| test |\n| | [Tags] | a|b |\n| | Log | hello |\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert!(project.tests[0].suite_name.ends_with("My-Suite"));
    assert_eq!(project.tests[0].name, "Literal pipe \\| test");
    assert_eq!(project.tests[0].tags, ["a|b"]);
}

#[test]
fn tags_override_default_tags_and_support_glob_removals() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Settings ***\nTest Tags    Smoke_One    Smoke-Two    keep\nDefault Tags    default\n*** Test Cases ***\nEmpty Local\n    [Tags]\n    No Operation\nRemoval\n    [Tags]    -smoke*    extra\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert!(!project.tests[0].tags.contains(&"default".into()));
    assert_eq!(project.tests[1].tags, ["extra", "keep"]);
}

/// Pasted text brings no-break and ideographic spaces; Robot separates cells
/// at any two whitespace characters, and keeps one space before a name.
const UNUSUAL_SPACES: &str = "*** Test Cases ***\n\
    No Break\n\u{a0}\u{a0}\u{a0}\u{a0}[Tags]\u{a0}\u{a0}nbsp\n\u{a0} \u{a0}No Operation\n\
    Wide\u{3000}\u{3000}[Tags]\u{3000}\u{3000}wide\n    No Operation\n\
    \x20One Space Before\n    No Operation\n\
    One\u{a0}Kept\n    No Operation\n";

/// Robot takes the first of a repeated setting and reports the others.
const REPEATED_SETTINGS: &str = "*** Settings ***\nTest Tags    first\nTest Tags    second\n\
    testtags    third\nTest Setup    First Setup\nTest Setup    Second Setup\n\
    *** Test Cases ***\nRepeated\n    [Tags]    a\n    [Tags]    b\n    [Timeout]    1 second\n\
    \x20   [Timeout]    2 seconds\n    No Operation\n";

#[test]
fn unusual_spaces_separate_cells_as_robot_does() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.robot", UNUSUAL_SPACES);
    let project = discover(dir.path(), true).unwrap();
    let names: Vec<_> = project.tests.iter().map(|test| &test.name).collect();
    assert_eq!(
        names,
        ["No Break", "Wide", " One Space Before", "One\u{a0}Kept"]
    );
    assert_eq!(project.tests[0].tags, ["nbsp"]);
    assert_eq!(project.tests[1].tags, ["wide"]);
}

#[test]
fn only_the_first_of_a_repeated_setting_counts() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.robot", REPEATED_SETTINGS);
    let project = discover(dir.path(), true).unwrap();
    let test = &project.tests[0];
    assert_eq!(test.tags, ["a", "first"]);
    assert_eq!(test.setup.as_deref(), Some("First Setup"));
    assert_eq!(test.timeout.as_deref(), Some("1 second"));
}

#[test]
fn a_header_robot_does_not_know_holds_no_tests() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "***TestCases***\nOne\n    No Operation\n",
    );
    let error = discover(dir.path(), true).unwrap_err().to_string();
    assert!(error.contains("unsupported section"), "{error}");
}

#[test]
fn static_discovery_matches_robot_7_parser_model() {
    let Ok(python) = std::env::var("ROBOTRUN_TEST_PYTHON") else {
        return;
    };
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "__init__.robot",
        "*** Settings ***\nName    Root\nTest Tags    inherited\nTest Setup    Parent Setup\n",
    );
    write(
        dir.path(),
        "01__my-suite.robot",
        "*** Settings ***\nTest Tags    all    Smoke\nDefault Tags    default\nTest Timeout    3 seconds\n*** Test Cases ***\nFirst\n    [Documentation]    first line\n    ...    second line\n    [Tags]    -Smoke    own\n    No Operation\nSecond\n    No Operation\n",
    );
    write(
        dir.path(),
        "nested/__init__.robot",
        "*** Settings ***\nTest Tags    child\nTest Setup    Child Setup\nTest Teardown    Cleanup\n",
    );
    write(
        dir.path(),
        "nested/pipe.robot",
        "| *** Test Cases *** |\n| Pipe Test |\n| | [Tags] | other |\n| | No Operation |\n",
    );
    write(dir.path(), "nested/name_rows.robot", NAME_ROWS);
    write(dir.path(), "nested/name_rows_pipe.robot", NAME_ROWS_PIPE);
    write(
        dir.path(),
        "nested/data.robot",
        "*** Settings ***\nTest Template    Should Be Equal\n*** Test Cases ***    VALUE    EXPECTED\nSame    a    a\nTagged    [Tags]    row\n    b    b\n",
    );
    write(dir.path(), "nested/spaces.robot", UNUSUAL_SPACES);
    write(dir.path(), "nested/repeated.robot", REPEATED_SETTINGS);
    write(
        dir.path(),
        "nested/indented_header.robot",
        "*** Test Cases ***\nOne\n    No Operation\n *** Settings ***\nTwo\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
    let mut actual: Vec<String> = project
        .tests
        .iter()
        .map(|test| {
            let mut tags = test.tags.clone();
            tags.sort();
            [
                format!("{}.{}", test.suite_name, test.name),
                tags.join(","),
                test.setup.clone().unwrap_or_default(),
                test.teardown.clone().unwrap_or_default(),
                test.timeout.clone().unwrap_or_default(),
                test.documentation.replace('\n', "\\n"),
            ]
            .join("\u{1f}")
        })
        .collect();
    actual.sort();
    let output = std::process::Command::new(python).args(["-c", r#"
import sys
from robot.running import TestSuiteBuilder
suite = TestSuiteBuilder(included_extensions=('.robot',)).build(sys.argv[1])
def visit(suite):
    for test in suite.tests:
        print('\x1f'.join([test.longname, ','.join(sorted(test.tags)), test.setup.name or '', test.teardown.name or '', test.timeout or '', test.doc.replace('\n', '\\n')]))
    for child in suite.suites:
        visit(child)
visit(suite)
"#]).arg(dir.path()).env("PYTHONIOENCODING", "utf-8").output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut expected: Vec<_> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    expected.sort();
    assert_eq!(actual, expected);
}

#[test]
fn tag_index_merges_equivalent_spellings_across_tests() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Test Cases ***\nOne\n    [Tags]    Smoke_Test\n    No Operation\nTwo\n    [Tags]    smoketest\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.tags.len(), 1);
    assert_eq!(project.tags["Smoke_Test"], [0, 1]);
}

#[test]
fn directory_stamps_track_initializers_without_output_directory_churn() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Test Cases ***\nOne\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    let before = robotrun_core::discovery::directory_signature(dir.path()).unwrap();
    fs::create_dir(dir.path().join(".robotrun")).unwrap();
    assert_eq!(
        robotrun_core::discovery::directory_signature(dir.path()).unwrap(),
        before
    );
    write(
        dir.path(),
        "__init__.robot",
        "*** Settings ***\nTest Tags    new\n",
    );
    assert_ne!(
        robotrun_core::discovery::directory_signature(dir.path()).unwrap(),
        before
    );
    assert!(
        project
            .source_stamps
            .iter()
            .any(|(path, modified, signature)| path == &project.root
                && modified.is_none()
                && *signature == before)
    );
}

#[test]
fn tag_removal_character_classes_treat_brackets_and_ranges_correctly() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Settings ***\nTest Tags    ]    -    b    keep\n*** Test Cases ***\nOne\n    [Tags]    -[]]    -[a-c]\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.tests[0].tags, ["-", "keep"]);
}

#[test]
fn escaped_identities_are_preserved_for_safe_execution_rejection() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Settings ***\nName    Suite \\x41\nTest Tags    \\u03B1\n*** Test Cases ***\nTest \\x41\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert!(project.tests[0].suite_name.ends_with("Suite \\x41"));
    assert_eq!(project.tests[0].name, "Test \\x41");
    assert!(project.tests[0].dynamic_metadata);
    assert_eq!(project.tests[0].tags, ["α"]);
}

#[test]
fn escaped_tags_are_removed_before_runtime_unescaping() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Settings ***\nTest Tags    \\x41    B    C\n*** Test Cases ***\nKeep Escaped\n    [Tags]    -A    -BORC\n    No Operation\nRemove Escaped\n    [Tags]    -\\x41\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.tests[0].tags, ["A"]);
    assert_eq!(project.tests[1].tags, ["B", "C"]);
}

#[test]
fn continuation_lines_can_cross_blank_lines_and_comments() {
    let dir = tempdir().unwrap();
    write(
        dir.path(),
        "a.robot",
        "*** Settings ***\nTest Tags    all\n# setting comment\n...    inherited\n*** Test Cases ***\nOne\n    [Tags]    own\n    # tag comment\n\n    ...    extra\n    No Operation\n",
    );
    let project = discover(dir.path(), true).unwrap();
    assert_eq!(project.tests[0].tags, ["all", "extra", "inherited", "own"]);
}

/// Settings and other content on test-name rows; also compared with Robot itself.
const NAME_ROWS: &str = "\
*** Test Cases ***
Tagged    [Tags]    smoke
...    more

# comment
    ...    last
    [Documentation]    below
    Log    hi
Documented    [Documentation]    first
    ...    second
    [Tags]    below
    Log    hi
Prepared    [Setup]    Prepare
    [Teardown]    Clean Up
    Log    hi
Cleaned    [Teardown]    Clean Up
    Log    hi
Timed    [Timeout]    1 min
    Log    hi
Templated    [Template]    Should Be Equal
    a    a
Keyword call    Log    [Tags]
...    [Tags]    argument
Literal dots    ...    [Tags]    argument
Commented    # [Tags]    comment
    [Tags]    real
    Log    hi
";

const NAME_ROWS_PIPE: &str = "\
| *** Test Cases *** |
| Tagged | [Tags] | smoke |
| ...    | more   |
|        | Log    | hi |
| Documented | [Documentation] | first |
|            | ...             | second |
|            | Log             | hi |
| Keyword call | Log | [Tags] |
| Empty cell |  | [Tags] | argument |
";

#[test]
fn settings_on_test_name_rows_apply_like_indented_ones() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.robot", NAME_ROWS);
    let project = discover(dir.path(), true).unwrap();
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
    let test = |name: &str| project.tests.iter().find(|t| t.name == name).unwrap();
    assert_eq!(project.tests.len(), 9);

    let tagged = test("Tagged");
    assert_eq!(tagged.tags, ["last", "more", "smoke"]);
    assert_eq!(tagged.documentation, "below");
    // The name row still starts the test, and its source is untouched.
    assert_eq!((tagged.start_line, tagged.end_line), (2, 8));
    assert!(
        tagged
            .source
            .starts_with("Tagged    [Tags]    smoke\n...    more\n")
    );
    assert!(tagged.source.ends_with("    Log    hi"));

    assert_eq!(test("Documented").documentation, "first\nsecond");
    assert_eq!(test("Documented").tags, ["below"]);
    assert_eq!(test("Prepared").setup.as_deref(), Some("Prepare"));
    assert_eq!(test("Prepared").teardown.as_deref(), Some("Clean Up"));
    assert_eq!(test("Cleaned").teardown.as_deref(), Some("Clean Up"));
    assert_eq!(test("Timed").timeout.as_deref(), Some("1 min"));
    assert_eq!(
        test("Templated").template.as_deref(),
        Some("Should Be Equal")
    );
    assert_eq!(test("Commented").tags, ["real"]);
}

#[test]
fn keyword_calls_on_test_name_rows_are_valid_and_set_nothing() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.robot", NAME_ROWS);
    let project = discover(dir.path(), true).unwrap();
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
    // Only the first cell after the name can be a setting.
    for name in ["Keyword call", "Literal dots"] {
        let test = project.tests.iter().find(|t| t.name == name).unwrap();
        assert!(test.tags.is_empty(), "{name}: {:?}", test.tags);
    }
}

#[test]
fn pipe_separated_test_name_rows_are_read() {
    let dir = tempdir().unwrap();
    write(dir.path(), "a.robot", NAME_ROWS_PIPE);
    let project = discover(dir.path(), true).unwrap();
    assert!(project.warnings.is_empty(), "{:?}", project.warnings);
    let names: Vec<_> = project.tests.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        ["Tagged", "Documented", "Keyword call", "Empty cell"]
    );
    assert_eq!(project.tests[0].tags, ["more", "smoke"]);
    assert_eq!(project.tests[1].documentation, "first\nsecond");
    assert!(project.tests[2].tags.is_empty());
    assert!(project.tests[3].tags.is_empty());
}

#[test]
fn templated_data_rows_give_no_warnings() {
    for header in [
        "*** Test Cases ***",
        "*** Test Cases ***    VALUE    EXPECTED",
    ] {
        let dir = tempdir().unwrap();
        write(
            dir.path(),
            "data.robot",
            &format!(
                "*** Settings ***\nTest Template    Should Be Equal\nTest Tags    data\n{header}\nPlain    a    a\nEmpty value    ${{EMPTY}}    ${{EMPTY}}\nWrapped    b\n...    b\n"
            ),
        );
        let project = discover(dir.path(), true).unwrap();
        assert!(project.warnings.is_empty(), "{:?}", project.warnings);
        let rows: Vec<_> = project
            .tests
            .iter()
            .map(|t| (t.name.as_str(), t.start_line, t.end_line))
            .collect();
        assert_eq!(
            rows,
            [("Plain", 5, 5), ("Empty value", 6, 6), ("Wrapped", 7, 8)]
        );
        for test in &project.tests {
            assert_eq!(test.tags, ["data"]);
            assert_eq!(test.template.as_deref(), Some("Should Be Equal"));
            assert!(!test.dynamic_metadata);
        }
    }
}

#[test]
fn robot_starts_at_the_deepest_directory_holding_every_suite_above_no_initializer() {
    const SUITE: &str = "*** Test Cases ***\nT\n    No Operation\n";
    let dir = tempdir().unwrap();
    let root = robotrun_core::dirs::canonicalize(dir.path())
        .unwrap()
        .join("repo");
    // Robot would list every file under these before running a test.
    write(&root, "target/debug/build/out.rs", "");
    write(&root, "venv/lib/site.py", "");
    write(&root, "my_project/tests/api/a.robot", SUITE);
    write(&root, "my_project/tests/ui/b.robot", SUITE);
    let project = discover(&root, true).unwrap();
    assert_eq!(
        project.robot_root,
        Some((
            root.join("my_project/tests"),
            "Repo.My Project.Tests".into()
        ))
    );
    for suite in &project.suites {
        assert!(suite.long_name.starts_with("Repo.My Project.Tests."));
    }

    // Starting below an initialization file would drop its settings.
    write(
        &root,
        "my_project/__init__.robot",
        "*** Settings ***\nTest Tags    inherited\n",
    );
    let project = discover(&root, true).unwrap();
    assert_eq!(
        project.robot_root,
        Some((root.join("my_project"), "Repo.My Project".into()))
    );
    fs::remove_file(root.join("my_project/__init__.robot")).unwrap();

    // The start directory's own initializer runs, and its Name is kept.
    write(
        &root,
        "my_project/tests/__init__.robot",
        "*** Settings ***\nName    Acceptance\n",
    );
    let project = discover(&root, true).unwrap();
    assert_eq!(
        project.robot_root,
        Some((
            root.join("my_project/tests"),
            "Repo.My Project.Acceptance".into()
        ))
    );

    // A suite at the root, or a root initializer, keeps Robot at the root.
    write(&root, "c.robot", SUITE);
    assert_eq!(discover(&root, true).unwrap().robot_root, None);
    fs::remove_file(root.join("c.robot")).unwrap();
    write(
        &root,
        "__init__.robot",
        "*** Settings ***\nTest Tags    all\n",
    );
    assert_eq!(discover(&root, true).unwrap().robot_root, None);
}
