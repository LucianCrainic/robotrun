//! RobotRun as a desktop app: the server (`robotrun_desktop::start`) runs
//! inside this process on a free loopback port, and a native window
//! (WKWebView on macOS, WebKitGTK on Linux, WebView2 on Windows) shows its UI.
//! Tauri's bundler turns it into a `.app` and `.dmg`, an `.rpm`, `.deb` and
//! AppImage, or a Windows installer.
//!
//! The project comes from the command line, else the test suite opened last;
//! without either the window opens on a welcome page where a test suite is
//! added (no dialog at launch).
// Without this, Windows opens a console window behind the app's.
#![cfg_attr(windows, windows_subsystem = "windows")]

use robotrun_desktop::{Initial, OpenOptions, PickRequest, Picker, Running};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};

/// The server, once started; taken on exit to shut it down.
#[derive(Default, Clone)]
struct Server(Arc<Mutex<Option<Running>>>);

fn main() {
    // On Windows this program also leads the runs it starts (ADR 0004 D2).
    robotrun_core::execution::run_helper();
    #[cfg(unix)]
    if let Some(path) = login_shell_path() {
        // Started from Finder, the Dock or a desktop launcher, the app gets a
        // minimal PATH without pyenv, Homebrew or ~/.local/bin: take the
        // user's login shell PATH so `robot` and Python resolve as in a terminal.
        // SAFETY: no other thread exists yet.
        unsafe { std::env::set_var("PATH", path) };
    }
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // WebKitGTK's DMABUF renderer aborts the whole app on a GL or GBM
        // failure of the host's Mesa stack, which is likely when a bundled
        // WebKitGTK meets another distribution's Mesa (the RHEL 9 packages)
        // and was reported as an instant crash on RHEL 9. Software
        // compositing is plenty for this UI. Set the variable to 0 to opt out.
        // SAFETY: no other thread exists yet.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    let server = Server::default();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(server.clone())
        .invoke_handler(tauri::generate_handler![
            fullscreen_state,
            set_fullscreen,
            set_zoom,
            open_artifact
        ])
        .setup(|app| {
            let handle = app.handle().clone();
            // Dialogs block: they must not run on the main thread.
            std::thread::spawn(move || launch(handle));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("cannot start RobotRun");

    // Closing leaves a run going unless the user chose to stop it (ADR 0003 D6).
    let stop_run = Arc::new(AtomicBool::new(false));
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
                let stop_run = stop_run.clone();
                handle
                    .dialog()
                    .message(
                        "The run can go on without the window: the next RobotRun reconnects \
                         to it and keeps its results. Or stop it now; its results so far are kept.",
                    )
                    .title("A run is still active")
                    .kind(MessageDialogKind::Warning)
                    .buttons(MessageDialogButtons::YesNoCancelCustom(
                        KEEP.into(),
                        STOP.into(),
                        "Cancel".into(),
                    ))
                    .show_with_result(move |result| {
                        let stop = match result {
                            MessageDialogResult::Yes => false,
                            MessageDialogResult::No => true,
                            MessageDialogResult::Custom(label) if label == KEEP => false,
                            MessageDialogResult::Custom(label) if label == STOP => true,
                            _ => return,
                        };
                        stop_run.store(stop, Ordering::Relaxed);
                        handle.exit(0);
                    });
            }
        }
        RunEvent::Exit => {
            // Stop or leave any run, and let the project state save land.
            if let Some(running) = server.0.lock().unwrap().take() {
                if stop_run.load(Ordering::Relaxed) {
                    tauri::async_runtime::block_on(running.shutdown());
                } else {
                    tauri::async_runtime::block_on(running.detach());
                }
            }
        }
        _ => {}
    });
}

const KEEP: &str = "Quit, keep it running";
const STOP: &str = "Stop and quit";

/// Start the server and open the window. The initial test suite opens in
/// the background, so the window shows at once; a suite that cannot be
/// opened is reported in the window, which then offers the saved suites.
fn launch(handle: tauri::AppHandle) {
    let initial = match initial_project() {
        Some((path, python)) => Initial::Background { path, python },
        None => Initial::Empty,
    };
    let options = OpenOptions {
        picker: Some(native_picker(handle.clone())),
        ..OpenOptions::default()
    };
    let started = tauri::async_runtime::block_on(robotrun_desktop::start(initial, 0, options));
    let running = match started {
        Ok(running) => running,
        Err(error) => {
            handle
                .dialog()
                .message(format!("{error:#}"))
                .title("Cannot start RobotRun")
                .kind(MessageDialogKind::Error)
                .blocking_show();
            handle.exit(1);
            return;
        }
    };
    let url = running.url.parse().expect("server URL");
    handle.state::<Server>().0.lock().unwrap().replace(running);
    let window = WebviewWindowBuilder::new(&handle, "main", WebviewUrl::External(url))
        .title(window_title())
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
}

/// Open a run's log or report in the default browser: the webview opens no
/// new window for a `target="_blank"` link.
#[tauri::command]
fn open_artifact(id: String, file: String, server: tauri::State<'_, Server>) -> Result<(), String> {
    let path = artifact_path(&id, &file)
        .ok_or_else(|| format!("not a run's log or report: {id}/{file}"))?;
    let url = {
        let server = server.0.lock().map_err(|error| error.to_string())?;
        let running = server.as_ref().ok_or("RobotRun's server is not running")?;
        format!("{}/{path}", running.url.trim_end_matches('/'))
    };
    open::that_detached(url).map_err(|error| error.to_string())
}

/// The server path of a run's log or report. Only those, of a run named as
/// RobotRun names them: the URL goes to the system's opener.
fn artifact_path(id: &str, file: &str) -> Option<String> {
    let page = matches!(file, "log.html" | "report.html");
    (page && robotrun_core::history::is_run_dir_name(id)).then(|| format!("runs/{id}/{file}"))
}

/// Full screen through the window: the Fullscreen API of WebKitGTK's webview
/// crashed the app on RHEL 9.
#[tauri::command]
fn fullscreen_state(window: tauri::WebviewWindow) -> Result<bool, String> {
    window.is_fullscreen().map_err(|error| error.to_string())
}

#[tauri::command]
fn set_fullscreen(window: tauri::WebviewWindow, fullscreen: bool) -> Result<(), String> {
    window
        .set_fullscreen(fullscreen)
        .map_err(|error| error.to_string())
}

/// The interface size (Settings → Text & display), as the webview's own zoom, so
/// the layout scales as a browser's zoom scales it.
#[tauri::command]
fn set_zoom(window: tauri::WebviewWindow, scale: f64) -> Result<(), String> {
    if !(0.5..=2.0).contains(&scale) {
        return Err(format!("interface size out of range: {scale}"));
    }
    window.set_zoom(scale).map_err(|error| error.to_string())
}

/// `RobotRun`, or `RobotRun Dev 0.2.0-dev+1411dd7` for a development build,
/// so its window is told apart from an installed release's.
fn window_title() -> String {
    use robotrun_core::build;
    if build::is_dev() {
        format!("RobotRun Dev {}", build::VERSION_LABEL)
    } else {
        "RobotRun".to_owned()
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
        None => robotrun_desktop::last_suite(),
    }
}

/// The system's file and folder chooser, for the UI's Browse buttons. The
/// host calls it off the async runtime; the dialog itself runs on the main
/// thread.
fn native_picker(handle: tauri::AppHandle) -> Picker {
    Picker::new(move |request: PickRequest| {
        let mut dialog = handle.dialog().file().set_title(request.title);
        if let Some(start) = request.start {
            dialog = dialog.set_directory(start);
        }
        let picked = if request.directory {
            dialog.blocking_pick_folder()
        } else {
            dialog.blocking_pick_file()
        };
        picked?.into_path().ok()
    })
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
    let mut command = Command::new(shell);
    robotrun_core::child_env::apply(&mut command);
    let child = command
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_runs_log_or_report_is_opened() {
        let run = "run-20261221-141216-0001";
        assert_eq!(
            artifact_path(run, "log.html").as_deref(),
            Some("runs/run-20261221-141216-0001/log.html")
        );
        assert!(artifact_path(run, "report.html").is_some());
        assert!(artifact_path(run, "output.xml").is_none());
        assert!(artifact_path(run, "../log.html").is_none());
        assert!(artifact_path("run-20261221/../../secret", "log.html").is_none());
        assert!(artifact_path("../report.html", "report.html").is_none());
    }

    #[cfg(unix)]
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
