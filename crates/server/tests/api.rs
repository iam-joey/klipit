//! The web API's router, with a stand-in for the app core: nothing here starts the engine or calls any outside service.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use axum::Router;
use clipkit_engine::problem::{Code, Problem};
use clipkit_server::dispatch::{Args, Backend, Call};
use clipkit_server::events::Broadcast;
use clipkit_server::{router, AppState};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

/// A core that answers a few commands in set ways.
struct Fake;

impl Backend for Fake {
    fn call<'a>(&'a self, name: &'a str, args: Args) -> Call<'a> {
        Box::pin(async move {
            Some(match name {
                // Reads its argument the way the real commands do: `video_key` or `videoKey`.
                "echo" => args.get::<Option<String>>("video_key").map(|key| json!({ "video_key": key })),
                "nothing" => Ok(Value::Null),
                "bad" => Err(Problem::new(Code::BadInput, "Nope.").fix("Say it differently.")),
                "busy" => Err(Problem::new(Code::Busy, "Wait.")),
                "missing" => Err(Problem::new(Code::NotFound, "Not there.")),
                "boom" => Err(Problem::new(Code::Unexpected, "Broke.")),
                "count" => args.get::<u32>("days").map(|days| json!(days + 1)),
                _ => return None,
            })
        })
    }
}

/// A core with a job running.
struct Working;

impl Backend for Working {
    fn call<'a>(&'a self, _name: &'a str, _args: Args) -> Call<'a> {
        Box::pin(async { None })
    }

    fn busy(&self) -> bool {
        true
    }
}

struct Harness {
    app: Router,
    events: Arc<Broadcast>,
    folder: PathBuf,
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("clipkit-server-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn harness(name: &str, token: Option<&str>) -> Harness {
    let folder = scratch(name);
    let (videos, uploads, ui) = (folder.join("videos"), folder.join("uploads"), folder.join("ui"));
    for dir in [&videos, &ui] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(ui.join("index.html"), "<h1>Clipkit</h1>").unwrap();
    std::fs::write(ui.join("app.js"), "console.log(1)").unwrap();
    let events = Arc::new(Broadcast::default());
    let roots = vec![videos, uploads.clone()];
    let state = AppState {
        backend: Arc::new(Fake),
        events: events.clone(),
        token: token.map(str::to_string),
        ui_dir: ui,
        roots: Arc::new(move || roots.clone()),
        uploads,
        version: "9.9.9".into(),
        allowed_hosts: None,
        trust_proxy: false,
        cors_origins: Vec::new(),
    };
    Harness { app: router(state), events, folder }
}

async fn send(app: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    (status, headers, response.into_body().collect().await.unwrap().to_bytes().to_vec())
}

fn get(uri: &str) -> Request<Body> {
    Request::get(uri).body(Body::empty()).unwrap()
}

fn cmd(name: &str, body: &str) -> Request<Body> {
    Request::post(format!("/api/cmd/{name}")).header(header::CONTENT_TYPE, "application/json").body(Body::from(body.to_string())).unwrap()
}

fn json_of(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(bytes)))
}

#[tokio::test]
async fn health_says_when_a_job_is_running_so_a_gateway_keeps_the_server_up() {
    let mut h = harness("busy", None);
    let _ = &mut h;
    let (folder, uploads) = (h.folder.clone(), h.folder.join("uploads"));
    let state = AppState {
        backend: Arc::new(Working),
        events: h.events.clone(),
        token: None,
        ui_dir: folder.join("ui"),
        roots: Arc::new(Vec::new),
        uploads,
        version: "9.9.9".into(),
        allowed_hosts: None,
        trust_proxy: false,
        cors_origins: Vec::new(),
    };
    let (status, _, bytes) = send(&router(state), get("/api/health")).await;
    assert_eq!((status, json_of(&bytes)["busy"].clone()), (StatusCode::OK, json!(true)));
}

// ---- commands ----

#[tokio::test]
async fn a_command_gets_its_arguments_in_either_spelling_and_answers_json() {
    let h = harness("cmd", None);
    for body in [r#"{"videoKey":"abc"}"#, r#"{"video_key":"abc"}"#] {
        let (status, _, bytes) = send(&h.app, cmd("echo", body)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(json_of(&bytes), json!({"video_key": "abc"}));
    }
    // An argument that is left out is none, and no body at all is no arguments.
    assert_eq!(json_of(&send(&h.app, cmd("echo", "{}")).await.2), json!({"video_key": null}));
    assert_eq!(json_of(&send(&h.app, cmd("echo", "")).await.2), json!({"video_key": null}));
    // A unit answer is null.
    let (status, _, bytes) = send(&h.app, cmd("nothing", "{}")).await;
    assert_eq!((status, json_of(&bytes)), (StatusCode::OK, Value::Null));
    assert_eq!(json_of(&send(&h.app, cmd("count", r#"{"days": 4}"#)).await.2), json!(5));
}

#[tokio::test]
async fn a_failed_command_answers_with_its_problem_and_a_status_that_fits() {
    let h = harness("errors", None);
    let (status, _, bytes) = send(&h.app, cmd("bad", "{}")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let problem = json_of(&bytes);
    assert_eq!((problem["code"].as_str(), problem["message"].as_str(), problem["fix"].as_str()), (Some("bad_input"), Some("Nope."), Some("Say it differently.")));
    assert_eq!(send(&h.app, cmd("busy", "{}")).await.0, StatusCode::CONFLICT);
    assert_eq!(send(&h.app, cmd("missing", "{}")).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(&h.app, cmd("boom", "{}")).await.0, StatusCode::INTERNAL_SERVER_ERROR);
    // A wrong argument is the caller's mistake, as a problem.
    let (status, _, bytes) = send(&h.app, cmd("count", r#"{"days":"many"}"#)).await;
    assert_eq!((status, json_of(&bytes)["code"].clone()), (StatusCode::BAD_REQUEST, json!("bad_input")));
    // A command that is not there, and a body that is not an object.
    let (status, _, bytes) = send(&h.app, cmd("nope", "{}")).await;
    assert_eq!((status, json_of(&bytes)["code"].clone()), (StatusCode::NOT_FOUND, json!("not_found")));
    assert_eq!(send(&h.app, cmd("echo", "[1]")).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&h.app, cmd("echo", "{oops")).await.0, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_desktop_only_command_says_it_is_not_in_the_web_app() {
    let h = harness("desktop", None);
    for name in clipkit_app::DESKTOP_ONLY {
        let (status, _, bytes) = send(&h.app, cmd(name, "{}")).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{name}");
        assert_eq!(json_of(&bytes)["message"], "This is not available in the web app.", "{name}");
    }
}

#[tokio::test]
async fn health_and_the_web_ui() {
    let h = harness("ui", None);
    let (status, _, bytes) = send(&h.app, get("/api/health")).await;
    assert_eq!((status, json_of(&bytes)), (StatusCode::OK, json!({"ok": true, "version": "9.9.9", "busy": false})));
    assert_eq!(send(&h.app, get("/app.js")).await.2, b"console.log(1)");
    // A page of the UI's own that is not a file: the index, for the UI's router.
    let (status, _, bytes) = send(&h.app, get("/videos/abc/clips")).await;
    assert_eq!((status, bytes), (StatusCode::OK, b"<h1>Clipkit</h1>".to_vec()));
    // Every page of the app has an address of its own and is the index on a refresh (docs/web-api.md, "Pages").
    for page in ["/videos/youtube-abc", "/videos/job.12", "/clips", "/clips/youtube-abc.3-kai-waited", "/clips/youtube-abc.3-kai-waited?style=1", "/posted", "/styles", "/settings", "/welcome", "/signin", "/library"] {
        let (status, _, bytes) = send(&h.app, get(page)).await;
        assert_eq!((page, status, bytes), (page, StatusCode::OK, b"<h1>Clipkit</h1>".to_vec()));
    }
    // An address of the API that is not there is the API's own answer, not the page.
    let (status, _, bytes) = send(&h.app, get("/api/whatever")).await;
    assert_eq!((status, json_of(&bytes)["code"].clone()), (StatusCode::NOT_FOUND, json!("not_found")));
}

// ---- events ----

#[tokio::test]
async fn an_event_of_the_core_reaches_a_listener_under_its_name() {
    use clipkit_app::Events;
    let h = harness("sse", None);
    let response = h.app.clone().oneshot(get("/api/events")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(response.headers()[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/event-stream"));
    h.events.emit("engine", json!({"type": "job", "n": 1}));
    let mut body = response.into_body();
    let frame = tokio::time::timeout(std::time::Duration::from_secs(5), body.frame()).await.expect("an event in time").unwrap().unwrap();
    let text = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
    assert!(text.contains("event: engine") && text.contains(r#"data: {"n":1,"type":"job"}"#), "{text}");
}

// ---- files ----

fn make_video(h: &Harness) -> PathBuf {
    let path = h.folder.join("videos/abc/clip.mp4");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, (0..=255u8).collect::<Vec<u8>>()).unwrap();
    path
}

fn file_uri(path: &Path) -> String {
    let mut encoded = String::new();
    for byte in path.to_string_lossy().bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    format!("/api/file?path={encoded}")
}

#[tokio::test]
async fn a_video_is_served_whole_and_in_ranges() {
    let h = harness("range", None);
    let video = make_video(&h);
    let uri = file_uri(&video);
    let (status, headers, bytes) = send(&h.app, get(&uri)).await;
    assert_eq!((status, bytes.len()), (StatusCode::OK, 256));
    assert_eq!((headers[header::CONTENT_TYPE].to_str().unwrap(), headers[header::ACCEPT_RANGES].to_str().unwrap()), ("video/mp4", "bytes"));
    let ranged = |range: &str| Request::get(&uri).header(header::RANGE, range).body(Body::empty()).unwrap();
    let (status, headers, bytes) = send(&h.app, ranged("bytes=10-19")).await;
    assert_eq!(status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(headers[header::CONTENT_RANGE], "bytes 10-19/256");
    assert_eq!(bytes, (10..=19u8).collect::<Vec<u8>>());
    let (_, headers, bytes) = send(&h.app, ranged("bytes=250-")).await;
    assert_eq!((headers[header::CONTENT_RANGE].to_str().unwrap(), bytes), ("bytes 250-255/256", (250..=255u8).collect::<Vec<u8>>()));
    let (_, headers, bytes) = send(&h.app, ranged("bytes=-3")).await;
    assert_eq!((headers[header::CONTENT_RANGE].to_str().unwrap(), bytes), ("bytes 253-255/256", vec![253, 254, 255]));
    // Past the end is cut to the end; starting past it cannot be served.
    assert_eq!(send(&h.app, ranged("bytes=200-9999")).await.1[header::CONTENT_RANGE], "bytes 200-255/256");
    let (status, headers, _) = send(&h.app, ranged("bytes=300-400")).await;
    assert_eq!((status, headers[header::CONTENT_RANGE].to_str().unwrap()), (StatusCode::RANGE_NOT_SATISFIABLE, "bytes */256"));
}

#[tokio::test]
async fn a_download_is_sent_as_an_attachment_under_the_files_name() {
    let h = harness("download", None);
    let video = make_video(&h);
    let (status, headers, _) = send(&h.app, get(&format!("{}&download=1", file_uri(&video)))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers[header::CONTENT_DISPOSITION].to_str().unwrap().starts_with("attachment; filename=\"clip.mp4\""));
    assert!(send(&h.app, get(&file_uri(&video))).await.1.get(header::CONTENT_DISPOSITION).is_none());
}

#[tokio::test]
async fn only_the_apps_own_folders_are_served() {
    let h = harness("sandbox", None);
    let video = make_video(&h);
    let outside = h.folder.join("secret.mp4");
    std::fs::write(&outside, "secret").unwrap();
    let text = h.folder.join("videos/abc/notes.txt");
    std::fs::write(&text, "not shown").unwrap();
    // A link inside the folder that leads out of it.
    let link = h.folder.join("videos/abc/link.mp4");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let escape = format!("{}/../../secret.mp4", video.parent().unwrap().display());
    for (what, uri) in [
        ("outside the folders", file_uri(&outside)),
        ("up through ..", file_uri(Path::new(&escape))),
        ("a link out", file_uri(&link)),
        ("a kind that is not shown", file_uri(&text)),
        ("a system file", "/api/file?path=/etc/hosts".to_string()),
        ("a relative path", "/api/file?path=videos/abc/clip.mp4".to_string()),
        ("a folder", file_uri(video.parent().unwrap())),
        ("nothing there", file_uri(&h.folder.join("videos/none.mp4"))),
        ("an encoded .. ", format!("/api/file?path={}%2F..%2F..%2Fsecret.mp4", video.parent().unwrap().display())),
    ] {
        let (status, _, bytes) = send(&h.app, get(&uri)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{what}");
        assert_eq!(json_of(&bytes)["code"], "not_found", "{what}");
    }
    assert_eq!(send(&h.app, get(&file_uri(&video))).await.0, StatusCode::OK);
}

// ---- upload ----

fn multipart(name: &str, content: &[u8]) -> Request<Body> {
    let mut body = format!("--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: video/mp4\r\n\r\n").into_bytes();
    body.extend_from_slice(content);
    body.extend_from_slice(b"\r\n--XX--\r\n");
    Request::post("/api/upload").header(header::CONTENT_TYPE, "multipart/form-data; boundary=XX").body(Body::from(body)).unwrap()
}

#[tokio::test]
async fn an_upload_is_kept_in_the_uploads_folder_and_can_be_shown() {
    let h = harness("upload", None);
    let (status, _, bytes) = send(&h.app, multipart("../My Talk.mp4", b"video bytes")).await;
    assert_eq!(status, StatusCode::OK);
    let path = PathBuf::from(json_of(&bytes)["path"].as_str().unwrap());
    assert!(path.starts_with(h.folder.join("uploads")) && path.extension().unwrap() == "mp4", "{path:?}");
    assert_eq!(std::fs::read(&path).unwrap(), b"video bytes");
    // What was uploaded can be shown through the file address.
    assert_eq!(send(&h.app, get(&file_uri(&path))).await.2, b"video bytes");
    // Not a media file, and no file at all: a problem.
    let (status, _, bytes) = send(&h.app, multipart("run.sh", b"#!/bin/sh")).await;
    assert_eq!((status, json_of(&bytes)["code"].clone()), (StatusCode::BAD_REQUEST, json!("bad_input")));
    let empty = Request::post("/api/upload").header(header::CONTENT_TYPE, "multipart/form-data; boundary=XX").body(Body::from("--XX--\r\n")).unwrap();
    assert_eq!(send(&h.app, empty).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(std::fs::read_dir(h.folder.join("uploads")).unwrap().count(), 1);
}

// ---- who may ask ----

#[tokio::test]
async fn a_server_with_a_token_answers_only_those_who_have_it() {
    use clipkit_app::Events;
    let h = harness("token", Some("s3cret"));
    for uri in ["/api/health", "/api/file?path=/etc/hosts", "/api/events"] {
        let (status, _, bytes) = send(&h.app, get(uri)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(json_of(&bytes)["code"], "not_signed_in");
    }
    assert_eq!(send(&h.app, cmd("nothing", "{}")).await.0, StatusCode::UNAUTHORIZED);
    // The page itself is shown without the token (it is what asks for it); a path of the API under it is not.
    let (status, _, bytes) = send(&h.app, get("/")).await;
    assert_eq!((status, bytes.as_slice()), (StatusCode::OK, b"<h1>Clipkit</h1>".as_slice()));
    assert_eq!(send(&h.app, get("/api/nothing")).await.0, StatusCode::UNAUTHORIZED);
    // The Authorization header.
    let bearer = |token: &str| Request::get("/api/health").header(header::AUTHORIZATION, format!("Bearer {token}")).body(Body::empty()).unwrap();
    assert_eq!(send(&h.app, bearer("s3cret")).await.0, StatusCode::OK);
    assert_eq!(send(&h.app, bearer("wrong")).await.0, StatusCode::UNAUTHORIZED);
    // Opening `/?token=` sets the cookie and shows the address without it.
    let (status, headers, _) = send(&h.app, get("/?token=s3cret")).await;
    assert_eq!((status, headers[header::LOCATION].to_str().unwrap()), (StatusCode::SEE_OTHER, "/"));
    let cookie = headers[header::SET_COOKIE].to_str().unwrap().to_string();
    assert!(cookie.starts_with("clipkit_token=s3cret;") && cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"), "{cookie}");
    let (status, headers, _) = send(&h.app, get("/?token=wrong")).await;
    assert_eq!((status, headers[header::LOCATION].to_str().unwrap(), headers.get(header::SET_COOKIE).is_none()), (StatusCode::SEE_OTHER, "/?wrong_token=1", true));
    // The cookie alone is enough, which is all that an event stream can send.
    let with_cookie = |uri: &str| Request::get(uri).header(header::COOKIE, "other=1; clipkit_token=s3cret").body(Body::empty()).unwrap();
    assert_eq!(send(&h.app, with_cookie("/api/health")).await.0, StatusCode::OK);
    assert_eq!(send(&h.app, with_cookie("/")).await.2, b"<h1>Clipkit</h1>");
    let response = h.app.clone().oneshot(with_cookie("/api/events")).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    h.events.emit("chat", json!({"type": "started"}));
    let frame = response.into_body().frame().await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(frame.data_ref().unwrap()).contains("event: chat"));
}

#[tokio::test]
async fn a_page_of_another_site_cannot_ask() {
    let mut h = harness("site", None);
    let post = |origin: &str| Request::post("/api/cmd/nothing").header(header::HOST, "127.0.0.1:47820").header(header::ORIGIN, origin).body(Body::empty()).unwrap();
    assert_eq!(send(&h.app, post("https://evil.example")).await.0, StatusCode::FORBIDDEN);
    assert_eq!(send(&h.app, post("http://127.0.0.1:47820")).await.0, StatusCode::OK);
    // A name that is not this machine's (a page that points its own name at it) is not answered when there is no token.
    let state_host = |host: &str| Request::get("/api/health").header(header::HOST, host).body(Body::empty()).unwrap();
    assert_eq!(send(&h.app, state_host("evil.example")).await.0, StatusCode::OK, "no host list: not checked");
    h.app = {
        let folder = h.folder.clone();
        let state = AppState {
            backend: Arc::new(Fake),
            events: h.events.clone(),
            token: None,
            ui_dir: folder.join("ui"),
            roots: Arc::new(Vec::new),
            uploads: folder.join("uploads"),
            version: "1".into(),
            allowed_hosts: Some(vec!["localhost".into(), "127.0.0.1".into()]),
            trust_proxy: false,
            cors_origins: Vec::new(),
        };
        router(state)
    };
    assert_eq!(send(&h.app, state_host("evil.example")).await.0, StatusCode::FORBIDDEN);
    assert_eq!(send(&h.app, state_host("localhost:47820")).await.0, StatusCode::OK);
    assert_eq!(send(&h.app, state_host("127.0.0.1")).await.0, StatusCode::OK);
}
