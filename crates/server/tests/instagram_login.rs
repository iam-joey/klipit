//! The Facebook login through the server's own routes, against the fake Meta: `GET /instagram/callback` finishes the login in this process.

use std::sync::{mpsc, Arc};

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use clipkit_engine::problem::Problem;
use clipkit_instagram::fake::FakeMeta;
use clipkit_instagram::graph::{Client, GraphSettings};
use clipkit_instagram::secrets::Memory;
use clipkit_instagram::service::{Instagram, LoginPage, WebLogin};
use clipkit_server::dispatch::{Args, Backend, Call};
use clipkit_server::events::Broadcast;
use clipkit_server::{origin_of, router, AppState};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

const APP: &str = "1234567890123456";
const SECRET: &str = "0123456789abcdef0123456789abcdef";

/// The core's Instagram commands, for this one Instagram; `opened` gets each login address the person's browser would be sent to.
struct Login {
    instagram: Arc<Instagram>,
    opened: std::sync::Mutex<mpsc::Sender<String>>,
}

impl Backend for Login {
    fn call<'a>(&'a self, name: &'a str, _args: Args) -> Call<'a> {
        Box::pin(async move {
            Some(match name {
                "instagram_status" => Ok(serde_json::to_value(self.instagram.status()).unwrap()),
                "instagram_connect" => {
                    let instagram = self.instagram.clone();
                    let opened = self.opened.lock().unwrap().clone();
                    tokio::task::spawn_blocking(move || {
                        let open = move |url: &str| -> anyhow::Result<()> {
                            opened.send(url.to_string()).unwrap();
                            Ok(())
                        };
                        instagram.connect(&Default::default(), &open).map(|accounts| json!({ "accounts": accounts.len() })).map_err(|error| Problem::of(&error))
                    })
                    .await
                    .unwrap()
                }
                _ => return None,
            })
        })
    }

    fn note_origin(&self, url: &str, trusted: bool) {
        self.instagram.note_origin(url, trusted);
    }

    fn login_callback(&self, query: &std::collections::HashMap<String, String>) -> Option<LoginPage> {
        Some(self.instagram.complete_login(query))
    }
}

struct Rig {
    app: Router,
    opened: mpsc::Receiver<String>,
    instagram: Arc<Instagram>,
    _fake: FakeMeta,
}

fn rig(token: Option<&str>, login: WebLogin) -> Rig {
    let fake = FakeMeta::start();
    let mut settings = GraphSettings::at("v23.0", &fake.base);
    settings.poll_every = std::time::Duration::from_millis(5);
    let file = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-server-ig-{}-{:?}.json", std::process::id(), std::thread::current().id())));
    let _ = std::fs::remove_file(&file);
    let instagram = Arc::new(Instagram::with(Client::new(settings), Arc::new(Memory::default()), file, false).with_web(login.clone()));
    instagram.save_app(APP, SECRET).unwrap();
    let (tx, opened) = mpsc::channel();
    let dir = std::env::temp_dir();
    let state = AppState {
        backend: Arc::new(Login { instagram: instagram.clone(), opened: std::sync::Mutex::new(tx) }),
        events: Arc::new(Broadcast::default()),
        token: token.map(str::to_string),
        ui_dir: dir.clone(),
        roots: Arc::new(Vec::new),
        uploads: dir,
        version: "1".into(),
        allowed_hosts: None,
        trust_proxy: login.trust_proxy,
        cors_origins: Vec::new(),
    };
    Rig { app: router(state), opened, instagram, _fake: fake }
}

fn https_login() -> WebLogin {
    WebLogin { public_url: Some("https://clipkit.example.com".into()), trust_proxy: false, port: 47830 }
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    (status, headers, String::from_utf8_lossy(&response.into_body().collect().await.unwrap().to_bytes()).into_owned())
}

fn connect_request() -> Request<Body> {
    Request::post("/api/cmd/instagram_connect").header(header::CONTENT_TYPE, "application/json").body(Body::from("{}")).unwrap()
}

fn param(url: &str, name: &str) -> String {
    url.split(['?', '&']).find_map(|pair| pair.strip_prefix(&format!("{name}="))).unwrap().to_string()
}

/// Starts a login and waits for the address the browser would be sent to.
async fn start_login(rig: &Rig) -> (tokio::task::JoinHandle<(StatusCode, axum::http::HeaderMap, String)>, String) {
    let app = rig.app.clone();
    let task = tokio::spawn(async move { send(&app, connect_request()).await });
    let url = tokio::task::block_in_place(|| rig.opened.recv_timeout(std::time::Duration::from_secs(5))).expect("the login address");
    (task, url)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_callback_route_finishes_the_login_without_a_token_and_the_page_tells_the_opener_tab() {
    let rig = rig(Some("secret-token"), https_login());
    // The command itself needs the token...
    assert_eq!(send(&rig.app, connect_request()).await.0, StatusCode::UNAUTHORIZED);
    let app = rig.app.clone();
    let with_token = Request::post("/api/cmd/instagram_connect").header(header::AUTHORIZATION, "Bearer secret-token").body(Body::empty()).unwrap();
    let task = tokio::spawn(async move { send(&app, with_token).await });
    let url = tokio::task::block_in_place(|| rig.opened.recv_timeout(std::time::Duration::from_secs(5))).unwrap();
    assert!(url.contains("redirect_uri=https%3A%2F%2Fclipkit.example.com%2Finstagram%2Fcallback"), "{url}");
    // ...Facebook's way back does not (it is a plain page load from another site).
    let state = param(&url, "state");
    let (status, headers, page) = send(&rig.app, Request::get(format!("/instagram/callback?code=FAKECODE&state={state}")).body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"));
    assert!(page.contains("Instagram is connected") && page.contains("BroadcastChannel(\"clipkit-instagram\")") && page.contains("ok:true"), "{page}");
    let (status, _, body) = task.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["accounts"], 2);
    assert_eq!(rig.instagram.accounts().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_state_is_refused_by_the_route_and_a_cancel_shows_a_not_connected_page() {
    let rig = rig(None, https_login());
    let (task, url) = start_login(&rig).await;
    let (status, _, page) = send(&rig.app, Request::get("/instagram/callback?code=FAKECODE&state=nope").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(page.contains("did not belong") && page.contains("ok:false"), "{page}");
    assert!(rig.instagram.accounts().is_empty());
    // The real one, but the person said no at Facebook.
    let state = param(&url, "state");
    let (status, _, page) = send(&rig.app, Request::get(format!("/instagram/callback?error=access_denied&error_description=The+user+denied&state={state}")).body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("Instagram was not connected") && page.contains("ok:false") && !page.contains("denied"), "{page}");
    let (status, _, body) = task.await.unwrap();
    assert!(status.is_client_error() || status.is_server_error(), "{status} {body}");
    assert!(body.contains("did not let Clipkit in"), "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn with_no_login_waiting_the_route_says_so_and_never_echoes_the_query() {
    let rig = rig(None, https_login());
    let (status, _, page) = send(&rig.app, Request::get("/instagram/callback?code=%3Cscript%3E&state=x").body(Body::empty()).unwrap()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(page.contains("No login is waiting") && !page.contains("<script>alert"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_http_on_a_remote_name_is_refused_as_a_problem_and_the_status_says_how_to_fix_it() {
    let http = WebLogin { public_url: Some("http://macmini.tail793269.ts.net:47820".into()), trust_proxy: false, port: 47830 };
    let rig = rig(None, http);
    let (status, _, body) = send(&rig.app, connect_request()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let problem: Value = serde_json::from_str(&body).unwrap();
    assert!(problem["message"].as_str().unwrap().contains("only accepts https") && problem["fix"].as_str().unwrap().contains("--public-url"), "{body}");
    assert!(rig.opened.try_recv().is_err(), "no browser tab was asked for");
    let (_, _, status) = send(&rig.app, Request::post("/api/cmd/instagram_status").body(Body::empty()).unwrap()).await;
    let status: Value = serde_json::from_str(&status).unwrap();
    assert_eq!(status["redirect_ok"], false);
    assert_eq!(status["redirect_url"], "http://macmini.tail793269.ts.net:47820/instagram/callback");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_public_url_a_trusted_proxys_headers_give_the_address_and_untrusted_ones_do_not() {
    let status_with = |rig: &Rig, host: &str, proto: Option<&str>| {
        let mut request = Request::post("/api/cmd/instagram_status").header(header::HOST, host);
        if let Some(proto) = proto {
            request = request.header("x-forwarded-proto", proto);
        }
        let app = rig.app.clone();
        let request = request.body(Body::empty()).unwrap();
        async move { serde_json::from_str::<Value>(&send(&app, request).await.2).unwrap() }
    };
    let trusting = rig(None, WebLogin { public_url: None, trust_proxy: true, port: 47830 });
    let seen = status_with(&trusting, "macmini.tail793269.ts.net", Some("https")).await;
    assert_eq!((seen["redirect_url"].as_str().unwrap(), seen["redirect_ok"].as_bool().unwrap()), ("https://macmini.tail793269.ts.net/instagram/callback", true));
    let plain = status_with(&trusting, "macmini.tail793269.ts.net:47820", None).await;
    assert_eq!((plain["redirect_url"].as_str().unwrap(), plain["redirect_ok"].as_bool().unwrap()), ("http://macmini.tail793269.ts.net:47820/instagram/callback", false));
    let not_trusting = rig(None, WebLogin { public_url: None, trust_proxy: false, port: 47830 });
    let seen = status_with(&not_trusting, "evil.example", Some("https")).await;
    assert_eq!(seen["redirect_url"], "http://localhost:47830/instagram/callback", "an untrusted header is not believed");
    assert_eq!(seen["redirect_ok"], false, "and a browser on another machine would be sent to its own localhost");
    assert_eq!(status_with(&not_trusting, "localhost:47830", None).await["redirect_ok"], true);
}

#[test]
fn origin_of_only_believes_forwarded_headers_when_told_to() {
    let mut headers = axum::http::HeaderMap::new();
    headers.insert(header::HOST, "127.0.0.1:47830".parse().unwrap());
    headers.insert("x-forwarded-host", "clip.example.com".parse().unwrap());
    headers.insert("x-forwarded-proto", "https, http".parse().unwrap());
    assert_eq!(origin_of(&headers, true).as_deref(), Some("https://clip.example.com"));
    assert_eq!(origin_of(&headers, false).as_deref(), Some("http://127.0.0.1:47830"));
    headers.insert("x-forwarded-proto", "javascript".parse().unwrap());
    assert_eq!(origin_of(&headers, true).as_deref(), Some("http://clip.example.com"));
}
