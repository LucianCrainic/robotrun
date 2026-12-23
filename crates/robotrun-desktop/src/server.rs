//! HTTP + WebSocket front door: the bundled UI, the `/ws` session channel and
//! the artifacts (`log.html`, `report.html`) of history runs.
//!
//! The server runs Robot Framework on request, so it listens on loopback only
//! and refuses requests whose `Host` or `Origin` is not that loopback address
//! (a web page elsewhere cannot drive it, even through DNS rebinding).
use crate::host::{Outgoing, Request};
use axum::{
    Router,
    body::Body,
    extract::{
        Path as UrlPath, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{StatusCode, Uri, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::get,
};
use futures_util::{SinkExt, StreamExt};
use rust_embed::RustEmbed;
use std::path::{Component, Path, PathBuf};
use tokio::sync::{broadcast, mpsc, oneshot};

#[derive(RustEmbed)]
#[folder = "ui/dist/"]
struct Assets;

#[derive(Clone)]
pub struct AppState {
    pub host: mpsc::Sender<Request>,
    /// Hosts the server answers to, e.g. `127.0.0.1:7878` and `localhost:7878`.
    pub allowed_hosts: Vec<String>,
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/ws", get(ws))
        .route("/runs/{id}/{*file}", get(artifact))
        .route("/api/health", get(|| async { "ok" }))
        .route("/api/build", get(build))
        .fallback(asset)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// Loopback only: the `Host` must be ours and an `Origin`, when sent, too.
async fn guard(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: Next,
) -> Response {
    let headers = request.headers();
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !state.allowed_hosts.iter().any(|allowed| allowed == host) {
        return (StatusCode::FORBIDDEN, "unexpected Host").into_response();
    }
    if let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) {
        let origin_host = origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .unwrap_or(origin);
        if !state
            .allowed_hosts
            .iter()
            .any(|allowed| allowed == origin_host)
        {
            return (StatusCode::FORBIDDEN, "cross-origin request refused").into_response();
        }
    }
    next.run(request).await
}

async fn ws(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> Response {
    upgrade
        .max_message_size(1 << 20)
        .on_upgrade(move |socket| connection(socket, state.host))
}

async fn connection(socket: WebSocket, host: mpsc::Sender<Request>) {
    let (reply, hello) = oneshot::channel();
    if host.send(Request::Hello(reply)).await.is_err() {
        return;
    }
    let Ok((first, mut updates)) = hello.await else {
        return;
    };
    let (mut sink, mut stream) = socket.split();
    for message in first {
        if sink
            .send(Message::Text(message.as_ref().into()))
            .await
            .is_err()
        {
            return;
        }
    }
    let writer = async {
        loop {
            match updates.recv().await {
                Ok(message) => {
                    let message: Outgoing = message;
                    if sink
                        .send(Message::Text(message.as_ref().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                // Too slow to keep up: ask the browser to reconnect for a full state.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let _ = sink
                        .send(Message::Text(r#"{"type":"resync"}"#.into()))
                        .await;
                    break;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    };
    let reader = async {
        while let Some(Ok(message)) = stream.next().await {
            match message {
                Message::Text(text) => match serde_json::from_str(&text) {
                    Ok(message) => {
                        if host.send(Request::Client(message)).await.is_err() {
                            break;
                        }
                    }
                    Err(error) => eprintln!("robotrun-web: bad message: {error}"),
                },
                Message::Close(_) => break,
                _ => {}
            }
        }
    };
    tokio::select! {
        () = writer => {},
        () = reader => {},
    }
}

/// Which build serves the UI, so it can show the version and mark a
/// development build.
async fn build() -> axum::Json<serde_json::Value> {
    use robotrun_core::build;
    axum::Json(serde_json::json!({
        "version": build::VERSION,
        "label": build::VERSION_LABEL,
        "channel": build::CHANNEL.as_str(),
        "commit": build::COMMIT,
    }))
}

/// A file of a history run, by run id; never outside the run directory.
async fn artifact(
    State(state): State<AppState>,
    UrlPath((id, file)): UrlPath<(String, String)>,
) -> Response {
    let (reply, dir) = oneshot::channel();
    if state.host.send(Request::RunDir(id, reply)).await.is_err() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let Ok(Some(dir)) = dir.await else {
        return (StatusCode::NOT_FOUND, "No such run").into_response();
    };
    match resolve_inside(&dir, &file) {
        Some(path) => match tokio::fs::read(&path).await {
            Ok(bytes) => file_response(&path, bytes),
            Err(_) => (StatusCode::NOT_FOUND, "Not found").into_response(),
        },
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

/// `relative` under `dir`, refusing `..`, absolute parts and links out of it.
fn resolve_inside(dir: &Path, relative: &str) -> Option<PathBuf> {
    let relative = Path::new(relative);
    if !relative
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return None;
    }
    let dir = dir.canonicalize().ok()?;
    let path = dir.join(relative).canonicalize().ok()?;
    (path.starts_with(&dir) && path.is_file()).then_some(path)
}

fn file_response(path: &Path, bytes: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(bytes))
        .expect("valid response")
}

/// The bundled UI; unknown paths get `index.html` (single-page app).
async fn asset(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let (path, file) = match Assets::get(path) {
        Some(file) => (path, file),
        None => match Assets::get("index.html") {
            Some(file) => ("index.html", file),
            None => {
                return (
                    StatusCode::NOT_FOUND,
                    "The web UI is not built: run `pnpm build` in crates/robotrun-desktop",
                )
                    .into_response();
            }
        },
    };
    let mime = mime_guess::from_path(path).first_or_octet_stream();
    // Vite names bundles by content hash; only index.html must be revalidated.
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    Response::builder()
        .header(header::CONTENT_TYPE, mime.as_ref())
        .header(header::CACHE_CONTROL, cache)
        .body(Body::from(file.data.into_owned()))
        .expect("valid response")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifacts_stay_inside_the_run_directory() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run-1");
        std::fs::create_dir_all(&run).unwrap();
        std::fs::write(run.join("log.html"), "log").unwrap();
        std::fs::write(dir.path().join("secret.txt"), "no").unwrap();
        assert!(resolve_inside(&run, "log.html").is_some());
        assert!(resolve_inside(&run, "../secret.txt").is_none());
        assert!(resolve_inside(&run, "/etc/passwd").is_none());
        assert!(resolve_inside(&run, "missing.html").is_none());
    }

    #[tokio::test]
    async fn only_requests_from_our_own_loopback_address_are_served() {
        use std::io::{Read as _, Write as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (host, _requests) = mpsc::channel(1);
        let app = router(AppState {
            host,
            allowed_hosts: vec![address.to_string()],
        });
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        let status = move |headers: String| {
            tokio::task::spawn_blocking(move || {
                let mut stream = std::net::TcpStream::connect(address).unwrap();
                write!(
                    stream,
                    "GET /api/health HTTP/1.1\r\n{headers}Connection: close\r\n\r\n"
                )
                .unwrap();
                let mut response = String::new();
                stream.read_to_string(&mut response).unwrap();
                response.split(' ').nth(1).unwrap().to_owned()
            })
        };
        let ours = format!("Host: {address}\r\n");
        let with_origin = |origin: &str| format!("{ours}Origin: {origin}\r\n");
        assert_eq!(status(ours.clone()).await.unwrap(), "200");
        let same = with_origin(&format!("http://{address}"));
        assert_eq!(status(same).await.unwrap(), "200");
        let cross = with_origin("http://evil.example");
        assert_eq!(status(cross).await.unwrap(), "403");
        let rebound = "Host: evil.example\r\n".to_owned();
        assert_eq!(status(rebound).await.unwrap(), "403");
        server.abort();
    }

    #[tokio::test]
    async fn the_build_route_names_the_version_and_the_channel() {
        use robotrun_core::build as b;
        let axum::Json(body) = build().await;
        assert_eq!(body["version"], b::VERSION);
        assert_eq!(body["label"], b::VERSION_LABEL);
        assert_eq!(body["channel"], if b::is_dev() { "dev" } else { "release" });
        assert_eq!(body["commit"], b::COMMIT);
    }
}
