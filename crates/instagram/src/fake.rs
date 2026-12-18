//! A stand-in for Meta, on a local port (real HTTP, like the real thing): the Facebook login dialog, the Graph API calls Clipkit makes and the
//! video upload. The tests run against it, and so does the app's practice mode (`CLIPKIT_IG_PRACTICE`), so that the whole flow can be walked, and the
//! window checked, with no Meta app and nothing posted anywhere.
//!
//! What it does is what Meta does in the documentation, in the order Clipkit asks it. It can also be told to fail in the ways that matter
//! (see [`Trouble`]) and it writes down every call (see [`FakeMeta::calls`]).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::graph::pairs;

mod ads;
pub use ads::{AdObject, Review};

/// One call the fake got.
#[derive(Debug, Clone, Default)]
pub struct Call {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub form: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body_len: usize,
}

/// A way for the fake to go wrong, for the practice mode (`CLIPKIT_IG_PRACTICE=<name>`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Everything works.
    None,
    /// Putting the cover picture on the Page is refused (the permission is missing).
    Cover,
    /// Making the container is refused with a plain reason.
    Post,
    /// Profile-visit ads are refused (the ad account has no access to them): a boost to Instagram profile visits fails and is cleaned up.
    Boost,
}

impl Trouble {
    pub fn from_word(word: &str) -> Self {
        match word {
            "cover" | "cover-fails" => Trouble::Cover,
            "post" | "post-fails" => Trouble::Post,
            "boost" | "boost-fails" => Trouble::Boost,
            _ => Trouble::None,
        }
    }
}

struct State {
    calls: Vec<Call>,
    trouble: Trouble,
    /// Answers waiting to be given instead of the usual ones: `(a word the path holds, status, body)`.
    failures: VecDeque<(String, u16, Value)>,
    /// Which answers "how far is the container" gives, one per poll, the last repeating. Empty: two "IN_PROGRESS" then "FINISHED".
    statuses: VecDeque<String>,
    polls: HashMap<String, usize>,
    /// How many polls of a container answer "IN_PROGRESS" before "FINISHED" (when `statuses` is empty).
    in_progress_polls: usize,
    /// How long "publish" takes to answer.
    publish_takes: Duration,
    /// The bytes of each container's video received so far, and the size it was announced as.
    uploads: HashMap<String, (u64, u64)>,
    containers: usize,
    published: usize,
    photos: usize,
    base: String,
    /// The container ids of what was published.
    live: Vec<String>,
    /// Numbers to give for a post's insights instead of the usual ones: `(media id, metric, value)`.
    numbers: Vec<(String, String, i64)>,
    /// Metrics the fake does not know for Reels (asking for one fails the whole request, as Meta does).
    unknown_metrics: Vec<String>,
    /// Metrics for which the fake says "no data yet" (they are left out of the answer).
    missing_metrics: Vec<String>,
    ads: ads::AdsState,
}

#[derive(Clone)]
pub struct FakeMeta {
    pub base: String,
    state: Arc<Mutex<State>>,
}

/// The value of the access token the fake gives for a login code.
pub const SHORT_TOKEN: &str = "EAAFAKEshortlivedusertoken0000000000";
pub const LONG_TOKEN: &str = "EAAFAKElonglivedusertoken00000000000";

/// The Page token of the n-th fake Page.
pub fn page_token(n: usize) -> String {
    format!("EAAFAKEpagetoken{n}000000000000000")
}

impl FakeMeta {
    pub fn start() -> Self {
        Self::start_with(Trouble::None)
    }

    pub fn start_with(trouble: Trouble) -> Self {
        let server = tiny_http::Server::http("127.0.0.1:0").expect("a port");
        let base = format!("http://127.0.0.1:{}", server.server_addr().to_ip().expect("ip").port());
        let state = Arc::new(Mutex::new(State {
            calls: Vec::new(),
            trouble,
            failures: VecDeque::new(),
            statuses: VecDeque::new(),
            polls: HashMap::new(),
            in_progress_polls: 2,
            publish_takes: Duration::ZERO,
            uploads: HashMap::new(),
            containers: 0,
            published: 0,
            photos: 0,
            base: base.clone(),
            live: Vec::new(),
            numbers: Vec::new(),
            unknown_metrics: Vec::new(),
            missing_metrics: Vec::new(),
            ads: ads::AdsState::default(),
        }));
        if trouble == Trouble::Boost {
            state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).ads.no_profile_visit = true;
        }
        let shared = state.clone();
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                let mut body = Vec::new();
                let _ = request.as_reader().read_to_end(&mut body);
                let url = request.url().to_string();
                let headers: HashMap<String, String> = request.headers().iter().map(|h| (h.field.as_str().as_str().to_lowercase(), h.value.to_string())).collect();
                let is_form = headers.get("content-type").is_some_and(|kind| kind.contains("urlencoded"));
                let call = Call {
                    method: request.method().to_string(),
                    path: url.split('?').next().unwrap_or("").to_string(),
                    query: pairs(url.split_once('?').map_or("", |(_, query)| query)).into_iter().collect(),
                    form: if is_form { pairs(&String::from_utf8_lossy(&body)).into_iter().collect() } else { HashMap::new() },
                    headers,
                    body_len: body.len(),
                };
                let publishing = call.path.ends_with("/media_publish");
                let reply = Self::route(&shared, call, &body);
                if publishing {
                    let takes = shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).publish_takes;
                    std::thread::sleep(takes);
                }
                let response = match reply {
                    Reply::Json(status, json) => tiny_http::Response::from_string(json.to_string()).with_status_code(status).with_header(header("Content-Type", "application/json")).boxed(),
                    Reply::Redirect(to) => tiny_http::Response::from_string("").with_status_code(302).with_header(header("Location", &to)).boxed(),
                    Reply::Bytes(bytes) => tiny_http::Response::from_data(bytes).with_header(header("Content-Type", "image/jpeg")).boxed(),
                };
                let _ = request.respond(response);
            }
        });
        Self { base, state }
    }

    fn route(state: &Arc<Mutex<State>>, call: Call, body: &[u8]) -> Reply {
        let mut state = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        state.calls.push(call.clone());
        if let Some(at) = state.failures.iter().position(|(word, _, _)| word.strip_prefix('$').map_or_else(|| call.path.contains(word.as_str()), |end| call.path.ends_with(end))) {
            let (_, status, json) = state.failures.remove(at).expect("it is there");
            return Reply::Json(status, json);
        }
        let ok = |json: Value| Reply::Json(200, json);
        let path = call.path.as_str();
        if let Some(rest) = path.strip_prefix("/ig-api-upload/") {
            // The video comes in one request or in chunks: `offset` is where this one starts and `file_size` the whole file's size.
            let container = rest.rsplit('/').next().unwrap_or("").to_string();
            let number = |name: &str| call.headers.get(name).and_then(|value| value.trim().parse::<u64>().ok());
            let (Some(offset), Some(size)) = (number("offset"), number("file_size")) else {
                return Reply::Json(400, json!({"error": {"message": "offset and file_size are needed", "code": 100}}));
            };
            // Starting at 0 again starts the video over.
            let (received, announced) = state.uploads.get(&container).copied().filter(|_| offset > 0).unwrap_or((0, size));
            if offset != received || size != announced || offset + body.len() as u64 > size {
                return Reply::Json(400, json!({"error": {"message": format!("The chunk starts at {offset} but {received} bytes are there"), "code": 100}}));
            }
            let received = received + body.len() as u64;
            state.uploads.insert(container, (received, size));
            return ok(json!({"success": true, "message": if received == size { "Upload successful." } else { "Chunk received." }}));
        }
        if path == "/fake-cover.jpg" {
            return Reply::Bytes(vec![0xFF, 0xD8, 0xFF, 0xD9]);
        }
        let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        // The first part is the version of the API.
        let tail = parts.get(1..).unwrap_or(&[]).join("/");
        let method = call.method.as_str();
        if let Some(reply) = ads::route(&mut state, &call, &tail) {
            return reply;
        }
        match (method, tail.as_str()) {
            // The login dialog: Facebook sends the browser straight back with a code.
            ("GET", "dialog/oauth") => {
                let redirect = call.query.get("redirect_uri").cloned().unwrap_or_default();
                let state_value = call.query.get("state").cloned().unwrap_or_default();
                let sep = if redirect.contains('?') { '&' } else { '?' };
                // Asking for the ads permissions and getting them: what makes the ads calls work from here on.
                if call.query.get("scope").is_some_and(|scope| scope.contains("ads_management")) {
                    state.ads.granted = true;
                }
                Reply::Redirect(format!("{redirect}{sep}code=FAKECODE&state={state_value}"))
            }
            ("GET", "oauth/access_token") => {
                if call.query.contains_key("code") {
                    if call.query.get("code").map(String::as_str) != Some("FAKECODE") {
                        return Reply::Json(400, json!({"error": {"message": "This authorization code has been used.", "code": 100}}));
                    }
                    ok(json!({"access_token": SHORT_TOKEN, "token_type": "bearer", "expires_in": 3600}))
                } else {
                    ok(json!({"access_token": LONG_TOKEN, "expires_in": 5183944}))
                }
            }
            ("GET", "me/accounts") => ok(json!({"data": [
                {"id": "PAGE1", "name": "Podcast FB Page", "access_token": page_token(1), "instagram_business_account": {"id": "17841400000001", "username": "podcastpage", "profile_picture_url": format!("{}/fake-cover.jpg", state.base)}},
                {"id": "PAGE2", "name": "Gaming FB Page", "access_token": page_token(2), "instagram_business_account": {"id": "17841400000002", "username": "gamingpage"}},
                {"id": "PAGE3", "name": "No Instagram Page", "access_token": page_token(3)}
            ]})),
            ("GET", "debug_token") => ok(json!({"data": {"is_valid": true, "expires_at": 0}})),
            ("POST", t) if t.ends_with("/photos") => {
                if state.trouble == Trouble::Cover {
                    return Reply::Json(403, json!({"error": {"message": "(#200) Requires pages_manage_posts permission to manage the object", "code": 200}}));
                }
                // The upload is multipart: the picture itself is in the body, and published=false is a part of it.
                if !String::from_utf8_lossy(body).contains("name=\"published\"\r\n\r\nfalse") {
                    return Reply::Json(400, json!({"error": {"message": "the photo would have been published", "code": 100}}));
                }
                state.photos += 1;
                ok(json!({"id": format!("PHOTO{}", state.photos)}))
            }
            ("GET", t) if t.starts_with("PHOTO") => ok(json!({"id": t, "images": [{"source": format!("{}/fake-cover.jpg", state.base), "width": 1080, "height": 1920}]})),
            ("DELETE", t) if t.starts_with("PHOTO") => ok(json!({"success": true})),
            ("POST", t) if t.ends_with("/media") => {
                if state.trouble == Trouble::Post {
                    return Reply::Json(400, json!({"error": {"message": "Media upload has failed", "code": 100, "error_subcode": 2207026, "error_user_msg": "The video format is not supported."}}));
                }
                state.containers += 1;
                ok(json!({"id": format!("CONTAINER{}", state.containers), "uri": format!("{}/ig-api-upload/{}/CONTAINER{}", state.base, parts[0], state.containers)}))
            }
            ("POST", t) if t.ends_with("/media_publish") => {
                state.published += 1;
                let container = call.form.get("creation_id").cloned().unwrap_or_default();
                state.live.push(container);
                ok(json!({"id": format!("MEDIA{}", state.published)}))
            }
            ("GET", t) if t.starts_with("CONTAINER") => {
                let fields = call.query.get("fields").cloned().unwrap_or_default();
                let polls = {
                    let polls = state.polls.entry(t.to_string()).or_insert(0);
                    *polls += 1;
                    *polls
                };
                let published = state.live.iter().any(|live| live == t);
                let status = if published {
                    "PUBLISHED".to_string()
                } else if state.statuses.len() > 1 {
                    state.statuses.pop_front().expect("two there")
                } else if let Some(last) = state.statuses.front() {
                    last.clone()
                } else if polls > state.in_progress_polls {
                    "FINISHED".to_string()
                } else {
                    "IN_PROGRESS".to_string()
                };
                let _ = fields;
                ok(json!({"status_code": status, "status": status, "id": t}))
            }
            ("GET", t) if t.starts_with("MEDIA") && t.ends_with("/insights") => {
                let media = t.trim_end_matches("/insights");
                let asked: Vec<String> = call.query.get("metric").map(|metric| metric.split(',').map(str::to_string).collect()).unwrap_or_default();
                if let Some(bad) = asked.iter().find(|metric| state.unknown_metrics.contains(metric)) {
                    return Reply::Json(400, json!({"error": {"message": format!("(#100) The following metrics are not supported for this media: [{bad}]"), "type": "OAuthException", "code": 100}}));
                }
                let n: i64 = media.trim_start_matches("MEDIA").parse().unwrap_or(1);
                let data: Vec<Value> = asked
                    .iter()
                    .filter(|metric| !state.missing_metrics.contains(metric))
                    .map(|metric| {
                        let usual = match metric.as_str() {
                            "views" => 1000 * n,
                            "reach" => 700 * n,
                            "likes" => 50 * n,
                            "comments" => 5 * n,
                            "shares" => 3 * n,
                            "saved" => 7 * n,
                            "total_interactions" => 65 * n,
                            "ig_reels_avg_watch_time" => 6500,
                            "ig_reels_video_view_total_time" => 1000 * n * 6500,
                            _ => 0,
                        };
                        let value = state.numbers.iter().rev().find(|(m, name, _)| m == media && name == metric).map_or(usual, |(_, _, value)| *value);
                        json!({"name": metric, "period": "lifetime", "values": [{"value": value}], "title": metric, "id": format!("{media}/insights/{metric}/lifetime")})
                    })
                    .collect();
                ok(json!({"data": data}))
            }
            ("GET", t) if t.starts_with("MEDIA") => {
                let n: i64 = t.trim_start_matches("MEDIA").parse().unwrap_or(1);
                ok(json!({"permalink": format!("https://www.instagram.com/reel/{t}/"), "id": t, "like_count": 50 * n, "comments_count": 5 * n, "thumbnail_url": format!("{}/fake-cover.jpg", state.base)}))
            }
            ("GET", t) if t.starts_with("1784") => {
                ok(json!({"username": if t.ends_with('1') { "podcastpage" } else { "gamingpage" }, "id": t, "profile_picture_url": format!("{}/fake-cover.jpg", state.base)}))
            }
            _ => Reply::Json(404, json!({"error": {"message": "Unsupported request", "code": 100}})),
        }
    }

    /// Every call so far, oldest first.
    pub fn calls(&self) -> Vec<Call> {
        self.lock().calls.clone()
    }

    /// The calls whose path ends with `tail`, with the method.
    pub fn calls_to(&self, method: &str, tail: &str) -> Vec<Call> {
        self.calls().into_iter().filter(|call| call.method == method && call.path.ends_with(tail)).collect()
    }

    /// The next call whose path holds `word` (or ends with it, when it starts with `$`) is answered with this instead.
    pub fn fail_next(&self, word: &str, status: u16, body: Value) {
        self.lock().failures.push_back((word.to_string(), status, body));
    }

    /// The answers to "how far is the container", one per poll, the last one repeating.
    pub fn statuses(&self, statuses: &[&str]) {
        self.lock().statuses = statuses.iter().map(|status| status.to_string()).collect();
    }

    /// How many polls of a container say "IN_PROGRESS" before it is "FINISHED" (two by default).
    pub fn slow_processing(&self, polls: usize) {
        self.lock().in_progress_polls = polls;
    }

    /// How long "publish" takes to answer.
    pub fn slow_publish(&self, takes: Duration) {
        self.lock().publish_takes = takes;
    }

    /// How many bytes of a container's video the fake has received, and whether all of them came.
    pub fn uploaded(&self, container: &str) -> (u64, bool) {
        self.lock().uploads.get(container).map_or((0, false), |(received, size)| (*received, received == size))
    }

    /// What the insights of a post say for one metric, instead of the usual number.
    pub fn set_insight(&self, media: &str, metric: &str, value: i64) {
        self.lock().numbers.push((media.to_string(), metric.to_string(), value));
    }

    /// Asking for this metric fails the whole insights request (Meta refuses a metric it does not know for the media type).
    pub fn refuse_metric(&self, metric: &str) {
        self.lock().unknown_metrics.push(metric.to_string());
    }

    /// This metric is left out of the answer, as when Instagram has no number for it yet.
    pub fn leave_out_metric(&self, metric: &str) {
        self.lock().missing_metrics.push(metric.to_string());
    }

    pub fn set_trouble(&self, trouble: Trouble) {
        self.lock().trouble = trouble;
    }

    /// How many posts were published.
    pub fn published(&self) -> usize {
        self.lock().published
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

enum Reply {
    Json(u16, Value),
    Redirect(String),
    Bytes(Vec<u8>),
}

fn header(name: &str, value: &str) -> tiny_http::Header {
    tiny_http::Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("a header")
}
