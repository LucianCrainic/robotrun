//! Pin `--list` output for the demo project byte for byte against fixtures.
mod common;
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
    let mut command = Command::new(env!("CARGO_BIN_EXE_robotrun"));
    command
        .arg(&root)
        .arg("--list")
        .args(args)
        .current_dir(scratch.path());
    // Never the developer's configuration (a bad one would fail the listing).
    common::isolate(&mut command, &scratch.path().join("home"));
    let output = command.output().unwrap();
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

/// A test whose name and tag hold escapes: an OSC 52 that writes the
/// clipboard, a title change, a screen clear.
const HOSTILE: &str = "*** Test Cases ***\n\
    Evil \x1b]52;c;ZWNobyBwd25lZAo=\x07 name \x1b]0;PWNED\x07\n\
    \x20   [Tags]    t\x1b[2J\n\
    \x20   No Operation\n";

#[test]
fn piped_list_output_keeps_the_bytes_of_names_and_tags() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("evil.robot"), HOSTILE).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_robotrun"));
    command.arg(project.path()).arg("--list");
    common::isolate(&mut command, &project.path().join("home"));
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("Evil \x1b]52;c;ZWNobyBwd25lZAo=\x07 name \x1b]0;PWNED\x07\t"),
        "{stdout:?}"
    );
    assert!(stdout.ends_with("\tt\x1b[2J\n"), "{stdout:?}");
}

#[cfg(unix)]
#[test]
fn list_output_on_a_terminal_escapes_control_characters() {
    let project = tempfile::tempdir().unwrap();
    std::fs::write(project.path().join("evil.robot"), HOSTILE).unwrap();
    let home = project.path().join("home");
    let mut pty = common::Pty::open();
    let mut child = pty.spawn(&home, [project.path().as_os_str(), "--list".as_ref()]);
    let (status, raw) = pty.exit_output(&mut child, std::time::Duration::from_secs(10));
    assert!(status.success(), "{status:?}");
    let shown = String::from_utf8(raw).unwrap();
    assert!(
        !shown.contains('\x1b') && !shown.contains('\x07'),
        "{shown:?}"
    );
    assert!(
        shown.contains("Evil \\u{1b}]52;c;ZWNobyBwd25lZAo=\\u{7} name \\u{1b}]0;PWNED\\u{7}\t"),
        "{shown:?}"
    );
    assert!(shown.contains("\tt\\u{1b}[2J"), "{shown:?}");
}
