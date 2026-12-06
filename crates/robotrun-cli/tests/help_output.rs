//! Pin `--help` and invalid-value errors byte for byte against fixtures.
use std::{path::Path, process::Command};

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    // A Windows checkout may convert line endings; the binary prints `\n`.
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .replace("\r\n", "\n")
}
/// Run the binary without a terminal (so without colors).
fn run(args: &[&str]) -> (Option<i32>, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_robotrun"))
        .args(args)
        .env_remove("CLICOLOR_FORCE")
        .output()
        .unwrap();
    // clap names the binary after argv[0], which carries `.exe` on Windows.
    let text = |bytes: Vec<u8>| {
        String::from_utf8(bytes)
            .unwrap()
            .replace("robotrun.exe", "robotrun")
    };
    (
        output.status.code(),
        text(output.stdout),
        text(output.stderr),
    )
}

#[test]
fn help_output_is_unchanged() {
    let (code, stdout, stderr) = run(&["--help"]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, fixture("help.stdout"));
    assert_eq!(stderr, "");
}
#[test]
fn invalid_icons_error_is_unchanged() {
    let (code, stdout, stderr) = run(&["--icons", "bogus"]);
    assert_eq!(code, Some(2));
    assert_eq!(stdout, "");
    assert_eq!(stderr, fixture("icons-bogus.stderr"));
}
#[test]
fn misspelled_accent_error_suggests_the_value() {
    let (code, stdout, stderr) = run(&["--accent", "Cyan"]);
    assert_eq!(code, Some(2));
    assert_eq!(stdout, "");
    assert_eq!(stderr, fixture("accent-Cyan.stderr"));
}
