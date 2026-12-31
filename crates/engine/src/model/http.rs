//! What the API providers (Anthropic, Gemini, OpenRouter) share: one POST with the retries, and what a failed one means.
//!
//! A request that comes back 429, 529 or 5xx is tried again after a pause, at most three tries in all. Every other failure is
//! turned into one [`Problem`] (a rejected key, no money left on the account, too busy, overloaded, down).
//!
//! In Clipkit Cloud the key is the operator's, so what a person is told never says "check your key" or quotes the provider's
//! own words: it says the AI is not available (or busy) right now, and the real reason goes to the log only.
//!
//! Every base URL can be set in the environment (`CLIPKIT_ANTHROPIC_BASE_URL`, ...), which is how the tests point a provider at a
//! fake server on this computer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::Result;
use serde_json::Value;

use crate::problem::{Code, Problem};

/// How many times a request is made in all (the first and the tries again).
pub const TRIES: usize = 3;
/// The longest pause a `retry-after` is obeyed for.
const LONGEST_PAUSE: Duration = Duration::from_secs(20);

/// Who a request goes to, as people and the log know it.
#[derive(Debug, Clone)]
pub struct Service {
    pub label: String,
    pub id: String,
}

impl Service {
    pub fn new(label: &str, id: &str) -> Self {
        Self { label: label.into(), id: id.into() }
    }
}

pub struct Request<'a> {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: &'a Value,
    /// The most a whole non-streaming request may take, or for a stream how long it may be silent.
    pub timeout: Duration,
    pub stream: bool,
    pub stop: Option<&'a AtomicBool>,
}

/// The base URL of a provider: what `variable` says, else `default`, with no `/` at the end.
pub fn base_url(variable: &str, default: &str) -> String {
    std::env::var(variable)
        .ok()
        .map(|url| url.trim().to_string())
        .filter(|url| !url.is_empty())
        .unwrap_or_else(|| default.to_string())
        .trim_end_matches('/')
        .to_string()
}

/// The pause before try number `attempt` (1 is the first try again). `CLIPKIT_AI_BACKOFF_MS` sets the first (default 1000).
fn pause(attempt: usize, retry_after: Option<Duration>) -> Duration {
    // A test never waits a second between tries.
    let default = if cfg!(test) { 1 } else { 1000 };
    let base: u64 = std::env::var("CLIPKIT_AI_BACKOFF_MS").ok().and_then(|text| text.parse().ok()).unwrap_or(default);
    let own = Duration::from_millis(base.saturating_mul(3u64.saturating_pow(attempt as u32 - 1)));
    retry_after.map_or(own, |asked| asked.min(LONGEST_PAUSE)).max(own.min(LONGEST_PAUSE))
}

/// Waits `time`, looking at the stop switch while it does.
fn wait(time: Duration, stop: Option<&AtomicBool>) -> Result<()> {
    let end = std::time::Instant::now() + time;
    while std::time::Instant::now() < end {
        if stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
            return Err(Problem::cancelled().into());
        }
        std::thread::sleep(Duration::from_millis(20).min(time));
    }
    Ok(())
}

/// Sends the request and gives the reply when it is a success. A failure that can pass is tried again.
pub fn post(service: &Service, request: &Request) -> Result<ureq::Response> {
    let mut attempt = 0;
    loop {
        attempt += 1;
        if request.stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
            return Err(Problem::cancelled().into());
        }
        let mut builder = ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15));
        builder = if request.stream { builder.timeout_read(request.timeout) } else { builder.timeout(request.timeout) };
        let mut call = builder.build().post(&request.url).set("content-type", "application/json");
        for (name, value) in &request.headers {
            call = call.set(name, value);
        }
        match call.send_json(request.body) {
            Ok(response) => return Ok(response),
            Err(ureq::Error::Status(status, response)) => {
                let retry_after = response.header("retry-after").and_then(|text| text.trim().parse::<u64>().ok()).map(Duration::from_secs);
                let body: Value = response.into_json().unwrap_or(Value::Null);
                if passes(status) && attempt < TRIES {
                    tracing::warn!(provider = service.id, status, attempt, "the AI service turned a request away: trying again");
                    wait(pause(attempt, retry_after), request.stop)?;
                    continue;
                }
                return Err(problem_for(service, status, &body).into());
            }
            Err(other) => {
                return Err(Problem::from_request(&service.label, &service.id, other, |_| None).into());
            }
        }
    }
}

/// A refusal that is worth asking again after a pause: too many requests, overloaded, trouble at the other end.
fn passes(status: u16) -> bool {
    matches!(status, 429 | 529 | 500..=599)
}

/// The reason in a provider's own words: Anthropic, OpenAI and OpenRouter put it under `error.message`, Google sometimes in a list.
fn said(body: &Value) -> Option<String> {
    ["/error/message", "/0/error/message", "/message"]
        .iter()
        .find_map(|pointer| body.pointer(pointer).and_then(Value::as_str))
        .map(str::to_string)
}

/// What a refusal with `status` and `body` means, for the person (or in the cloud, for whoever is using the operator's key).
pub fn problem_for(service: &Service, status: u16, body: &Value) -> Problem {
    problem_in(service, status, body, crate::mode::on_a_server())
}

fn problem_in(service: &Service, status: u16, body: &Value, cloud: bool) -> Problem {
    let said = said(body);
    let (label, id) = (service.label.as_str(), service.id.as_str());
    let lowered = said.as_deref().unwrap_or_default().to_lowercase();
    let kind = body.pointer("/error/type").and_then(Value::as_str).unwrap_or_default();
    let out_of_money = status == 402
        || lowered.contains("credit balance")
        || lowered.contains("insufficient")
        || lowered.contains("billing")
        || lowered.contains("out of credit");
    let bad_key = matches!(status, 401 | 403) || lowered.contains("api key not valid") || lowered.contains("invalid api key") || kind == "authentication_error";
    let problem = if out_of_money {
        Problem::no_credit(label, id)
    } else if bad_key {
        Problem::from_http(label, id, if status == 403 { 403 } else { 401 }, None)
    } else if status == 529 || kind == "overloaded_error" || lowered.contains("overloaded") {
        Problem::overloaded(label, id)
    } else if status == 400 || status == 413 || status == 422 {
        Problem::new(Code::Refused, format!("{label} refused the request.")).about(id)
    } else {
        Problem::from_http(label, id, status, None)
    };
    // A server's logs hold no provider text.
    tracing::warn!(provider = id, status, kind, said = said.as_deref().filter(|_| !cloud).unwrap_or_default(), "an AI request was refused");
    if cloud {
        return cloud_safe(problem, id, status);
    }
    match said {
        Some(said) if problem.code == Code::Refused => Problem::new(Code::Refused, format!("{label} refused the request: {said}")).about(id).detail(format!("HTTP {status}")),
        _ => problem.detail(format!("HTTP {status}")),
    }
}

/// The same problem as a person of Clipkit Cloud is told it: never about a key or an account they do not have, never in the provider's words.
fn cloud_safe(problem: Problem, id: &str, status: u16) -> Problem {
    let detail = format!("HTTP {status}");
    let safe = match problem.code {
        Code::NoCredit | Code::KeyRefused | Code::NoKey => {
            Problem::new(Code::ServiceDown, "The AI service is not available right now.").fix("We have been told. Try again in a little while.")
        }
        Code::Busy => Problem::new(Code::Busy, "The AI service is busy right now.").fix("Wait a minute and try again."),
        Code::ServiceDown => Problem::new(Code::ServiceDown, "The AI service is having trouble right now.").fix("Try again in a few minutes."),
        Code::Refused => Problem::new(Code::Refused, "The AI service could not take this request."),
        _ => problem,
    };
    safe.about(id).detail(detail)
}

/// The pieces of an event stream (`data: ...` lines) a reply is made of, one at a time, until it ends. `on_line` gets each `data:`
/// payload (and the `event:` name before it, when there is one) and says whether to go on. The stop switch is looked at between
/// lines; a stream silent for the request's whole timeout is a stall.
pub fn read_events(response: ureq::Response, stop: Option<&AtomicBool>, mut on_event: impl FnMut(&str, &str) -> Result<bool>) -> Result<()> {
    use std::io::{BufRead, BufReader, ErrorKind};
    let mut reader = BufReader::new(response.into_reader());
    let mut event = String::new();
    let mut line = Vec::new();
    loop {
        if stop.is_some_and(|stop| stop.load(Ordering::Relaxed)) {
            return Err(Problem::cancelled().into());
        }
        match reader.read_until(b'\n', &mut line) {
            Ok(0) => return Ok(()),
            Ok(_) => {
                if !line.ends_with(b"\n") {
                    continue;
                }
                let text = String::from_utf8_lossy(&line).trim_end().to_string();
                line.clear();
                if let Some(name) = text.strip_prefix("event:") {
                    event = name.trim().to_string();
                } else if let Some(data) = text.strip_prefix("data:") {
                    if !on_event(&event, data.trim())? {
                        return Ok(());
                    }
                } else if text.is_empty() {
                    event.clear();
                }
            }
            Err(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                // The service has said nothing for the whole timeout: that is a stall, not a pause.
                return Err(Problem::new(Code::TookTooLong, "The AI service went quiet in the middle of an answer.").fix("Try again.").into());
            }
            Err(error) => return Err(Problem::new(Code::Interrupted, "The answer from the AI service was cut off.").fix("Try again.").detail(error.to_string()).into()),
        }
    }
}

#[cfg(test)]
pub mod fake {
    //! A fake AI service on this computer: answers each connection with the next canned reply and keeps the requests.

    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    pub struct Reply {
        pub status: &'static str,
        pub content_type: &'static str,
        pub headers: Vec<(&'static str, String)>,
        pub body: String,
    }

    impl Reply {
        pub fn json(status: &'static str, body: serde_json::Value) -> Self {
            Self { status, content_type: "application/json", headers: Vec::new(), body: body.to_string() }
        }

        pub fn sse(events: &[(&str, serde_json::Value)]) -> Self {
            let body: String = events.iter().map(|(name, data)| if name.is_empty() { format!("data: {data}\n\n") } else { format!("event: {name}\ndata: {data}\n\n") }).collect();
            Self { status: "200 OK", content_type: "text/event-stream", headers: Vec::new(), body }
        }
    }

    pub struct Server {
        pub url: String,
        pub requests: Arc<Mutex<Vec<String>>>,
    }

    impl Server {
        /// The `n`th request received, as text (head and body).
        pub fn request(&self, n: usize) -> String {
            self.requests.lock().unwrap()[n].clone()
        }

        pub fn count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    /// Serves `replies` in order, one per connection; further connections get a 500.
    pub fn serve(replies: Vec<Reply>) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = requests.clone();
        let replies = Arc::new(Mutex::new(replies.into_iter().collect::<std::collections::VecDeque<_>>()));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let (seen, replies) = (seen.clone(), replies.clone());
                thread::spawn(move || {
                    let mut reader = BufReader::new(stream);
                    let mut head = String::new();
                    let mut length = 0;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                            length = value.trim().parse().unwrap_or(0);
                        }
                        head.push_str(&line);
                        if line == "\r\n" {
                            break;
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    head.push_str(&String::from_utf8_lossy(&body));
                    seen.lock().unwrap().push(head);
                    let reply = replies.lock().unwrap().pop_front().unwrap_or(Reply::json("500 Internal Server Error", serde_json::json!({"error": {"message": "no more replies"}})));
                    let extra: String = reply.headers.iter().map(|(name, value)| format!("{name}: {value}\r\n")).collect();
                    let text = format!("HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n{extra}Connection: close\r\n\r\n{}", reply.status, reply.content_type, reply.body.len(), reply.body);
                    let _ = reader.get_mut().write_all(text.as_bytes());
                });
            }
        });
        Server { url, requests }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{serve, Reply};
    use super::*;
    use serde_json::json;

    fn request<'a>(url: String, body: &'a Value) -> Request<'a> {
        Request { url, headers: vec![("x-api-key", "k".into())], body, timeout: Duration::from_secs(5), stream: false, stop: None }
    }

    #[test]
    fn a_busy_service_is_asked_again_up_to_three_tries_and_then_is_a_problem() {
        let server = serve(vec![
            Reply::json("429 Too Many Requests", json!({"error": {"message": "slow down"}})),
            Reply::json("529 Overloaded", json!({"error": {"type": "overloaded_error", "message": "x"}})),
            Reply::json("500 Internal Server Error", json!({})),
            Reply::json("200 OK", json!({})),
        ]);
        let body = json!({});
        let error = post(&Service::new("Test", "test"), &request(server.url.clone(), &body)).err().unwrap();
        assert_eq!(Problem::of(&error).code, Code::ServiceDown);
        assert_eq!(server.count(), 3, "three tries and no more");
    }

    #[test]
    fn a_try_again_that_works_gives_the_reply() {
        let server = serve(vec![Reply::json("529 x", json!({})), Reply::json("200 OK", json!({"ok": true}))]);
        let body = json!({});
        let reply: Value = post(&Service::new("Test", "test"), &request(server.url.clone(), &body)).unwrap().into_json().unwrap();
        assert_eq!(reply, json!({"ok": true}));
        assert_eq!(server.count(), 2);
    }

    #[test]
    fn a_rejected_key_or_an_empty_account_is_not_asked_again() {
        for (status, body, code) in [
            ("401 Unauthorized", json!({"error": {"type": "authentication_error", "message": "invalid x-api-key"}}), Code::KeyRefused),
            ("400 Bad Request", json!({"error": {"type": "invalid_request_error", "message": "Your credit balance is too low to access the API."}}), Code::NoCredit),
            ("402 Payment Required", json!({"error": {"message": "Insufficient credits"}}), Code::NoCredit),
            ("400 Bad Request", json!([{"error": {"message": "API key not valid. Please pass a valid API key."}}]), Code::KeyRefused),
        ] {
            let server = serve(vec![Reply::json(status, body)]);
            let json = json!({});
            let error = post(&Service::new("Test", "test"), &request(server.url.clone(), &json)).err().unwrap();
            assert_eq!(Problem::of(&error).code, code, "{status}");
            assert_eq!(server.count(), 1);
        }
    }

    #[test]
    fn in_the_cloud_a_person_is_never_told_about_a_key_or_given_the_providers_words() {
        let service = Service::new("Anthropic", "anthropic");
        let rejected = problem_in(&service, 401, &json!({"error": {"message": "invalid x-api-key sk-ant-secret"}}), true);
        let empty = problem_in(&service, 400, &json!({"error": {"message": "Your credit balance is too low"}}), true);
        let odd = problem_in(&service, 400, &json!({"error": {"message": "prompt mentions sk-ant-secret"}}), true);
        let busy = problem_in(&service, 429, &json!({}), true);
        for problem in [&rejected, &empty, &odd, &busy] {
            let text = format!("{problem:?}");
            assert!(!text.contains("sk-ant") && !text.to_lowercase().contains("key") && !text.contains("credit balance"), "{text}");
        }
        assert_eq!((rejected.code, empty.code, busy.code), (Code::ServiceDown, Code::ServiceDown, Code::Busy));
        assert_eq!(odd.code, Code::Refused);
    }

    #[test]
    fn a_stop_ends_the_wait_between_tries() {
        let mut slow = Reply::json("529 x", json!({}));
        slow.headers.push(("Retry-After", "60".into()));
        let server = serve(vec![slow]);
        let stop = AtomicBool::new(false);
        let body = json!({});
        let mut sent = request(server.url.clone(), &body);
        sent.stop = Some(&stop);
        let result = std::thread::scope(|scope| {
            let handle = scope.spawn(|| post(&Service::new("Test", "test"), &sent));
            std::thread::sleep(Duration::from_millis(300));
            stop.store(true, Ordering::Relaxed);
            handle.join().unwrap()
        });
        assert!(Problem::is_cancelled(&result.err().unwrap()));
    }
}
