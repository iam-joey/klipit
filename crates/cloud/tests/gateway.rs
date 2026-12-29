//! The gateway end to end: a real gateway on a real port, workers that are real processes (`fake-worker`, a stand-in that is checked
//! the way `clipkit-server` checks, and once the real `clipkit-server` when it has been built).

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, Method, StatusCode};
use clipkit_cloud::auth::Signups;
use clipkit_cloud::{proxy, routes, Config, Gateway};
use http_body_util::BodyExt;
use serde_json::{json, Value};

struct Harness {
    base: String,
    gateway: Arc<Gateway>,
    data: PathBuf,
    client: proxy::Client,
    _dir: tempfile::TempDir,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: hyper::body::Incoming,
}

impl Reply {
    async fn json(self) -> (StatusCode, Value) {
        let bytes = self.body.collect().await.unwrap().to_bytes();
        (self.status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
    async fn text(self) -> String {
        String::from_utf8_lossy(&self.body.collect().await.unwrap().to_bytes()).into_owned()
    }
}

fn fake_worker() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_fake-worker"))
}

fn base_config(dir: &std::path::Path, server_bin: PathBuf) -> Config {
    std::fs::create_dir_all(dir.join("ui")).unwrap();
    std::fs::write(dir.join("ui/index.html"), "<html>the ui</html>").unwrap();
    std::fs::write(dir.join("ui/app.js"), "console.log(1)").unwrap();
    Config {
        data: dir.join("data"),
        ui: dir.join("ui"),
        public_url: None,
        trust_proxy: false,
        server_bin,
        signups: Signups::Open,
        invite_codes: vec!["alpha".into()],
        worker_idle: Duration::from_secs(60),
        max_heavy_jobs: 2,
        slot_poll: Duration::from_secs(1),
        worker_env: vec![("PATH".into(), std::env::var("PATH").unwrap_or_default()), ("DEEPGRAM_API_KEY".into(), "operator-key".into())],
        worker_start_timeout: Duration::from_secs(30),
        credits: Default::default(),
    }
}

async fn start_with(tweak: impl FnOnce(&mut Config)) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let mut config = base_config(dir.path(), fake_worker());
    tweak(&mut config);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let data = config.data.clone();
    let gateway = Gateway::new(config, port).unwrap();
    gateway.spawn_keeper();
    let app = routes::router(gateway.clone()).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    Harness { base: format!("http://127.0.0.1:{port}"), gateway, data, client: proxy::new_client(), _dir: dir }
}

async fn start() -> Harness {
    start_with(|_| {}).await
}

impl Harness {
    async fn call(&self, method: Method, path: &str, cookie: Option<&str>, extra: &[(&str, &str)], body: Body) -> Reply {
        let mut request = axum::http::Request::builder().method(method).uri(format!("{}{path}", self.base));
        if let Some(cookie) = cookie {
            request = request.header("cookie", cookie);
        }
        for (name, value) in extra {
            request = request.header(*name, *value);
        }
        let answer = self.client.request(request.body(body).unwrap()).await.unwrap();
        let (head, body) = answer.into_parts();
        Reply { status: head.status, headers: head.headers, body }
    }

    async fn get(&self, path: &str, cookie: Option<&str>) -> Reply {
        self.call(Method::GET, path, cookie, &[], Body::empty()).await
    }

    async fn post_json(&self, path: &str, cookie: Option<&str>, body: Value) -> Reply {
        self.call(Method::POST, path, cookie, &[("content-type", "application/json")], Body::from(body.to_string())).await
    }

    /// Signs up and gives the cookie (`clipkit_session=...`).
    async fn signup(&self, email: &str) -> String {
        let reply = self.post_json("/auth/signup", None, json!({ "email": email, "password": "a long enough password" })).await;
        assert_eq!(reply.status, StatusCode::OK, "sign-up of {email}");
        cookie_of(&reply)
    }

    async fn whoami(&self, cookie: &str) -> Value {
        let (status, body) = self.get("/api/whoami", Some(cookie)).await.json().await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn slot(&self, token: &str, path: &str, job: &str) -> (StatusCode, Value) {
        let auth = format!("Bearer {token}");
        self.call(Method::POST, path, None, &[("authorization", auth.as_str())], Body::from(json!({ "job_id": job }).to_string())).await.json().await
    }
}

fn cookie_of(reply: &Reply) -> String {
    let set = reply.headers.get("set-cookie").unwrap().to_str().unwrap();
    set.split(';').next().unwrap().to_string()
}

async fn until(what: &str, seconds: u64, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn alive(pid: u64) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

// ---- accounts ----

#[tokio::test(flavor = "multi_thread")]
async fn sign_up_in_out_and_the_session_cookie() {
    let h = start().await;
    let reply = h.post_json("/auth/signup", None, json!({ "email": "Ada@Example.com", "password": "a long enough password" })).await;
    let set = reply.headers.get("set-cookie").unwrap().to_str().unwrap().to_string();
    assert!(set.contains("HttpOnly") && set.contains("SameSite=Lax") && set.contains("Max-Age=2592000") && !set.contains("Secure"), "{set}");
    let cookie = cookie_of(&reply);
    let (status, me) = h.get("/auth/me", Some(&cookie)).await.json().await;
    assert_eq!((status, me["email"].as_str()), (StatusCode::OK, Some("ada@example.com")));
    assert_eq!(h.get("/auth/me", None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(h.get("/auth/me", Some("clipkit_session=nonsense")).await.status, StatusCode::UNAUTHORIZED);

    // The same email again, a short password, a bad email.
    assert_eq!(h.post_json("/auth/signup", None, json!({ "email": "ada@example.com", "password": "a long enough password" })).await.status, StatusCode::CONFLICT);
    assert_eq!(h.post_json("/auth/signup", None, json!({ "email": "bob@example.com", "password": "short" })).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(h.post_json("/auth/signup", None, json!({ "email": "bob", "password": "a long enough password" })).await.status, StatusCode::BAD_REQUEST);

    // Log out ends that session; logging in makes a new one.
    assert_eq!(h.post_json("/auth/logout", Some(&cookie), json!({})).await.status, StatusCode::OK);
    assert_eq!(h.get("/auth/me", Some(&cookie)).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(h.post_json("/auth/login", None, json!({ "email": "ada@example.com", "password": "wrong password!" })).await.status, StatusCode::UNAUTHORIZED);
    let login = h.post_json("/auth/login", None, json!({ "email": "ADA@example.com", "password": "a long enough password" })).await;
    assert_eq!(login.status, StatusCode::OK);
    assert_eq!(h.get("/auth/me", Some(&cookie_of(&login))).await.status, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn signup_modes_invite_closed_and_the_secure_cookie_behind_https() {
    let h = start_with(|config| {
        config.signups = Signups::Invite;
        config.public_url = Some("https://clips.example.com".into());
    })
    .await;
    let body = |invite: Option<&str>| json!({ "email": "ada@example.com", "password": "a long enough password", "invite": invite });
    let (status, missing) = h.post_json("/auth/signup", None, body(None)).await.json().await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(missing["code"], "invite_required", "the sign-in page looks for this code to show the invite field");
    let (status, wrong) = h.post_json("/auth/signup", None, body(Some("nope"))).await.json().await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(wrong["code"], "invite_required");
    let (status, me) = h.get("/auth/me", None).await.json().await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(me["invite_required"], true);
    let reply = h.post_json("/auth/signup", None, body(Some("alpha"))).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.headers.get("set-cookie").unwrap().to_str().unwrap().contains("; Secure"));

    let closed = start_with(|config| config.signups = Signups::Closed).await;
    assert_eq!(closed.post_json("/auth/signup", None, body(Some("alpha"))).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test(flavor = "multi_thread")]
async fn too_many_wrong_passwords_are_turned_away_even_for_the_right_one() {
    let h = start().await;
    h.signup("ada@example.com").await;
    for _ in 0..5 {
        let wrong = h.post_json("/auth/login", None, json!({ "email": "ada@example.com", "password": "not the password" })).await;
        assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    }
    let blocked = h.post_json("/auth/login", None, json!({ "email": "ada@example.com", "password": "a long enough password" })).await;
    assert_eq!(blocked.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(blocked.headers.contains_key("retry-after"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_of_another_site_cannot_post_and_the_ui_is_served_with_a_fallback() {
    let h = start().await;
    let evil = h.call(Method::POST, "/auth/login", None, &[("origin", "https://evil.example"), ("content-type", "application/json")], Body::from("{}")).await;
    assert_eq!(evil.status, StatusCode::FORBIDDEN);
    let own = h.base.replace("http://", "");
    let same = h.call(Method::POST, "/auth/login", None, &[("origin", &format!("http://{own}")), ("content-type", "application/json")], Body::from("{}")).await;
    assert_eq!(same.status, StatusCode::BAD_REQUEST, "past the origin check, then bad input");

    assert_eq!(h.get("/", None).await.text().await, "<html>the ui</html>");
    assert_eq!(h.get("/app.js", None).await.text().await, "console.log(1)");
    assert_eq!(h.get("/some/ui/route", None).await.text().await, "<html>the ui</html>");
    // The app's own pages, signed out or not: the index, so that a refresh on a deep link finds the app (which then asks for the sign-in).
    for page in ["/signin", "/videos/youtube-abc", "/clips/youtube-abc.3-kai-waited", "/clips", "/posted", "/styles", "/settings", "/welcome"] {
        let answer = h.get(page, None).await;
        assert_eq!((page, answer.status), (page, StatusCode::OK));
        assert_eq!(answer.text().await, "<html>the ui</html>", "{page}");
    }
    let (status, health) = h.get("/health", None).await.json().await;
    assert_eq!((status, health["ok"].as_bool()), (StatusCode::OK, Some(true)));
    // Not signed in: the API is closed, with a Problem.
    let (status, body) = h.get("/api/whoami", None).await.json().await;
    assert_eq!((status, body["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("not_signed_in")));
    assert_eq!(h.get("/api/events", None).await.status, StatusCode::UNAUTHORIZED);
    assert!(h.gateway.workers.running().is_empty(), "no worker is started for a visitor");
}

// ---- workers and the proxy ----

#[tokio::test(flavor = "multi_thread")]
async fn two_users_get_two_workers_with_their_own_homes_and_cannot_reach_each_other() {
    let h = start().await;
    let (a, b) = (h.signup("a@example.com").await, h.signup("b@example.com").await);
    let (one, two) = (h.whoami(&a).await, h.whoami(&b).await);
    assert_ne!(one["pid"], two["pid"]);
    assert_ne!(one["home"], two["home"]);
    assert_ne!(one["token"], two["token"]);
    assert!(one["home"].as_str().unwrap().ends_with("users/1") && two["home"].as_str().unwrap().ends_with("users/2"), "{one} {two}");
    assert_eq!(one["mode"], "cloud");
    assert!(one["gateway"].as_str().unwrap().starts_with("http://127.0.0.1:"));
    assert_eq!(one["operator_key"], "operator-key", "the operator's keys are handed on");
    assert_eq!(one["invite_codes_visible"], false, "the gateway's own secrets are not");
    // The same user keeps the same worker.
    assert_eq!(h.whoami(&a).await["pid"], one["pid"]);

    // A writes a note into their home; B asking for it does not get it, and has none of their own.
    let wrote = h.call(Method::POST, "/api/note", Some(&a), &[], Body::from("A's secret")).await;
    assert_eq!(wrote.status, StatusCode::OK);
    assert_eq!(h.get("/api/note", Some(&a)).await.text().await, "A's secret");
    assert_eq!(h.get("/api/note", Some(&b)).await.status, StatusCode::NOT_FOUND);
    assert!(h.data.join("users/1/note.txt").is_file() && !h.data.join("users/2/note.txt").exists());

    // Someone with no session, or with a made-up one, reaches no worker.
    assert_eq!(h.get("/api/note", None).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(h.get("/api/note", Some("clipkit_session=00")).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_browsers_credentials_never_reach_the_worker_and_its_own_token_does() {
    let h = start().await;
    let a = h.signup("a@example.com").await;
    let cookie = format!("{a}; clipkit_token=stolen");
    let seen = h.call(Method::GET, "/api/whoami", Some(&cookie), &[("authorization", "Bearer attacker"), ("range", "bytes=0-9")], Body::empty()).await.json().await.1;
    assert_eq!(seen["cookie"], "", "no cookie goes on");
    assert_eq!(seen["authorization"], format!("Bearer {}", seen["token"].as_str().unwrap()));
    assert_eq!(seen["range"], "bytes=0-9");
    assert!(seen["host"].as_str().unwrap().starts_with("127.0.0.1:"));
    // A post from the same origin passes (the worker refuses any Origin, so it is not forwarded).
    let own = h.base.replace("http://", "");
    let origin = format!("http://{own}");
    let posted = h.call(Method::POST, "/api/note", Some(&a), &[("origin", &origin)], Body::from("x")).await;
    assert_eq!(posted.status, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_event_stream_flushes_live_and_other_requests_work_meanwhile() {
    let h = start().await;
    let a = h.signup("a@example.com").await;
    let mut events = h.get("/api/events", Some(&a)).await;
    assert_eq!(events.status, StatusCode::OK);
    assert_eq!(events.headers["content-type"], "text/event-stream");
    let started = Instant::now();
    let mut seen = Vec::new();
    while seen.len() < 4 {
        let frame = tokio::time::timeout(Duration::from_secs(2), events.body.frame()).await.expect("an event within 2 s").unwrap().unwrap();
        if let Some(data) = frame.data_ref() {
            seen.push((started.elapsed(), String::from_utf8_lossy(data).into_owned()));
        }
    }
    assert!(seen[0].1.contains("event: tick") && seen[0].0 < Duration::from_secs(1));
    // Spread over time as they were made (100 ms apart), not delivered together at the end.
    assert!(seen[3].0 > seen[0].0 + Duration::from_millis(150), "{seen:?}");
    assert_eq!(h.whoami(&a).await["mode"], "cloud");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_streams_through_in_chunks() {
    let h = start().await;
    let a = h.signup("a@example.com").await;
    let chunk = vec![7u8; 256 * 1024];
    let stream = futures_util::stream::iter((0..16).map(move |_| Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(chunk.clone()))));
    let reply = h.call(Method::POST, "/api/upload", Some(&a), &[("content-type", "application/octet-stream")], Body::from_stream(stream)).await;
    let (status, body) = reply.json().await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["bytes"], 16 * 256 * 1024);
    assert!(body["chunks"].as_u64().unwrap() >= 2, "{body}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_died_is_started_again_on_the_next_request() {
    let h = start().await;
    let a = h.signup("a@example.com").await;
    let first = h.whoami(&a).await["pid"].as_u64().unwrap();
    assert_eq!(h.call(Method::POST, "/api/die", Some(&a), &[], Body::empty()).await.status, StatusCode::OK);
    until("the worker is gone", 5, || !alive(first)).await;
    let second = h.whoami(&a).await["pid"].as_u64().unwrap();
    assert_ne!(first, second);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_worker_is_stopped_and_one_with_a_listener_or_a_slot_is_not() {
    let h = start_with(|config| config.worker_idle = Duration::from_secs(1)).await;
    let (a, b) = (h.signup("a@example.com").await, h.signup("b@example.com").await);
    let one = h.whoami(&a).await;
    let two = h.whoami(&b).await;
    let (pid_a, pid_b) = (one["pid"].as_u64().unwrap(), two["pid"].as_u64().unwrap());

    // A has the event stream open, B holds a heavy-job slot: both outlive the idle time.
    let events = h.get("/api/events", Some(&a)).await;
    assert_eq!(h.slot(two["token"].as_str().unwrap(), "/internal/slot", "job").await.0, StatusCode::OK);
    tokio::time::sleep(Duration::from_millis(2600)).await;
    assert!(alive(pid_a) && alive(pid_b));
    assert_eq!(h.gateway.workers.running().len(), 2);

    // The listener leaves, the job ends: now they are idle and go.
    drop(events);
    assert_eq!(h.slot(two["token"].as_str().unwrap(), "/internal/slot/release", "job").await.1["released"], true);
    until("both workers stopped", 8, || h.gateway.workers.running().is_empty()).await;
    until("their processes are gone", 8, || !alive(pid_a) && !alive(pid_b)).await;

    // The next request starts a fresh one.
    let again = h.whoami(&a).await;
    assert_ne!(again["pid"].as_u64().unwrap(), pid_a);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_says_it_is_busy_is_not_stopped_when_idle() {
    let h = start_with(|config| config.worker_idle = Duration::from_secs(1)).await;
    let a = h.signup("a@example.com").await;
    let one = h.whoami(&a).await;
    let pid = one["pid"].as_u64().unwrap();
    // A fetch or a pick is running: no slot is held and no request is open, but the health says busy.
    let busy = std::path::Path::new(one["home"].as_str().unwrap()).join("busy");
    std::fs::write(&busy, "").unwrap();
    tokio::time::sleep(Duration::from_millis(3000)).await;
    assert!(alive(pid) && h.gateway.workers.running().len() == 1, "a busy worker stays up");
    // The job ends: it goes after the idle time.
    std::fs::remove_file(&busy).unwrap();
    until("the worker stopped", 8, || h.gateway.workers.running().is_empty()).await;
    until("its process is gone", 8, || !alive(pid)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_workers_end_with_the_gateway() {
    let h = start().await;
    let a = h.signup("a@example.com").await;
    let pid = h.whoami(&a).await["pid"].as_u64().unwrap();
    h.gateway.workers.stop_all().await;
    until("the worker is gone", 10, || !alive(pid)).await;
    assert!(h.gateway.workers.running().is_empty());
}

// ---- the slots ----

#[tokio::test(flavor = "multi_thread")]
async fn the_third_heavy_job_waits_for_a_slot_and_gets_it_when_one_is_released() {
    let h = start().await;
    let mut tokens = Vec::new();
    for email in ["a@example.com", "b@example.com", "c@example.com"] {
        let cookie = h.signup(email).await;
        tokens.push(h.whoami(&cookie).await["token"].as_str().unwrap().to_string());
    }
    assert_eq!(h.slot(&tokens[0], "/internal/slot", "1").await, (StatusCode::OK, json!({ "granted": true, "slot_id": "1-1" })));
    assert_eq!(h.slot(&tokens[1], "/internal/slot", "7").await.0, StatusCode::OK);
    // Asking again for what it holds is the same answer.
    assert_eq!(h.slot(&tokens[0], "/internal/slot", "1").await.0, StatusCode::OK);

    // The third is held for the poll time, then told its place.
    let started = Instant::now();
    let (status, body) = h.slot(&tokens[2], "/internal/slot", "9").await;
    assert_eq!((status, body), (StatusCode::ACCEPTED, json!({ "granted": false, "position": 1 })));
    assert!(started.elapsed() >= Duration::from_millis(800), "a long poll, not an instant no");

    // Asking again: the long poll ends the moment a slot is released.
    let waiting = {
        let (client, base, token) = (h.client.clone(), h.base.clone(), tokens[2].clone());
        tokio::spawn(async move {
            let request = axum::http::Request::post(format!("{base}/internal/slot")).header("authorization", format!("Bearer {token}")).body(Body::from(json!({ "job_id": "9" }).to_string())).unwrap();
            let (head, body) = client.request(request).await.unwrap().into_parts();
            (head.status, body.collect().await.unwrap().to_bytes())
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!waiting.is_finished());
    assert_eq!(h.slot(&tokens[0], "/internal/slot/release", "1").await, (StatusCode::OK, json!({ "released": true })));
    let (status, _) = tokio::time::timeout(Duration::from_secs(2), waiting).await.expect("woken by the release").unwrap();
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_worker_from_this_machine_may_ask_for_slots_and_a_dead_workers_slots_are_freed() {
    let h = start_with(|config| config.slot_poll = Duration::from_secs(5)).await;
    let (a, b, c) = (h.signup("a@example.com").await, h.signup("b@example.com").await, h.signup("c@example.com").await);
    let (wa, wb, wc) = (h.whoami(&a).await, h.whoami(&b).await, h.whoami(&c).await);
    let token = |w: &Value| w["token"].as_str().unwrap().to_string();

    // No token, someone else's token, a request that came through a proxy.
    assert_eq!(h.call(Method::POST, "/internal/slot", None, &[], Body::from("{\"job_id\":\"1\"}")).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(h.slot("made-up", "/internal/slot", "1").await.0, StatusCode::UNAUTHORIZED);
    let auth = format!("Bearer {}", token(&wa));
    let proxied = h.call(Method::POST, "/internal/slot", None, &[("authorization", &auth), ("x-forwarded-for", "8.8.8.8")], Body::from("{\"job_id\":\"1\"}")).await;
    assert_eq!(proxied.status, StatusCode::NOT_FOUND);
    // A browser's session cookie is no way to the slots.
    assert_ne!(h.call(Method::POST, "/internal/slot", Some(&a), &[], Body::from("{\"job_id\":\"1\"}")).await.status, StatusCode::OK);

    assert_eq!(h.slot(&token(&wa), "/internal/slot", "1").await.0, StatusCode::OK);
    assert_eq!(h.slot(&token(&wb), "/internal/slot", "1").await.0, StatusCode::OK);
    let waiting = {
        let (client, base, token) = (h.client.clone(), h.base.clone(), token(&wc));
        tokio::spawn(async move {
            let request = axum::http::Request::post(format!("{base}/internal/slot")).header("authorization", format!("Bearer {token}")).body(Body::from("{\"job_id\":\"1\"}")).unwrap();
            client.request(request).await.unwrap().status()
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!waiting.is_finished());
    // A's worker dies with its slot: the keeper frees it and C goes on.
    h.call(Method::POST, "/api/die", Some(&a), &[], Body::empty()).await;
    let status = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("C is granted once A's slot is freed").unwrap();
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h.gateway.slots.held_by(1), 0);
}

// ---- credits ----

impl Harness {
    async fn credit(&self, token: &str, what: &str, body: Value) -> (StatusCode, Value) {
        let auth = format!("Bearer {token}");
        self.call(Method::POST, &format!("/internal/credits/{what}"), None, &[("authorization", auth.as_str())], Body::from(body.to_string())).await.json().await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_user_has_the_gift_and_a_job_holds_is_charged_and_releases_and_the_ledger_adds_up() {
    let h = start_with(|config| config.credits.signup = 50).await;
    let a = h.signup("a@example.com").await;
    let token = h.whoami(&a).await["token"].as_str().unwrap().to_string();
    let (status, body) = h.get("/api/credits", Some(&a)).await.json().await;
    assert_eq!((status, body["balance"].clone(), body["held"].clone()), (StatusCode::OK, json!(50), json!(0)));
    assert_eq!(h.get("/api/credits", None).await.status, StatusCode::UNAUTHORIZED);

    // More than the balance cannot be held; less can.
    let (status, body) = h.credit(&token, "hold", json!({ "job_id": 3, "estimate": 80 })).await;
    assert_eq!((status, body["code"].clone(), body["balance"].clone(), body["needed"].clone()), (StatusCode::PAYMENT_REQUIRED, json!("out_of_credits"), json!(50), json!(80)));
    assert_eq!(h.credit(&token, "hold", json!({ "job_id": 3, "estimate": 30 })).await, (StatusCode::OK, json!({ "held": 30 })));
    assert_eq!(h.get("/api/credits", Some(&a)).await.json().await.1["held"], 30);

    // $0.05 at the default margin of 3 is 15 credits; $0.01 more is 18 in all.
    assert_eq!(h.credit(&token, "charge", json!({ "job_id": "3", "kind": "ai", "cost_usd": 0.05, "detail": { "model": "Sonnet 5.5" } })).await, (StatusCode::OK, json!({ "balance": 35 })));
    assert_eq!(h.credit(&token, "charge", json!({ "job_id": 3, "kind": "render", "cost_usd": 0.01 })).await.1["balance"], 32);
    assert_eq!(h.credit(&token, "release", json!({ "job_id": 3 })).await, (StatusCode::OK, json!({ "released": true })));
    let (_, body) = h.get("/api/credits", Some(&a)).await.json().await;
    assert_eq!((body["balance"].clone(), body["held"].clone()), (json!(32), json!(0)));
    let history = body["history"].as_array().unwrap();
    assert_eq!(history.iter().map(|line| line["delta"].as_i64().unwrap()).sum::<i64>(), 32, "the lines add up to the balance");
    assert_eq!((history[0]["kind"].clone(), history[0]["job_id"].clone()), (json!("render"), json!("3")));

    // Over the hold with nothing left: told to stop, and charged all the same.
    assert_eq!(h.credit(&token, "hold", json!({ "job_id": 4, "estimate": 5 })).await.0, StatusCode::OK);
    let (status, body) = h.credit(&token, "charge", json!({ "job_id": 4, "kind": "ai", "cost_usd": 0.2 })).await;
    assert_eq!((status, body["code"].clone()), (StatusCode::PAYMENT_REQUIRED, json!("out_of_credits")));
    assert_eq!(h.get("/api/credits", Some(&a)).await.json().await.1["balance"], 32 - 60);
    assert_eq!(h.credit(&token, "hold", json!({ "job_id": 5, "estimate": 1 })).await.0, StatusCode::PAYMENT_REQUIRED, "no credits, no new job");

    // Bad input, and nobody but a worker.
    assert_eq!(h.credit(&token, "charge", json!({ "job_id": 4, "kind": "tea", "cost_usd": 1.0 })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(h.credit(&token, "charge", json!({ "job_id": 4, "kind": "ai", "cost_usd": -1.0 })).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(h.credit("made-up", "hold", json!({ "job_id": 1, "estimate": 1 })).await.0, StatusCode::UNAUTHORIZED);
    let auth = format!("Bearer {token}");
    let proxied = h.call(Method::POST, "/internal/credits/hold", None, &[("authorization", &auth), ("x-forwarded-for", "8.8.8.8")], Body::from("{\"job_id\":1,\"estimate\":1}")).await;
    assert_eq!(proxied.status, StatusCode::NOT_FOUND);
    assert_eq!(h.call(Method::POST, "/internal/credits/hold", Some(&a), &[], Body::from("{\"job_id\":1,\"estimate\":1}")).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daily_cap_refuses_a_hold_that_would_pass_it() {
    let h = start_with(|config| config.credits.daily_cap = Some(40)).await;
    let a = h.signup("a@example.com").await;
    let token = h.whoami(&a).await["token"].as_str().unwrap().to_string();
    assert_eq!(h.credit(&token, "charge", json!({ "job_id": 1, "kind": "ai", "cost_usd": 0.1 })).await.0, StatusCode::OK);
    let (status, body) = h.credit(&token, "hold", json!({ "job_id": 2, "estimate": 11 })).await;
    assert_eq!((status, body["code"].clone(), body["cap"].clone()), (StatusCode::PAYMENT_REQUIRED, json!("daily_cap"), json!(40)));
    assert_eq!(h.credit(&token, "hold", json!({ "job_id": 2, "estimate": 10 })).await.0, StatusCode::OK);
}

// ---- the real server ----

fn real_server() -> Option<PathBuf> {
    // `target/debug/clipkit-server`, found from where this test program is (a few folders down in `target/debug`).
    let near = std::env::current_exe().ok().into_iter().flat_map(|exe| exe.ancestors().skip(1).take(6).map(|dir| dir.join("clipkit-server")).collect::<Vec<_>>());
    std::env::var_os("CLIPKIT_SERVER_BIN").map(PathBuf::from).into_iter().chain(near).find(|path| path.is_file())
}

/// With the real `clipkit-server` (build it first: `cargo build -p clipkit-server`): sign-in, the proxy with its token, two homes.
#[tokio::test(flavor = "multi_thread")]
async fn the_real_server_behind_the_gateway() {
    let Some(bin) = real_server() else {
        eprintln!("skipped: clipkit-server is not built (cargo build -p clipkit-server, or set CLIPKIT_SERVER_BIN)");
        return;
    };
    let h = start_with(|config| {
        config.server_bin = bin;
        config.worker_env.extend([("CLIPKIT_FAKE_PICKER".into(), "1".into()), ("CLIPKIT_FAKE_SPEECH".into(), "1".into()), ("CLIPKIT_SECRET_STORE".into(), "env".into())]);
    })
    .await;
    let (a, b) = (h.signup("a@example.com").await, h.signup("b@example.com").await);
    let (status, health) = h.get("/api/health", Some(&a)).await.json().await;
    assert_eq!((status, health["ok"].as_bool()), (StatusCode::OK, Some(true)));
    let (status, settings) = h.post_json("/api/cmd/get_settings", Some(&a), json!({})).await.json().await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(h.get("/api/health", None).await.status, StatusCode::UNAUTHORIZED);

    // A uploads a file; it is in A's home and A can fetch it, B cannot, by its path.
    let boundary = "XBOUNDARY";
    let multipart = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"clip.mp4\"\r\nContent-Type: video/mp4\r\n\r\nnot really a video\r\n--{boundary}--\r\n");
    let content_type = format!("multipart/form-data; boundary={boundary}");
    let uploaded = h.call(Method::POST, "/api/upload", Some(&a), &[("content-type", &content_type)], Body::from(multipart)).await;
    let (status, body) = uploaded.json().await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let path = body["path"].as_str().unwrap().to_string();
    assert!(path.contains("users/1") && std::path::Path::new(&path).is_file(), "{path}");
    let query = format!("/api/file?path={}", path.replace('/', "%2F"));
    let own = h.call(Method::GET, &query, Some(&a), &[("range", "bytes=0-2")], Body::empty()).await;
    assert_eq!(own.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(own.text().await, "not");
    assert_eq!(h.get(&query, Some(&b)).await.status, StatusCode::NOT_FOUND, "B cannot fetch A's file by its path");
    assert!(h.data.join("users/2").is_dir());

    // The event stream of the real server comes through as it is made.
    let mut events = h.get("/api/events", Some(&a)).await;
    assert_eq!(events.status, StatusCode::OK);
    let frame = tokio::time::timeout(Duration::from_secs(20), events.body.frame()).await.expect("a first event or a ping").unwrap();
    assert!(frame.is_ok());
}
