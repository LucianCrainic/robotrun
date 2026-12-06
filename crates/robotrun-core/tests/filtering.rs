use robotrun_core::{
    filter::{Filter, parse},
    model::{Project, Test},
};

fn test(tags: &[&str]) -> Test {
    Test {
        name: "Valid Login".into(),
        suite_name: "Project.Auth".into(),
        path: "/tmp/project/tests/auth.robot".into(),
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        ..Test::default()
    }
}

#[test]
fn expressions_honor_boolean_precedence_and_grouping() {
    let t = test(&["smoke", "unstable"]);
    assert!(
        parse("smoke OR regression AND NOT unstable")
            .unwrap()
            .unwrap()
            .matches(&t.tags)
    );
    assert!(
        !parse("(smoke OR regression) AND NOT unstable")
            .unwrap()
            .unwrap()
            .matches(&t.tags)
    );
    assert!(parse("NOT NOT smoke").unwrap().unwrap().matches(&t.tags));
}

#[test]
fn tag_names_are_literal_normalized_and_quoted() {
    let t = test(&["Smoke_Test", "a*b", "AND", "tag with spaces", "x(y)"]);
    for input in ["smoketest", "a*b", "\"AND\"", "'tag with spaces'", "'x(y)'"] {
        assert!(parse(input).unwrap().unwrap().matches(&t.tags), "{input}");
    }
    assert!(!parse("a?b").unwrap().unwrap().matches(&t.tags));
}

#[test]
fn rejects_malformed_and_oversized_expressions() {
    for input in [
        "smoke regression",
        "AND smoke",
        "smoke OR",
        "()",
        "(smoke",
        "smoke)",
        "NOT",
        "'unfinished",
        "''",
        "smoke AND OR other",
    ] {
        assert!(parse(input).is_err(), "{input}");
    }
    assert!(parse(&format!("{}x{}", "(".repeat(70), ")".repeat(70))).is_err());
    assert!(parse(&vec!["x"; 1100].join(" OR ")).is_err());
    assert_eq!(parse("  ").unwrap(), None);
}

#[test]
fn all_browsing_fields_combine_without_affecting_selection() {
    let project = Project {
        tests: vec![test(&["smoke"]), test(&["unstable"])],
        ..Project::default()
    };
    let filter = Filter {
        search: "login".into(),
        suite: "auth".into(),
        directory: "project/tests".into(),
        expression: "smoke AND NOT unstable".into(),
    }
    .compile()
    .unwrap();
    assert_eq!(filter.matching(&project), vec![0]);
    assert_eq!(
        Filter::default().compile().unwrap().matching(&project),
        vec![0, 1]
    );
}
