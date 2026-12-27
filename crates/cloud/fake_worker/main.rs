//! A stand-in for `clipkit-server`, for the gateway's tests: the same command line and environment, a token on every request, and a
//! few addresses that show what reached it. Not part of the product.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::body::Body;
use axum::extract::Request;
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use http_body_util::BodyExt;
use serde_json::json;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// What the real server does: every request needs `Authorization: Bearer <CLIPKIT_TOKEN>`; a state-changing one with an `Origin` that is
/// not this host is refused.
async fn guard(request: Request, next: Next) -> Response {
    let want = format!("Bearer {}", env("CLIPKIT_TOKEN"));
    let given = request.headers().get(header::AUTHORIZATION).and_then(|value| value.to_str().ok()).unwrap_or_default();
    if given != want {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "code": "not_signed_in", "message": "A token is needed." }))).into_response();
    }
    if request.method() != "GET" && request.headers().contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, "cross-site").into_response();
    }
    next.run(request).await
}

fn text(headers: &HeaderMap, name: &str) -> String {
    headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_string()
}

async fn whoami(headers: HeaderMap) -> Json<serde_json::Value> {
    Json(json!({
        "home": env("CLIPKIT_HOME"),
        "pid": std::process::id(),
        "mode": env("CLIPKIT_MODE"),
        "gateway": env("CLIPKIT_GATEWAY_URL"),
        "token": env("CLIPKIT_TOKEN"),
        "invite_codes_visible": std::env::var("CLIPKIT_INVITE_CODES").is_ok(),
        "operator_key": env("DEEPGRAM_API_KEY"),
        "cookie": text(&headers, "cookie"),
        "authorization": text(&headers, "authorization"),
        "host": text(&headers, "host"),
        "forwarded_host": text(&headers, "x-forwarded-host"),
        "forwarded_proto": text(&headers, "x-forwarded-proto"),
        "range": text(&headers, "range"),
    }))
}

/// A note in the home: what one user writes, no other can read.
async fn write_note(body: String) -> StatusCode {
    let path = std::path::Path::new(&env("CLIPKIT_HOME")).join("note.txt");
    if std::fs::write(path, body).is_ok() { StatusCode::OK } else { StatusCode::INTERNAL_SERVER_ERROR }
}

async fn read_note() -> Response {
    match std::fs::read_to_string(std::path::Path::new(&env("CLIPKIT_HOME")).join("note.txt")) {
        Ok(text) => text.into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Counts what arrives, chunk by chunk.
async fn upload(request: Request) -> Json<serde_json::Value> {
    let (mut bytes, mut chunks) = (0usize, 0usize);
    let mut body = request.into_body();
    while let Some(Ok(frame)) = body.frame().await {
        if let Some(data) = frame.data_ref() {
            bytes += data.len();
            chunks += 1;
        }
    }
    Json(json!({ "bytes": bytes, "chunks": chunks }))
}

/// One event now, then one every 100 ms, for as long as the browser listens.
async fn events() -> Response {
    let ticks = futures_util::stream::unfold(0u32, |at| async move {
        if at > 0 {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Some((Ok::<_, std::convert::Infallible>(format!("event: tick\ndata: {at}\n\n")), at + 1))
    });
    let mut response = Response::new(Body::from_stream(ticks));
    response.headers_mut().insert(header::CONTENT_TYPE, "text/event-stream".parse().unwrap());
    response.headers_mut().insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
    response
}

async fn die() -> StatusCode {
    tokio::spawn(async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        std::process::exit(3);
    });
    StatusCode::OK
}

static HITS: AtomicUsize = AtomicUsize::new(0);

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let value = |flag: &str| args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1)).cloned().unwrap_or_default();
    let (host, port) = (value("--host"), value("--port"));
    let app = Router::new()
        // "busy" like the real server's health: true while a file `busy` is in the home (a test puts it there).
        .route("/api/health", get(|| async { Json(json!({ "ok": true, "version": "fake", "busy": std::path::Path::new(&env("CLIPKIT_HOME")).join("busy").exists() })) }))
        .route("/api/whoami", get(whoami))
        .route("/api/hits", get(|| async { HITS.fetch_add(1, Ordering::SeqCst).to_string() }))
        .route("/api/note", post(write_note).get(read_note))
        .route("/api/upload", post(upload))
        .route("/api/events", get(events))
        .route("/api/die", post(die))
        .layer(middleware::from_fn(guard));
    let listener = tokio::net::TcpListener::bind(format!("{host}:{port}")).await.expect("the port");
    axum::serve(listener, app).await.expect("serve");
}
