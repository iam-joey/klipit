//! Stand-ins for the outside world, used by the tests: a Telegram server and a Graph API server (real HTTP on a local port, like the engine's
//! tests do for Deepgram), an engine that makes clips from nothing, and a publisher that follows a script.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde_json::{json, Value};

use crate::app::Ctx;
use crate::config::Config;
use crate::engine::{ClipInfo, Engine, FindRequest, Phase, Progress};
use crate::ig::{Failure, PostJob, Published, Publisher};
use crate::store::{Account, Phase as PostPhase, Store};
use crate::telegram::Telegram;

pub const TOKEN: &str = "123456789:AAFakeTokenForTestsOnly_0123456789abcdefg";
pub const OWNER: i64 = 4242;

pub fn urldecode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'+' => out.push(b' '),
            b'%' if at + 2 < bytes.len() => {
                out.push(u8::from_str_radix(&text[at + 1..at + 3], 16).unwrap_or(b'?'));
                at += 2;
            }
            other => out.push(other),
        }
        at += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn pairs(text: &str) -> HashMap<String, String> {
    text.split('&').filter(|pair| !pair.is_empty()).map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (urldecode(key), urldecode(value))
    }).collect()
}

// ---- Telegram

#[derive(Debug, Clone, Default)]
pub struct Sent {
    pub method: String,
    pub chat: i64,
    pub text: String,
    /// (words, data) of each button.
    pub buttons: Vec<(String, String)>,
    pub message_id: i64,
    pub reply_to: Option<i64>,
    pub video_bytes: usize,
}

#[derive(Default)]
struct TgState {
    updates: Vec<Value>,
    next_update: i64,
    log: Vec<Sent>,
    next_message: i64,
    current: HashMap<i64, (String, Vec<(String, String)>)>,
    failures: VecDeque<(u16, Value)>,
    refused_tokens: usize,
}

#[derive(Clone)]
pub struct FakeTelegram {
    pub base: String,
    state: Arc<Mutex<TgState>>,
}

fn buttons_of(markup: &Value) -> Vec<(String, String)> {
    markup["inline_keyboard"]
        .as_array()
        .map(|rows| rows.iter().flat_map(|row| row.as_array().cloned().unwrap_or_default()).map(|b| (b["text"].as_str().unwrap_or("").to_string(), b["callback_data"].as_str().unwrap_or("").to_string())).collect())
        .unwrap_or_default()
}

impl FakeTelegram {
    pub fn start() -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("a port");
        let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().expect("ip").port());
        let state = Arc::new(Mutex::new(TgState { next_message: 100, ..Default::default() }));
        let shared = state.clone();
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let mut body = Vec::new();
                let _ = request.as_reader().read_to_end(&mut body);
                let url = request.url().to_string();
                let content_type = request.headers().iter().find(|h| h.field.equiv("content-type")).map(|h| h.value.to_string()).unwrap_or_default();
                let reply = Self::route(&shared, &url, &content_type, &body);
                let (status, json) = reply;
                let response = tiny_http::Response::from_string(json.to_string()).with_status_code(status).with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap());
                let _ = request.respond(response);
            }
        });
        Self { base, state }
    }

    fn route(state: &Arc<Mutex<TgState>>, url: &str, content_type: &str, body: &[u8]) -> (u16, Value) {
        let mut state = state.lock().unwrap();
        let Some(rest) = url.strip_prefix(&format!("/bot{TOKEN}/")) else {
            state.refused_tokens += 1;
            return (401, json!({"ok": false, "error_code": 401, "description": "Unauthorized"}));
        };
        let method = rest.split('?').next().unwrap_or("");
        if method != "getUpdates" {
            if let Some((status, json)) = state.failures.pop_front() {
                return (status, json);
            }
        }
        let ok = |result: Value| (200, json!({"ok": true, "result": result}));
        if method == "sendVideo" {
            let text = String::from_utf8_lossy(body);
            let field = |name: &str| -> String {
                let marker = format!("name=\"{name}\"\r\n\r\n");
                text.find(&marker).map(|at| text[at + marker.len()..].split("\r\n").next().unwrap_or("").to_string()).unwrap_or_default()
            };
            let id = state.next_message;
            state.next_message += 1;
            let video_bytes = text.find("Content-Type: video/mp4\r\n\r\n").map(|at| text.rfind("\r\n--").unwrap_or(body.len()) - at - "Content-Type: video/mp4\r\n\r\n".len()).unwrap_or(0);
            state.log.push(Sent { method: method.into(), chat: field("chat_id").parse().unwrap_or(0), text: field("caption"), message_id: id, video_bytes, ..Default::default() });
            let _ = content_type;
            return ok(json!({"message_id": id}));
        }
        let said: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
        match method {
            "getMe" => ok(json!({"id": 1, "is_bot": true, "username": "clipkit_test_bot"})),
            "getUpdates" => {
                let offset = said["offset"].as_i64().unwrap_or(0);
                let updates: Vec<Value> = state.updates.iter().filter(|update| update["update_id"].as_i64().unwrap_or(0) >= offset).cloned().collect();
                ok(Value::Array(updates))
            }
            "sendMessage" => {
                let id = state.next_message;
                state.next_message += 1;
                let buttons = buttons_of(&said["reply_markup"]);
                let text = said["text"].as_str().unwrap_or("").to_string();
                state.current.insert(id, (text.clone(), buttons.clone()));
                state.log.push(Sent { method: method.into(), chat: said["chat_id"].as_i64().unwrap_or(0), text, buttons, message_id: id, reply_to: said["reply_to_message_id"].as_i64(), video_bytes: 0 });
                ok(json!({"message_id": id}))
            }
            "editMessageText" => {
                let id = said["message_id"].as_i64().unwrap_or(0);
                let buttons = buttons_of(&said["reply_markup"]);
                let text = said["text"].as_str().unwrap_or("").to_string();
                if state.current.get(&id).is_some_and(|(old, old_buttons)| *old == text && *old_buttons == buttons) {
                    return (400, json!({"ok": false, "error_code": 400, "description": "Bad Request: message is not modified"}));
                }
                state.current.insert(id, (text.clone(), buttons.clone()));
                state.log.push(Sent { method: method.into(), chat: said["chat_id"].as_i64().unwrap_or(0), text, buttons, message_id: id, reply_to: None, video_bytes: 0 });
                ok(json!(true))
            }
            "answerCallbackQuery" => ok(json!(true)),
            _ => (404, json!({"ok": false, "error_code": 404, "description": "Not Found"})),
        }
    }

    fn push(&self, mut update: Value) {
        let mut state = self.state.lock().unwrap();
        state.next_update += 1;
        update["update_id"] = json!(state.next_update);
        state.updates.push(update);
    }

    pub fn text_from(&self, user: i64, text: &str) {
        self.push(json!({"message": {"message_id": 1, "from": {"id": user, "first_name": "T"}, "chat": {"id": user}, "text": text}}));
    }

    pub fn text_in_group(&self, user: i64, group: i64, text: &str) {
        self.push(json!({"message": {"message_id": 1, "from": {"id": user, "first_name": "T"}, "chat": {"id": group}, "text": text}}));
    }

    pub fn press_from(&self, user: i64, message: i64, data: &str) {
        self.push(json!({"callback_query": {"id": "cb", "from": {"id": user, "first_name": "T"}, "message": {"message_id": message, "chat": {"id": user}}, "data": data}}));
    }

    pub fn log(&self) -> Vec<Sent> {
        self.state.lock().unwrap().log.clone()
    }

    pub fn count(&self) -> usize {
        self.state.lock().unwrap().log.len()
    }

    /// The text and buttons a message has now (after edits).
    pub fn current(&self, message: i64) -> Option<(String, Vec<(String, String)>)> {
        self.state.lock().unwrap().current.get(&message).cloned()
    }

    /// The newest message that has a button with this data, as it is now.
    pub fn message_with_button(&self, data: &str) -> Option<i64> {
        let state = self.state.lock().unwrap();
        let mut ids: Vec<_> = state.current.iter().filter(|(_, (_, buttons))| buttons.iter().any(|(_, d)| d == data)).map(|(id, _)| *id).collect();
        ids.sort();
        ids.pop()
    }

    pub fn fail_next(&self, status: u16, body: Value) {
        self.state.lock().unwrap().failures.push_back((status, body));
    }

    pub fn refused(&self) -> usize {
        self.state.lock().unwrap().refused_tokens
    }

    /// Every text sent (not edits), oldest first.
    pub fn texts(&self) -> Vec<String> {
        self.log().into_iter().filter(|sent| sent.method == "sendMessage").map(|sent| sent.text).collect()
    }
}

// ---- Graph

#[derive(Debug, Clone, Default)]
pub struct Call {
    pub method: String,
    pub url: String,
    pub form: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body_len: usize,
}

#[derive(Default)]
struct GraphState {
    calls: Vec<Call>,
    /// The answers to "how far is the container", one per poll, the last one repeating.
    statuses: VecDeque<String>,
    publish_replies: VecDeque<(u16, Value)>,
    create_replies: VecDeque<(u16, Value)>,
    published: usize,
}

#[derive(Clone)]
pub struct FakeGraph {
    pub base: String,
    state: Arc<Mutex<GraphState>>,
}

impl FakeGraph {
    pub fn start() -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("a port");
        let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().expect("ip").port());
        let state = Arc::new(Mutex::new(GraphState::default()));
        let shared = state.clone();
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let mut body = Vec::new();
                let _ = request.as_reader().read_to_end(&mut body);
                let url = request.url().to_string();
                let method = request.method().to_string();
                let headers: HashMap<String, String> = request.headers().iter().map(|h| (h.field.as_str().as_str().to_lowercase(), h.value.to_string())).collect();
                let is_form = headers.get("content-type").is_some_and(|t| t.contains("urlencoded"));
                let form = if is_form { pairs(&String::from_utf8_lossy(&body)) } else { HashMap::new() };
                let (status, json) = Self::route(&shared, Call { method, url, form, headers, body_len: body.len() });
                let response = tiny_http::Response::from_string(json.to_string()).with_status_code(status).with_header(tiny_http::Header::from_bytes("Content-Type", "application/json").unwrap());
                let _ = request.respond(response);
            }
        });
        Self { base, state }
    }

    fn route(state: &Arc<Mutex<GraphState>>, call: Call) -> (u16, Value) {
        let mut state = state.lock().unwrap();
        let path = call.url.split('?').next().unwrap_or("").to_string();
        let query = pairs(call.url.split_once('?').map_or("", |(_, query)| query));
        let fields = query.get("fields").cloned().unwrap_or_default();
        state.calls.push(call.clone());
        let ok = |json: Value| (200, json);
        if path.starts_with("/ig-api-upload/") {
            return ok(json!({"success": true, "message": "Upload successful."}));
        }
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        // parts[0] is the version
        let tail = parts.get(1..).unwrap_or(&[]).join("/");
        match (call.method.as_str(), tail.as_str()) {
            ("POST", t) if t.ends_with("/media") => state.create_replies.pop_front().unwrap_or_else(|| ok(json!({"id": "CONTAINER1", "uri": "https://rupload.example/ignored"}))),
            ("POST", t) if t.ends_with("/media_publish") => match state.publish_replies.pop_front() {
                Some(reply) => reply,
                None => {
                    state.published += 1;
                    ok(json!({"id": format!("MEDIA{}", state.published)}))
                }
            },
            ("GET", "me/accounts") => ok(json!({"data": [
                {"id": "PAGE1", "name": "Podcast FB Page", "access_token": "PAGETOKEN1xxxxxxxxxxxxxxxx", "instagram_business_account": {"id": "17841400000001", "username": "podcastpage"}},
                {"id": "PAGE2", "name": "Gaming FB Page", "access_token": "PAGETOKEN2xxxxxxxxxxxxxxxx", "instagram_business_account": {"id": "17841400000002", "username": "gamingpage"}},
                {"id": "PAGE3", "name": "No Instagram Page", "access_token": "PAGETOKEN3xxxxxxxxxxxxxxxx"}
            ]})),
            ("GET", "oauth/access_token") => ok(json!({"access_token": "LONGUSERTOKENxxxxxxxxxxxxxxxx", "expires_in": 5183944})),
            ("GET", "debug_token") => ok(json!({"data": {"is_valid": true, "expires_at": 0}})),
            ("GET", t) if t.starts_with("CONTAINER") || t.starts_with("MEDIA") => {
                if fields.contains("permalink") {
                    return ok(json!({"permalink": "https://www.instagram.com/reel/TEST123/", "id": t}));
                }
                let status = if state.statuses.len() > 1 { state.statuses.pop_front().unwrap() } else { state.statuses.front().cloned().unwrap_or_else(|| "FINISHED".into()) };
                ok(json!({"status_code": status, "id": t}))
            }
            ("GET", t) if t.starts_with("1784") => ok(json!({"username": if t.ends_with("1") { "podcastpage" } else { "gamingpage" }, "id": t})),
            _ => (404, json!({"error": {"message": "Unsupported get request", "code": 100}})),
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    pub fn statuses(&self, statuses: &[&str]) {
        self.state.lock().unwrap().statuses = statuses.iter().map(|s| s.to_string()).collect();
    }

    pub fn publish_reply(&self, status: u16, body: Value) {
        self.state.lock().unwrap().publish_replies.push_back((status, body));
    }

    pub fn create_reply(&self, status: u16, body: Value) {
        self.state.lock().unwrap().create_replies.push_back((status, body));
    }

    pub fn publishes(&self) -> usize {
        self.calls().iter().filter(|call| call.url.contains("/media_publish")).count()
    }
}

// ---- the engine that makes clips from nothing

pub struct FakeEngine {
    pub finds: Mutex<Vec<FindRequest>>,
    pub exports: Mutex<Vec<(String, Vec<String>)>>,
    /// What `progress` answers for the find job, one per call; the last one repeats.
    pub script: Mutex<VecDeque<Progress>>,
    pub clips: Mutex<Vec<ClipInfo>>,
    pub refuse: Mutex<Option<String>>,
}

impl FakeEngine {
    pub fn new(dir: &std::path::Path, titles: &[(&str, f64)]) -> Arc<Self> {
        std::fs::create_dir_all(dir).unwrap();
        let clips = titles
            .iter()
            .enumerate()
            .map(|(index, (title, score))| {
                let file = dir.join(format!("clip{index}.mp4"));
                std::fs::write(&file, vec![7u8; 2048]).unwrap();
                ClipInfo { clip_id: format!("clip{index}"), title: title.to_string(), score: *score, label: if *score >= 8.0 { "Banger" } else { "Good" }.into(), seconds: 31.4, caption: format!("Caption for {title} #fun #clip"), file: Some(file), cover: None }
            })
            .collect();
        Arc::new(Self {
            finds: Mutex::new(Vec::new()),
            exports: Mutex::new(Vec::new()),
            script: Mutex::new(VecDeque::new()),
            clips: Mutex::new(clips),
            refuse: Mutex::new(None),
        })
    }

    pub fn progress_script(&self, steps: Vec<Progress>) {
        *self.script.lock().unwrap() = steps.into();
    }
}

pub fn running(text: &str) -> Progress {
    Progress { phase: Phase::Running, text: text.into(), title: Some("The Big Podcast Episode".into()), video_key: None }
}

pub fn done() -> Progress {
    Progress { phase: Phase::Done, text: "done".into(), title: Some("The Big Podcast Episode".into()), video_key: Some("youtube-abc".into()) }
}

pub struct SharedEngine(pub Arc<FakeEngine>);

impl Engine for SharedEngine {
    fn find(&self, request: &FindRequest) -> Result<i64> {
        if let Some(why) = self.0.refuse.lock().unwrap().clone() {
            return Err(anyhow::anyhow!(clipkit_engine::problem::Problem::new(clipkit_engine::problem::Code::BadInput, why)));
        }
        self.0.finds.lock().unwrap().push(request.clone());
        Ok(1)
    }

    fn progress(&self, job: i64) -> Progress {
        if job == 2 {
            return done();
        }
        let mut script = self.0.script.lock().unwrap();
        if script.len() > 1 {
            script.pop_front().unwrap()
        } else {
            script.front().cloned().unwrap_or_else(done)
        }
    }

    fn export(&self, video_key: &str, ids: &[String]) -> Result<i64> {
        self.0.exports.lock().unwrap().push((video_key.to_string(), ids.to_vec()));
        Ok(2)
    }

    fn clips(&self, _video_key: &str) -> Result<Vec<ClipInfo>> {
        Ok(self.0.clips.lock().unwrap().clone())
    }

    fn cancel(&self, _job: i64) {}
}

// ---- a publisher that follows a script

pub enum Step {
    Ok,
    Fail(Failure),
}

pub struct ScriptedPublisher {
    pub steps: Mutex<VecDeque<Step>>,
    pub calls: Mutex<Vec<(String, Option<String>)>>,
    pub pause: std::time::Duration,
    pub checks: Mutex<VecDeque<Result<Option<Published>, Failure>>>,
}

impl ScriptedPublisher {
    pub fn new(steps: Vec<Step>) -> Arc<Self> {
        Arc::new(Self { steps: Mutex::new(steps.into()), calls: Mutex::new(Vec::new()), pause: std::time::Duration::ZERO, checks: Mutex::new(VecDeque::new()) })
    }

    pub fn calls(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

pub struct SharedPublisher(pub Arc<ScriptedPublisher>);

impl Publisher for SharedPublisher {
    fn publish(&self, job: &PostJob) -> Result<Published, Failure> {
        self.0.calls.lock().unwrap().push((job.account.name.clone(), job.container.clone()));
        std::thread::sleep(self.0.pause);
        match self.0.steps.lock().unwrap().pop_front().unwrap_or(Step::Ok) {
            Step::Ok => {
                (job.progress)(PostPhase::Container, Some("CONTAINER-S"));
                (job.progress)(PostPhase::Publish, None);
                Ok(Published { media_id: "MEDIA-S".into(), permalink: Some("https://www.instagram.com/reel/SCRIPTED/".into()), pretend: false })
            }
            Step::Fail(failure) => {
                (job.progress)(PostPhase::Container, Some("CONTAINER-S"));
                Err(failure)
            }
        }
    }

    fn check(&self, _account: &Account, _container: &str) -> Result<Option<Published>, Failure> {
        self.0.checks.lock().unwrap().pop_front().unwrap_or(Ok(None))
    }

    fn who(&self, account: &Account) -> Result<String, Failure> {
        Ok(account.name.clone())
    }
}

// ---- everything together

pub struct Harness {
    pub ctx: Arc<Ctx>,
    pub tg: FakeTelegram,
    pub clock: Arc<AtomicI64>,
    pub engine: Arc<FakeEngine>,
    pub dir: std::path::PathBuf,
}

/// 2026-11-27 15:00 in Kolkata (09:30 UTC), a Friday.
pub const START: i64 = 1_795_771_800;

pub fn scratch(name: &str) -> std::path::PathBuf {
    let dir = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("autopilot-test-{name}-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

impl Harness {
    /// A running setup with the owner already paired, the practice page, and the given publisher.
    pub fn with(name: &str, publisher: Box<dyn Publisher>, paired: bool) -> Self {
        let dir = scratch(name);
        let tg = FakeTelegram::start();
        let engine = FakeEngine::new(&dir.join("clips"), &[("Why sleep matters", 8.7), ("The hot take", 7.2)]);
        let store = Store::open(&dir.join("autopilot.db")).unwrap();
        let clock = Arc::new(AtomicI64::new(START));
        let config = Config { owner_user_id: paired.then_some(OWNER), ..Config::default() };
        let mut ctx = Ctx::new(store, Telegram::new(&tg.base, TOKEN), Box::new(SharedEngine(engine.clone())), publisher, config).unwrap();
        let ticking = clock.clone();
        ctx.clock = Box::new(move || ticking.load(Ordering::SeqCst));
        crate::bot::startup(&ctx).unwrap();
        Self { ctx: Arc::new(ctx), tg, clock, engine, dir }
    }

    pub fn new(name: &str) -> Self {
        Self::with(name, Box::new(crate::ig::DryRun), true)
    }

    pub fn advance(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }

    /// The owner says something; the bot listens once.
    pub fn say(&self, text: &str) {
        self.tg.text_from(OWNER, text);
        crate::bot::poll_once(&self.ctx, 0).unwrap();
    }

    /// The owner presses the newest button with this data.
    pub fn press(&self, data: &str) {
        let message = self.tg.message_with_button(data).unwrap_or_else(|| panic!("no message has a button {data}: {:#?}", self.tg.log().iter().rev().take(4).collect::<Vec<_>>()));
        self.tg.press_from(OWNER, message, data);
        crate::bot::poll_once(&self.ctx, 0).unwrap();
    }

    pub fn jobs(&self) {
        crate::jobs::tick(&self.ctx).unwrap();
    }

    pub fn post_round(&self) {
        crate::queue::tick(&self.ctx).unwrap();
    }

    /// The newest text sent (not an edit) that contains `needle`.
    pub fn last_text(&self, needle: &str) -> Option<String> {
        self.tg.texts().into_iter().rev().find(|text| text.contains(needle))
    }
}
