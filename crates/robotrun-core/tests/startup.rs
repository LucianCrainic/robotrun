use robotrun_core::{config::Config, model::Project, startup};
use std::path::Path;

#[tokio::test]
async fn discover_finds_the_demo_project() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/demo");
    let project = startup::discover(&root, true).await.unwrap();
    assert_eq!(
        project.root,
        robotrun_core::dirs::canonicalize(&root).unwrap()
    );
    assert_eq!(project.tests.len(), 11);
}
#[tokio::test]
async fn discover_rejects_a_project_without_executable_tests() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(
        temp.path().join("common.resource"),
        "*** Keywords ***\nK\n    No Operation\n",
    )
    .unwrap();
    // Discovery itself rejects an empty project before the startup check does.
    let error = startup::discover(temp.path(), true).await.unwrap_err();
    assert!(
        error.to_string().starts_with(&format!(
            "No executable Robot Framework tests found in {}.",
            robotrun_core::dirs::canonicalize(temp.path())
                .unwrap()
                .display()
        )),
        "{error:#}"
    );
}
#[tokio::test]
async fn discover_reports_a_missing_path() {
    let temp = tempfile::tempdir().unwrap();
    assert!(
        startup::discover(&temp.path().join("absent"), true)
            .await
            .is_err()
    );
}
#[tokio::test]
async fn failed_environment_probe_becomes_a_warning() {
    let config = Config {
        robot: "robotrun-nonexistent-engine-9c2a".into(),
        ..Default::default()
    };
    let mut project = Project {
        warnings: vec!["earlier".into()],
        ..Default::default()
    };
    startup::check_environment(&config, &mut project).await;
    assert_eq!(project.warnings.len(), 2);
    assert_eq!(project.warnings[0], "earlier");
    assert!(
        project.warnings[1].contains("Cannot launch"),
        "{:?}",
        project.warnings
    );
}
