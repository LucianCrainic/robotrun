//! `--init-config`, `--print-config` and configuration errors through the real
//! binary. Each test gets its own home and XDG directories, passed to the
//! child only.
use robotrun_core::config::DEFAULT_FILE;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

struct User {
    _temp: tempfile::TempDir,
    root: PathBuf,
}
impl User {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("home")).unwrap();
        Self { _temp: temp, root }
    }
    fn home(&self) -> PathBuf {
        self.root.join("home")
    }
    fn config_home(&self) -> PathBuf {
        self.root.join("xdg-config")
    }
    fn config_file(&self) -> PathBuf {
        self.config_home().join("robotrun").join("config.toml")
    }
    /// An empty directory: enough for the commands that need no project.
    fn empty_project(&self) -> PathBuf {
        let dir = self.root.join("empty");
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_robotrun"));
        command
            .args(args)
            .current_dir(&self.root)
            .env("HOME", self.home())
            .env("USERPROFILE", self.home())
            .env("XDG_CONFIG_HOME", self.config_home())
            .env("XDG_STATE_HOME", self.root.join("xdg-state"))
            .env_remove("CLICOLOR_FORCE");
        command
    }
    /// Exit code, stdout, stderr.
    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let output = self.command(args).output().unwrap();
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }
}
fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}
fn demo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/demo")
        .canonicalize()
        .unwrap()
}

#[test]
fn init_config_writes_the_default_file_and_refuses_to_overwrite_it() {
    let user = User::new();
    let path = user.config_file();
    let (code, stdout, stderr) = user.run(&["--init-config"]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    assert_eq!(stdout, format!("{}\n", path.display()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), DEFAULT_FILE);

    write(&path, "# mine\n");
    let (code, stdout, stderr) = user.run(&["--init-config"]);
    assert_eq!(code, Some(1));
    assert_eq!(stdout, "");
    assert_eq!(
        stderr.trim_end(),
        format!(
            "Error: {} already exists; pass --force to overwrite it",
            path.display()
        )
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\n");

    let (code, stdout, _) = user.run(&["--init-config", "--force"]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("{}\n", path.display()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), DEFAULT_FILE);
}
/// The written default file is the built-in defaults: `--print-config`
/// reads it back without error and shows the same values.
#[test]
fn print_config_reads_the_initialized_file_as_the_built_in_defaults() {
    let user = User::new();
    let project = user.empty_project();
    let project = project.to_str().unwrap();
    let (code, built_in, stderr) = user.run(&["--print-config", project]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    let (code, _, _) = user.run(&["--init-config"]);
    assert_eq!(code, Some(0));
    let (code, from_file, stderr) = user.run(&["--print-config", project]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    let header = format!("# {}\n", user.config_file().display());
    assert!(from_file.starts_with(&header), "{from_file}");
    let body = |text: &str| text.split_once('\n').unwrap().1.to_owned();
    assert_eq!(body(&from_file), body(&built_in));
}
#[test]
fn init_config_follows_config_and_home() {
    let user = User::new();
    // `--config` names the file; missing directories are created.
    let explicit = user.root.join("a").join("b").join("robotrun.toml");
    let (code, stdout, _) = user.run(&["--init-config", "--config", explicit.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, format!("{}\n", explicit.display()));
    assert_eq!(std::fs::read_to_string(&explicit).unwrap(), DEFAULT_FILE);
    // Without XDG_CONFIG_HOME the file goes under the home directory.
    let output = user
        .command(&["--init-config"])
        .env_remove("XDG_CONFIG_HOME")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0));
    let expected = user
        .home()
        .join(".config")
        .join("robotrun")
        .join("config.toml");
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{}\n", expected.display())
    );
    assert!(expected.is_file());
}
#[test]
fn print_config_shows_the_file_and_the_effective_values() {
    let user = User::new();
    let project = user.empty_project();
    let path = user.config_file();
    write(
        &path,
        "[history]\nkeep = 5\ndir = 'runs/{project}'\n[tui]\nicons = 'nerd'\n",
    );
    let (code, stdout, stderr) = user.run(&[
        "--print-config",
        "--accent",
        "cyan",
        "--variable",
        "A:1",
        project.to_str().unwrap(),
    ]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    assert!(
        stdout.starts_with(&format!("# {}\n[robot]\n", path.display())),
        "{stdout}"
    );
    let table: toml::Table = toml::from_str(&stdout).unwrap();
    assert_eq!(table["history"]["keep"].as_integer(), Some(5));
    // `{project}` is the project's name and 8 hex digits of its path's hash.
    let dir = table["history"]["dir"].as_str().unwrap();
    let prefix = project.join("runs").join("empty-");
    let hash = dir
        .strip_prefix(prefix.to_str().unwrap())
        .unwrap_or_default();
    assert!(
        hash.len() == 8 && hash.chars().all(|c| c.is_ascii_hexdigit()),
        "{dir}"
    );
    assert_eq!(table["robot"]["variables"][0].as_str(), Some("A:1"));
    assert_eq!(table["tui"]["icons"].as_str(), Some("nerd"));
    assert_eq!(table["tui"]["accent"].as_str(), Some("cyan"));
    assert_eq!(table["tui"]["split"].as_integer(), Some(42));

    std::fs::remove_file(&path).unwrap();
    let (code, stdout, _) = user.run(&["--print-config", project.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert!(
        stdout.starts_with(&format!(
            "# built-in defaults ({} does not exist)\n[robot]\n",
            path.display()
        )),
        "{stdout}"
    );
    let table: toml::Table = toml::from_str(&stdout).unwrap();
    assert_eq!(table["history"]["keep"].as_integer(), Some(100));
    assert_eq!(table["tui"]["icons"].as_str(), Some("unicode"));
}
#[test]
fn configuration_errors_name_file_line_and_key_and_exit_before_discovery() {
    let user = User::new();
    let path = user.config_file();
    for (text, location) in [
        (
            "[tui]\nicons = 'nerd'\nbogus = 1\n",
            "3: [tui].bogus: unknown field `bogus`",
        ),
        (
            "\n[history]\nkeep = 'all'\n",
            "3: [history].keep: invalid type: string \"all\"",
        ),
    ] {
        write(&path, text);
        // The demo project would open the TUI if loading went on.
        let (code, stdout, stderr) = user.run(&[demo().to_str().unwrap()]);
        assert_eq!(code, Some(1), "{stderr}");
        assert_eq!(stdout, "");
        let expected = format!("Error: Invalid configuration {}:{location}", path.display());
        assert!(stderr.starts_with(&expected), "{stderr:?} vs {expected:?}");
        // `--print-config` reports the same error.
        let (code, _, stderr) = user.run(&["--print-config", demo().to_str().unwrap()]);
        assert_eq!(code, Some(1));
        assert!(stderr.starts_with(&expected), "{stderr}");
    }
}
#[test]
fn a_project_robotrun_toml_is_ignored() {
    let user = User::new();
    let project = user.root.join("project");
    write(
        &project.join("suite.robot"),
        "*** Test Cases ***\nOnly\n    No Operation\n",
    );
    // The old flat format would be an error in the global file.
    write(
        &project.join("robotrun.toml"),
        "robot = 'old-robot'\noutput_dir = 'old'\n",
    );
    let (code, stdout, stderr) = user.run(&["--print-config", project.to_str().unwrap()]);
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    let table: toml::Table = toml::from_str(&stdout).unwrap();
    assert_eq!(table["robot"]["command"].as_str(), Some("robot"));
    let (code, stdout, _) = user.run(&["--list", project.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert!(stdout.contains("Only"), "{stdout}");
    // Passing it explicitly reads it, as the new format requires.
    let (code, _, stderr) = user.run(&[
        "--print-config",
        "--config",
        project.join("robotrun.toml").to_str().unwrap(),
        project.to_str().unwrap(),
    ]);
    assert_eq!(code, Some(1));
    assert!(
        stderr.contains("robotrun.toml:2: output_dir: unknown field"),
        "{stderr}"
    );
}

/// A configuration error under a real terminal exits before the terminal is
/// set up: no alternate screen, no raw mode left behind.
#[cfg(unix)]
#[test]
fn a_bad_tui_key_fails_before_any_terminal_setup() {
    use std::{
        fs::File,
        io::Read,
        os::fd::{AsRawFd, FromRawFd},
        process::Stdio,
        time::{Duration, Instant},
    };
    let user = User::new();
    let path = user.config_file();
    write(&path, "[tui]\nlayout = 'split'\nsplitt = 40\n");
    let (mut master_fd, mut slave_fd) = (0, 0);
    let mut size = libc::winsize {
        ws_row: 24,
        ws_col: 100,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    assert_eq!(
        unsafe {
            libc::openpty(
                &mut master_fd,
                &mut slave_fd,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut size,
            )
        },
        0
    );
    let mut master = unsafe { File::from_raw_fd(master_fd) };
    let slave = unsafe { File::from_raw_fd(slave_fd) };
    // Keep both ends out of children other tests spawn meanwhile (openpty
    // does not set close-on-exec); the read below must not block either.
    for fd in [master.as_raw_fd(), slave.as_raw_fd()] {
        assert_ne!(
            unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) },
            -1
        );
    }
    assert_ne!(
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) },
        -1
    );
    let termios = |file: &File| {
        let mut termios = unsafe { std::mem::zeroed::<libc::termios>() };
        assert_eq!(
            unsafe { libc::tcgetattr(file.as_raw_fd(), &mut termios) },
            0
        );
        termios.c_lflag & (libc::ICANON | libc::ECHO)
    };
    let cooked = termios(&slave);
    let mut child = user
        .command(&[demo().to_str().unwrap()])
        .env("TERM", "xterm-256color")
        .stdin(Stdio::from(slave.try_clone().unwrap()))
        .stdout(Stdio::from(slave.try_clone().unwrap()))
        .stderr(Stdio::from(slave.try_clone().unwrap()))
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            panic!("robotrun did not exit");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.code(), Some(1));
    assert_eq!(
        termios(&slave),
        cooked,
        "the terminal mode was never changed"
    );
    // Read while the slave is still open. Closing the last slave descriptor
    // first discards unread output on macOS (its close waits about a second
    // for a reader, then flushes), so the test used to see nothing when it
    // ran alone. Linux hands the output over asynchronously, so wait for
    // the message, then drain what follows it.
    let expected = format!(
        "Invalid configuration {}:3: [tui].splitt: unknown field `splitt`",
        path.display()
    );
    let mut output = Vec::new();
    let mut buffer = [0u8; 4096];
    let start = Instant::now();
    loop {
        match master.read(&mut buffer) {
            Ok(read @ 1..) => output.extend_from_slice(&buffer[..read]),
            _ if String::from_utf8_lossy(&output).contains(&expected) => break,
            _ if start.elapsed() > Duration::from_secs(5) => break,
            _ => std::thread::sleep(Duration::from_millis(10)),
        }
    }
    drop(slave);
    let output = String::from_utf8_lossy(&output);
    assert!(output.contains(&expected), "{output:?}");
    assert!(
        !output.contains("\u{1b}[?1049h"),
        "alternate screen: {output:?}"
    );
    assert!(!output.contains('\u{1b}'), "escape sequences: {output:?}");
}
