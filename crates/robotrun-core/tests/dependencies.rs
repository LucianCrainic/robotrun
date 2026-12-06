//! Core must stay free of terminal and GUI toolkits (ADR 0001 §2 D1).
use std::{path::Path, process::Command};

const FORBIDDEN: [&str; 3] = ["ratatui", "crossterm", "clap"];

#[test]
fn core_has_no_ui_dependencies() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let output = Command::new(env!("CARGO"))
        .args([
            "tree",
            "-p",
            "robotrun-core",
            "-e",
            "normal",
            "--prefix",
            "none",
            "--offline",
        ])
        .current_dir(&workspace)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "cargo tree failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let names: Vec<&str> = stdout
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    assert!(names.contains(&"robotrun-core"), "{stdout}");
    let offenders: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| FORBIDDEN.contains(name) || name.starts_with("gpui"))
        .collect();
    assert!(
        offenders.is_empty(),
        "UI crates in robotrun-core: {offenders:?}"
    );
}
