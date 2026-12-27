//! Clipkit as a web server: the app core (`clipkit_app`) behind an HTTP API, and the built web UI. The contract is in
//! `docs/web-api.md`.

pub mod dispatch;
pub mod events;
pub mod files;
pub mod upload;

use std::net::IpAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use clipkit_engine::problem::{Code, Problem};
use dispatch::{Args, Backend};
use events::Broadcast;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_stream::wrappers::BroadcastStream;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};

/// The cookie the browser keeps the token in, once it opened `/?token=...`.
pub const COOKIE: &str = "clipkit_token";

/// The folders `GET /api/file` serves from, asked at every request (the export folder can be changed in Settings).
pub type Roots = Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

#[derive(Clone)]
pub struct AppState {
    pub backend: Arc<dyn Backend>,
    pub events: Arc<Broadcast>,
    /// When set, every request needs it (see [`authorize`]).
    pub token: Option<String>,
    pub ui_dir: PathBuf,
    pub roots: Roots,
    pub uploads: PathBuf,
    pub version: String,
    /// When set, the `Host` of a request must be one of these (the defence against a web page that points its own name at this
    /// machine). Used when listening on this machine only, with no token.
    pub allowed_hosts: Option<Vec<String>>,
    /// A reverse proxy in front sets `X-Forwarded-Proto` and `X-Forwarded-Host`: they may be believed (`--trust-proxy`).
    pub trust_proxy: bool,
    /// Origins that may call the API from another web page (none: no CORS headers at all).
    pub cors_origins: Vec<String>,
}

/// The folders the app's own files are served from.
pub fn default_roots() -> Roots {
    Arc::new(|| {
        let home = clipkit_engine::paths::home();
        vec![
            clipkit_engine::paths::videos_dir(),
            home.join("art"),
            home.join("pictures"),
            clipkit_app::uploads_dir(),
            clipkit_engine::settings::load().export_folder(),
            clipkit_engine::export::batch::movies_folder(),
        ]
    })
}

pub fn problem_response(problem: &Problem) -> Response {
    let status = StatusCode::from_u16(dispatch::status_of(problem)).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    (status, Json(problem)).into_response()
}

fn plain_problem(status: StatusCode, code: Code, message: &str) -> Response {
    (status, Json(Problem::new(code, message))).into_response()
}

pub fn router(state: AppState) -> Router {
    let index = state.ui_dir.join("index.html");
    let ui = ServeDir::new(&state.ui_dir).fallback(ServeFile::new(index));
    let mut router = Router::new()
        .route("/api/health", get(health))
        .route("/api/events", get(events_stream))
        .route("/api/file", get(files::serve))
        .route("/api/upload", post(upload::upload).layer(DefaultBodyLimit::disable()))
        .route("/api/cmd/{name}", post(command))
        .route("/api/{*rest}", any(|| async { plain_problem(StatusCode::NOT_FOUND, Code::NotFound, "There is no such address in the API.") }))
        .route(clipkit_instagram::REDIRECT_PATH, get(instagram_callback))
        .fallback_service(ui)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state.clone());
    if !state.cors_origins.is_empty() {
        let origins: Vec<HeaderValue> = state.cors_origins.iter().filter_map(|origin| origin.parse().ok()).collect();
        router = router.layer(CorsLayer::new().allow_origin(origins).allow_methods([Method::GET, Method::POST]).allow_headers([header::CONTENT_TYPE, header::AUTHORIZATION]).allow_credentials(true));
    }
    router
}

// ---- who may ask ----

fn host_of(authority: &str) -> &str {
    if let Some(rest) = authority.strip_prefix('[') {
        return rest.split(']').next().unwrap_or_default();
    }
    authority.rsplit_once(':').map_or(authority, |(host, port)| if port.chars().all(|c| c.is_ascii_digit()) { host } else { authority })
}

/// Whether the browser's own words say the request is from a page of another site: an `Origin` that is not this server's host.
fn cross_site(headers: &HeaderMap, cors_origins: &[String]) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|value| value.to_str().ok()) else { return false };
    if cors_origins.iter().any(|allowed| allowed == origin) {
        return false;
    }
    let their = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let ours = headers.get(header::HOST).and_then(|value| value.to_str().ok()).unwrap_or_default();
    their != ours
}

fn cookie_token(headers: &HeaderMap) -> Option<String> {
    let cookies = headers.get(header::COOKIE)?.to_str().ok()?;
    cookies.split(';').filter_map(|pair| pair.trim().split_once('=')).find(|(name, _)| *name == COOKIE).map(|(_, value)| value.to_string())
}

fn bearer_token(headers: &HeaderMap) -> Option<String> {
    headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(|token| token.trim().to_string())
}

/// Compares without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |left, (x, y)| left | (x ^ y)) == 0
}

/// Whether the request carries the token: `Authorization: Bearer`, or the cookie that `/?token=` sets. (The cookie alone is what
/// `EventSource` can send.)
pub fn authorize(state: &AppState, headers: &HeaderMap) -> bool {
    match &state.token {
        None => true,
        Some(token) => bearer_token(headers).is_some_and(|given| same(&given, token)) || cookie_token(headers).is_some_and(|given| same(&given, token)),
    }
}

fn query_token(request: &Request) -> Option<String> {
    request.uri().query()?.split('&').find_map(|pair| pair.strip_prefix("token=")).map(|token| token.to_string())
}

async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let headers = request.headers().clone();
    // The login's way back from Facebook is a plain page load from another site: it carries nothing, and only hands the answer on
    // to the waiting login, which checks its own secret.
    let callback = request.uri().path() == clipkit_instagram::REDIRECT_PATH;
    if callback {
        return next.run(request).await;
    }
    if let Some(allowed) = &state.allowed_hosts {
        let host = headers.get(header::HOST).and_then(|value| value.to_str().ok()).map(host_of).unwrap_or_default().to_ascii_lowercase();
        if !allowed.iter().any(|name| *name == host) {
            return plain_problem(StatusCode::FORBIDDEN, Code::BadInput, "This address is not the one Clipkit listens on.");
        }
    }
    if request.method() != Method::GET && request.method() != Method::HEAD && cross_site(&headers, &state.cors_origins) {
        return plain_problem(StatusCode::FORBIDDEN, Code::BadInput, "Another site may not ask this.");
    }
    if let Some(token) = &state.token {
        // `/?token=...`: the way in. The cookie is set, and the address is shown again without the token.
        if request.method() == Method::GET && !request.uri().path().starts_with("/api/") {
            if let Some(given) = query_token(&request) {
                if !same(&given, token) {
                    // Back to the page, which asks for the token again and says this one was not right (not a bare error page).
                    return Redirect::to("/?wrong_token=1").into_response();
                }
                let rest: Vec<&str> = request.uri().query().unwrap_or_default().split('&').filter(|pair| !pair.starts_with("token=")).collect();
                let to = if rest.is_empty() { request.uri().path().to_string() } else { format!("{}?{}", request.uri().path(), rest.join("&")) };
                let mut response = Redirect::to(&to).into_response();
                let cookie = format!("{COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age=31536000");
                response.headers_mut().insert(header::SET_COOKIE, HeaderValue::from_str(&cookie).expect("a cookie"));
                return response;
            }
        }
        // The page itself (the built UI: code and fonts, nothing of the person's) is shown to anyone, so that a browser with no token yet
        // gets the screen that asks for it and not a bare error. Everything that is the person's (`/api/...`) needs the token.
        let page = matches!(*request.method(), Method::GET | Method::HEAD) && !request.uri().path().starts_with("/api/");
        if !page && !authorize(&state, &headers) {
            let message = "A token is needed. Open the address with ?token=... once, or send Authorization: Bearer.";
            return plain_problem(StatusCode::UNAUTHORIZED, Code::NotSignedIn, message);
        }
    }
    next.run(request).await
}

// ---- the API ----

async fn health(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "ok": true, "version": state.version, "busy": state.backend.busy() }))
}

/// The address a request was made to, as the browser typed it (`https://host`): the proxy's word for the scheme and host only when it is
/// trusted. Without one, the scheme is `http`, which is all the server itself speaks.
pub fn origin_of(headers: &HeaderMap, trust_proxy: bool) -> Option<String> {
    let first = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).and_then(|value| value.split(',').next()).map(|value| value.trim().to_string()).filter(|value| !value.is_empty());
    let host = trust_proxy.then(|| first("x-forwarded-host")).flatten().or_else(|| headers.get(header::HOST).and_then(|value| value.to_str().ok()).map(str::to_string))?;
    let proto = trust_proxy.then(|| first("x-forwarded-proto")).flatten().filter(|proto| proto == "http" || proto == "https").unwrap_or_else(|| "http".into());
    Some(format!("{proto}://{host}"))
}

async fn command(State(state): State<AppState>, Path(name): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    if name.starts_with("instagram_") {
        if let Some(origin) = origin_of(&headers, state.trust_proxy) {
            state.backend.note_origin(&origin, state.trust_proxy);
        }
    }
    if clipkit_app::DESKTOP_ONLY.contains(&name.as_str()) {
        return (StatusCode::NOT_IMPLEMENTED, Json(dispatch::unavailable(&name))).into_response();
    }
    let args = if body.iter().all(u8::is_ascii_whitespace) {
        serde_json::Map::new()
    } else {
        match serde_json::from_slice::<Value>(&body) {
            Ok(Value::Object(map)) => map,
            Ok(Value::Null) => serde_json::Map::new(),
            Ok(_) => return problem_response(&Problem::new(Code::BadInput, "The body of a command is a JSON object of its arguments.")),
            Err(error) => return problem_response(&Problem::new(Code::BadInput, "The body of a command is not JSON.").detail(error.to_string())),
        }
    };
    match state.backend.call(&name, Args(args)).await {
        Some(Ok(value)) => Json(value).into_response(),
        Some(Err(problem)) => problem_response(&problem),
        None => problem_response(&Problem::new(Code::NotFound, "There is no such command.").detail(name)),
    }
}

async fn events_stream(State(state): State<AppState>) -> Response {
    let stream = BroadcastStream::new(state.events.subscribe()).filter_map(|message| async move {
        // A listener that fell behind misses the events it lagged over: the screen asks again when it looks.
        message.ok().map(|message| Ok::<_, std::convert::Infallible>(Event::default().event(message.name).data(message.data)))
    });
    let mut response = Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)).text("ping")).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response.headers_mut().insert("X-Accel-Buffering", HeaderValue::from_static("no"));
    response
}

/// Facebook's answer to the login: finished here, in the server. The page tells the person, and the tab that is open on Clipkit (a
/// `BroadcastChannel`) so that it refreshes.
async fn instagram_callback(State(state): State<AppState>, request: Request) -> Response {
    let query: std::collections::HashMap<String, String> = request
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .filter_map(|pair| pair.split_once('=').or(Some((pair, ""))))
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, value)| (percent_decode(name), percent_decode(value)))
        .collect();
    let backend = state.backend.clone();
    let page = tokio::task::spawn_blocking(move || backend.login_callback(&query)).await.ok().flatten();
    let page = page.unwrap_or(clipkit_instagram::service::LoginPage {
        status: 404,
        connected: false,
        title: "No login is waiting".into(),
        text: "Press Connect Instagram in Clipkit first.".into(),
    });
    let mut response = (StatusCode::from_u16(page.status).unwrap_or(StatusCode::OK), [(header::CONTENT_TYPE, "text/html; charset=utf-8")], login_page_html(&page)).into_response();
    response.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    response
}

/// The name of the `BroadcastChannel` the login page speaks to Clipkit's own tab on (the UI listens, see `bridge/http.ts`).
pub const LOGIN_CHANNEL: &str = "clipkit-instagram";

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn login_page_html(page: &clipkit_instagram::service::LoginPage) -> String {
    let ok = page.connected;
    format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content=\"width=device-width,initial-scale=1\"><title>Clipkit</title>\
<body style=\"font:16px -apple-system,sans-serif;max-width:32em;margin:15vh auto;padding:0 1em\"><h2>{}</h2><p>{}</p>\
<script>try{{var m={{type:\"instagram-login\",ok:{ok}}};new BroadcastChannel(\"{LOGIN_CHANNEL}\").postMessage(m);if(window.opener)window.opener.postMessage(m,\"*\");if({ok})setTimeout(function(){{window.close()}},1500)}}catch(e){{}}</script>",
        html_escape(&page.title),
        html_escape(&page.text),
    )
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' if bytes.get(at + 1..at + 3).is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)) => {
                out.push(u8::from_str_radix(std::str::from_utf8(&bytes[at + 1..at + 3]).unwrap_or("00"), 16).unwrap_or(b'?'));
                at += 2;
            }
            other => out.push(other),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether a name or address on the command line is this machine only.
pub fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.trim_matches(['[', ']']).parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}
