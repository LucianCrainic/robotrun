//! Robot's `log.html` and `report.html` inside the window.
//!
//! A native webview (WKWebView on macOS, WebView2 on Windows) is a child view
//! drawn above everything gpui paints, so the owner shows it only while the
//! Log tab is in front and no sheet is open, and hides it otherwise. On other
//! platforms (`SUPPORTED` is false) the Log tab is not offered and the Log
//! and Report buttons open the files in the browser instead.
use gpui::{AnyElement, App, Window};
use std::path::{Component, Path, PathBuf};

/// The custom scheme that serves run files to the webview. WKWebView will not
/// reliably load `file://` pages through a plain request; the scheme also
/// keeps the page from reading anything outside the history directory.
const SCHEME: &str = "robotrun-run";

/// Whether this build can show pages inside the window.
pub const SUPPORTED: bool = cfg!(any(target_os = "macos", target_os = "windows"));

/// Which Robot page the Log tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Log,
    Report,
}

/// The lazily created webview and the URL it shows.
#[derive(Default)]
pub struct LogView {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    view: Option<gpui::Entity<gpui_component::webview::WebView>>,
    url: Option<String>,
    error: Option<String>,
    /// The folder pages are served from; the webview outlives a project
    /// switch, so its request handler reads the current one.
    root: std::sync::Arc<std::sync::Mutex<PathBuf>>,
}

/// The URL under which the webview loads `path`.
pub fn page_url(path: &Path) -> String {
    let mut encoded = String::new();
    for component in path.components() {
        let part = match component {
            Component::Normal(part) => part.to_string_lossy(),
            // Windows drive prefixes (`C:`) travel as a segment of their own.
            Component::Prefix(prefix) => prefix.as_os_str().to_string_lossy(),
            Component::RootDir | Component::CurDir | Component::ParentDir => continue,
        };
        encoded.push('/');
        for byte in part.bytes() {
            if byte.is_ascii_alphanumeric() || b"-._~:".contains(&byte) {
                encoded.push(byte as char);
            } else {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    if cfg!(windows) {
        format!("http://{SCHEME}.localhost{encoded}")
    } else {
        format!("{SCHEME}://localhost{encoded}")
    }
}

/// The file a request path names, when it lies inside `root` (both are
/// canonicalized, so `..` and links cannot leave it).
pub fn resolve(request_path: &str, root: &Path) -> Option<PathBuf> {
    let bytes = request_path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = bytes.get(at + 1..at + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            decoded.push(u8::from_str_radix(hex, 16).ok()?);
            at += 3;
        } else {
            decoded.push(bytes[at]);
            at += 1;
        }
    }
    let decoded = String::from_utf8(decoded).ok()?;
    let path = if cfg!(windows) {
        // `/C:/runs/log.html` → `C:/runs/log.html`.
        PathBuf::from(decoded.trim_start_matches('/'))
    } else {
        PathBuf::from(decoded)
    };
    let file = path.canonicalize().ok()?;
    let root = root.canonicalize().ok()?;
    (file.starts_with(&root) && file.is_file()).then_some(file)
}

/// `Content-Type` by extension, for the pages Robot writes and what they link.
fn content_type(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css",
        "js" => "text/javascript",
        "json" => "application/json",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "txt" | "log" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

impl LogView {
    /// Why the webview could not be created, if it could not.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The URL currently loaded.
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// Show the page at `path`, serving files from `root` only (creating the
    /// webview on first use; loading only when the page changed, so it keeps
    /// its scroll position across redraws).
    pub fn show(&mut self, path: &Path, root: &Path, window: &mut Window, cx: &mut App) {
        let url = page_url(path);
        let url = url.as_str();
        if let Ok(mut served) = self.root.lock() {
            served.clone_from(&root.to_path_buf());
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            use gpui::AppContext as _;
            use gpui_component::webview::WebView;
            use wry::http::{Response, StatusCode, header::CONTENT_TYPE};
            if self.view.is_none() && self.error.is_none() {
                let root = self.root.clone();
                let serve = move |_: wry::WebViewId<'_>, request: wry::http::Request<Vec<u8>>| {
                    let root = root.lock().map(|root| root.clone()).unwrap_or_default();
                    let file = resolve(request.uri().path(), &root);
                    match file.and_then(|file| Some((std::fs::read(&file).ok()?, file))) {
                        Some((body, file)) => Response::builder()
                            .header(CONTENT_TYPE, content_type(&file))
                            .body(std::borrow::Cow::Owned(body)),
                        None => Response::builder()
                            .status(StatusCode::NOT_FOUND)
                            .body(std::borrow::Cow::Borrowed(&b"Not found"[..])),
                    }
                    .expect("static response parts are valid")
                };
                match wry::WebViewBuilder::new()
                    .with_custom_protocol(SCHEME.into(), serve)
                    .with_url(url)
                    .build_as_child(window)
                {
                    Ok(webview) => {
                        self.view = Some(cx.new(|cx| WebView::new(webview, window, cx)));
                        self.url = Some(url.to_owned());
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            if let Some(view) = &self.view {
                let load = self.url.as_deref() != Some(url);
                view.update(cx, |view, _| {
                    if load {
                        view.load_url(url);
                    }
                    if !view.visible() {
                        view.show();
                    }
                });
                self.url = Some(url.to_owned());
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        {
            let _ = (window, cx);
            self.url = Some(url.to_owned());
        }
    }

    /// Hide the native view (it would cover other tabs and sheets).
    pub fn hide(&mut self, cx: &mut App) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(view) = &self.view
            && view.read(cx).visible()
        {
            view.update(cx, |view, _| view.hide());
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = cx;
    }

    /// Load the current page again (a run rewrote the file).
    pub fn reload(&mut self, cx: &mut App) {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let (Some(view), Some(url)) = (&self.view, self.url.clone()) {
            view.update(cx, |view, _| view.load_url(&url));
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        let _ = cx;
    }

    /// The element that places the webview; `None` before it exists.
    pub fn element(&self) -> Option<AnyElement> {
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            use gpui::IntoElement as _;
            self.view.clone().map(|view| view.into_any_element())
        }
        #[cfg(not(any(target_os = "macos", target_os = "windows")))]
        None
    }
}

/// `file://` URL of a local page (for the browser).
pub fn file_url(path: &Path) -> String {
    format!("file://{}", path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_served_from_the_history_directory_only() {
        let root = tempfile::tempdir().unwrap();
        let run = root.path().join("run 1");
        std::fs::create_dir(&run).unwrap();
        let log = run.join("log.html");
        std::fs::write(&log, "<html></html>").unwrap();
        let outside = tempfile::NamedTempFile::new().unwrap();

        let url = page_url(&log);
        assert!(url.contains("run%201/log.html"), "{url}");
        let path = url.split_once("localhost").unwrap().1;
        assert_eq!(
            resolve(path, root.path()),
            Some(log.canonicalize().unwrap())
        );
        // Neither `..` nor another file escapes the root.
        let escape = format!("{}/../../{}", run.display(), outside.path().display());
        assert_eq!(resolve(&escape, root.path()), None);
        assert_eq!(
            resolve(&outside.path().display().to_string(), root.path()),
            None
        );
        assert_eq!(
            resolve(&run.display().to_string(), root.path()),
            None,
            "not a file"
        );
        assert_eq!(resolve("/%zz", root.path()), None);
        assert_eq!(content_type(&log), "text/html; charset=utf-8");
        assert_eq!(content_type(Path::new("x.bin")), "application/octet-stream");
    }
}
