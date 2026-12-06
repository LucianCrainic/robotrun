//! Pin `--list` output for the demo project byte for byte against fixtures.
use std::{path::Path, process::Command};

fn manifest() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}
fn fixture(name: &str) -> String {
    let path = manifest().join("tests/fixtures").join(name);
    // A Windows checkout may convert line endings; the binary prints `\n`.
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .replace("\r\n", "\n")
}
/// Replace the timing in `N tests in M suites; discovery 1.23 ms` with `{MS}`.
fn mask_discovery_time(stderr: &str) -> String {
    let mut lines: Vec<String> = stderr.lines().map(str::to_owned).collect();
    let last = lines.last_mut().expect("a summary line");
    let (head, tail) = last.rsplit_once("; discovery ").expect("a discovery time");
    let number = tail.strip_suffix(" ms").expect("milliseconds");
    let (whole, fraction) = number.split_once('.').expect("two decimals");
    assert!(
        !whole.is_empty()
            && whole.bytes().all(|b| b.is_ascii_digit())
            && fraction.len() == 2
            && fraction.bytes().all(|b| b.is_ascii_digit()),
        "unexpected discovery time {number:?}"
    );
    *last = format!("{head}; discovery {{MS}} ms");
    lines.iter().map(|line| format!("{line}\n")).collect()
}
fn list(args: &[&str], stdout_fixture: &str, stderr_fixture: &str) {
    let root = manifest()
        .join("../../examples/demo")
        .canonicalize()
        .unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_robotrun"))
        .arg(&root)
        .arg("--list")
        .args(args)
        .current_dir(scratch.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let root = root.to_string_lossy();
    let mut stdout = String::from_utf8(output.stdout)
        .unwrap()
        .replace(&*root, "{ROOT}");
    if cfg!(windows) {
        // Tolerate a verbatim `\\?\` prefix on either side, and `\` separators.
        stdout = stdout
            .replace(root.trim_start_matches(r"\\?\"), "{ROOT}")
            .replace('\\', "/");
    }
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(stdout, fixture(stdout_fixture));
    assert_eq!(mask_discovery_time(&stderr), fixture(stderr_fixture));
}

#[test]
fn demo_list_output_matches_the_fixture() {
    list(&[], "demo-list.stdout", "demo-list.stderr");
}

#[test]
fn demo_list_output_applies_tag_and_search_filters() {
    list(
        &["--tags", "smoke AND NOT unstable", "--search", "tc0"],
        "demo-list-filtered.stdout",
        "demo-list-filtered.stderr",
    );
}
