//! RobotRun as a desktop app: the `robotrun-web` server runs inside this
//! process on a free loopback port, and a native window (WKWebView on macOS,
//! WebKitGTK on Linux) shows its UI. Tauri's bundler turns it into a `.app`
//! and `.dmg`, or an `.rpm`, `.deb` and AppImage.
//!
//! The project comes from the command line, else the test suite opened last,
//! else a folder picker.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use robotrun_web::{OpenOptions, Running};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

/// The server, once started; taken on exit to shut it down.
#[derive(Default, Clone)]
struct Server(Arc<Mutex<Option<Running>>>);

fn main() {
    #[cfg(unix)]
    if let Some(path) = login_shell_path() {
        // Started from Finder, the Dock or a desktop launcher, the app gets a
        // minimal PATH without pyenv, Homebrew or ~/.local/bin: take the
        // user's login shell PATH so `robot` and Python resolve as in a terminal.
        // SAFETY: no other thread exists yet.
        unsafe { std::env::set_var("PATH", path) };
    }
    let server = Server::default();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(server.clone())
        .setup(|app| {
            let handle = app.handle().clone();
            // Dialogs block: they must not run on the main thread.
            std::thread::spawn(move || launch(handle));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("cannot start RobotRun");

    app.run(move |handle, event| match event {
        RunEvent::WindowEvent {
            label,
            event: WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            let active = (server.0.lock().unwrap().as_ref()).is_some_and(Running::run_active);
            if active {
                api.prevent_close();
                let handle = handle.clone();
                handle
                    .dialog()
                    .message("Closing RobotRun stops the active run. Its results so far are kept.")
                    .title("A run is still active")
                    .kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::OkCancelCustom(
                        "Stop and quit".into(),
                        "Keep running".into(),
                    ))
                    .show(move |quit| {
                        if quit {
                            handle.exit(0);
                        }
                    });
            }
        }
        RunEvent::Exit => {
            // Cancel and reap any run and let the project state save land.
            if let Some(running) = server.0.lock().unwrap().take() {
                tauri::async_runtime::block_on(running.shutdown());
            }
        }
        _ => {}
    });
}

/// Pick the project, start the server and open the window; on a project
/// that cannot be opened, say why and ask again.
fn launch(handle: tauri::AppHandle) {
    let mut choice = initial_project();
    loop {
        let Some((path, python)) = choice.take().or_else(|| pick_folder(&handle)) else {
            handle.exit(0);
            return;
        };
        let started = tauri::async_runtime::block_on(robotrun_web::start(
            &path,
            python,
            0,
            OpenOptions::default(),
        ));
        match started {
            Ok(running) => {
                let url = running.url.parse().expect("server URL");
                let title = format!("RobotRun — {}", running.project);
                handle.state::<Server>().0.lock().unwrap().replace(running);
                let window = WebviewWindowBuilder::new(&handle, "main", WebviewUrl::External(url))
                    .title(title)
                    .inner_size(1480.0, 920.0)
                    .min_inner_size(1040.0, 640.0)
                    .center()
                    .build();
                if let Err(error) = window {
                    handle
                        .dialog()
                        .message(format!("Cannot open a window: {error}"))
                        .kind(MessageDialogKind::Error)
                        .blocking_show();
                    handle.exit(1);
                }
                return;
            }
            Err(error) => {
                let retry = handle
                    .dialog()
                    .message(format!("{error:#}"))
                    .title(format!("Cannot open {}", path.display()))
                    .kind(MessageDialogKind::Error)
                    .buttons(MessageDialogButtons::OkCancelCustom(
                        "Choose another folder…".into(),
                        "Quit".into(),
                    ))
                    .blocking_show();
                if !retry {
                    handle.exit(1);
                    return;
                }
            }
        }
    }
}

/// `robotrun-desktop [PATH]`, else the last opened test suite.
fn initial_project() -> Option<(PathBuf, Option<PathBuf>)> {
    let arg = std::env::args_os()
        .skip(1)
        // macOS passes `-psn_…` to apps started from Finder on old systems.
        .find(|arg| !arg.to_string_lossy().starts_with("-psn"));
    match arg {
        Some(path) => Some((PathBuf::from(path), None)),
        None => robotrun_web::last_suite(),
    }
}

fn pick_folder(handle: &tauri::AppHandle) -> Option<(PathBuf, Option<PathBuf>)> {
    let folder = handle
        .dialog()
        .file()
        .set_title("Open a Robot Framework test folder")
        .blocking_pick_folder()?;
    Some((folder.into_path().ok()?, None))
}

/// The `PATH` of the user's login shell, when the app was not started from a
/// terminal (which already has it).
#[cfg(unix)]
fn login_shell_path() -> Option<String> {
    use std::io::IsTerminal;
    use std::process::{Command, Stdio};
    use std::time::Duration;
    if std::io::stdin().is_terminal() {
        return None;
    }
    const MARKER: &str = "__ROBOTRUN_ENV__";
    let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let child = Command::new(shell)
        .args(["-l", "-i", "-c", &format!("echo {MARKER}; /usr/bin/env")])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });
    let output = receiver.recv_timeout(Duration::from_secs(5)).ok()?.ok()?;
    path_from_env_dump(&String::from_utf8_lossy(&output.stdout), MARKER)
}

/// The `PATH=` line `env` printed after `marker`; shell startup noise before
/// the marker is ignored.
#[cfg(unix)]
fn path_from_env_dump(dump: &str, marker: &str) -> Option<String> {
    let (_, env) = dump.split_once(marker)?;
    env.lines()
        .find_map(|line| line.strip_prefix("PATH="))
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn login_shell_path_skips_startup_noise() {
        let dump = "PATH=/noise\nwelcome!\nMARK\nHOME=/h\nPATH=/opt/homebrew/bin:/usr/bin\n";
        assert_eq!(
            path_from_env_dump(dump, "MARK").as_deref(),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        assert_eq!(path_from_env_dump("PATH=/x\n", "MARK"), None);
        assert_eq!(path_from_env_dump("MARK\nPATH=\n", "MARK"), None);
    }
}
