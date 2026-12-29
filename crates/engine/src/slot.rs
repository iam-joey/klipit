//! The worker's side of the heavy-job slot of Clipkit Cloud.
//!
//! Many people share one machine, so the gateway lets only a few videos be rendered at once (`CLIPKIT_MAX_HEAVY_JOBS`). Before the heavy part of a
//! job a worker asks the gateway for a slot and gives it back when the part ends. With `CLIPKIT_GATEWAY_URL` unset nothing here runs.
//!
//! The Slot API (the gateway's; the worker's own `CLIPKIT_TOKEN` is sent as `Authorization: Bearer <token>`):
//! - `POST {gateway}/internal/slot` with `{"job_id": n}`: `200 {"granted": true}` go ahead; `202 {"granted": false, "position": n}` wait a moment and
//!   ask again (the same call; the gateway keeps the place).
//! - `POST {gateway}/internal/slot/release` with `{"job_id": n}`: the part ended (done, failed or stopped), or the person stopped a job that was waiting.
//!
//! This is the only file that knows the shape; change it here if the gateway's changes.

use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use crate::export::Cancel;
use crate::problem::{Code, Problem};

/// How long to wait before asking again while all slots are taken.
pub const ASK_AGAIN: Duration = Duration::from_secs(2);
/// How many answers in a row may fail (gateway restarting) before the job is given up.
const MOST_FAILED: usize = 15;
/// One call to the gateway takes no longer than this.
const CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the gateway is and who this worker is to it.
#[derive(Debug, Clone)]
pub struct Gateway {
    pub(crate) url: String,
    pub(crate) token: Option<String>,
}

/// The gateway named by `CLIPKIT_GATEWAY_URL`, with this worker's `CLIPKIT_TOKEN`. None: no limit.
pub fn from_env() -> Option<Gateway> {
    let url = std::env::var("CLIPKIT_GATEWAY_URL").ok().map(|url| url.trim().trim_end_matches('/').to_string()).filter(|url| !url.is_empty())?;
    let token = std::env::var("CLIPKIT_TOKEN").ok().filter(|token| !token.is_empty());
    Some(Gateway { url, token })
}

/// A slot held. Giving it back is what dropping it does, so every way out of the heavy part (done, failed, stopped, a panic) releases it.
pub struct Slot {
    gateway: Gateway,
    job_id: i64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.gateway.release(self.job_id);
    }
}

impl Gateway {
    pub fn new(url: &str, token: Option<&str>) -> Self {
        Self { url: url.trim_end_matches('/').to_string(), token: token.map(str::to_string) }
    }

    /// One call: the status and the JSON answer.
    fn post(&self, path: &str, job_id: i64) -> Result<(u16, Value), String> {
        let agent = ureq::AgentBuilder::new().timeout(CALL_TIMEOUT).build();
        let mut request = agent.post(&format!("{}{path}", self.url));
        if let Some(token) = &self.token {
            request = request.set("Authorization", &format!("Bearer {token}"));
        }
        match request.send_json(json!({ "job_id": job_id })) {
            Ok(response) => {
                let status = response.status();
                Ok((status, response.into_json().unwrap_or(Value::Null)))
            }
            Err(ureq::Error::Status(status, _)) => Err(format!("the gateway answered {status}")),
            Err(error) => Err(error.to_string()),
        }
    }

    fn release(&self, job_id: i64) {
        // A slot that cannot be given back is the gateway's to take back (it knows when a worker is gone); nothing to do but say so.
        if let Err(error) = self.post("/internal/slot/release", job_id) {
            tracing::warn!(job_id, "could not give the slot back: {error}");
        }
    }

    /// Waits for a slot for `job_id`. While it waits, `waiting` is told the place in line (1 is next) at every answer. A stop (`cancel`) while waiting
    /// leaves the line and ends with [`Problem::cancelled`]. `every` is the time between asks.
    pub fn take(&self, job_id: i64, cancel: &Cancel, every: Duration, waiting: &mut dyn FnMut(usize)) -> Result<Slot> {
        let mut failed = 0;
        loop {
            if cancel.is_cancelled() {
                self.release(job_id);
                return Err(Problem::cancelled().into());
            }
            match self.post("/internal/slot", job_id) {
                Ok((_, answer)) if answer.get("granted").and_then(Value::as_bool) == Some(true) => {
                    // A stop that came while the answer was on its way: give it back at once.
                    let slot = Slot { gateway: self.clone(), job_id };
                    if cancel.is_cancelled() {
                        return Err(Problem::cancelled().into());
                    }
                    return Ok(slot);
                }
                Ok((_, answer)) => {
                    failed = 0;
                    waiting(answer.get("position").and_then(Value::as_u64).unwrap_or(1).max(1) as usize);
                }
                Err(error) => {
                    failed += 1;
                    tracing::warn!(job_id, failed, "asking for a slot failed: {error}");
                    if failed >= MOST_FAILED {
                        return Err(Problem::new(Code::ServiceDown, "The shared video queue is not answering.").fix("Try again in a minute.").detail(error).into());
                    }
                }
            }
            // Asked again after `every`, but a stop is seen at once.
            let until = std::time::Instant::now() + every;
            while std::time::Instant::now() < until && !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(20).min(every));
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    /// A tiny gateway: answers each request with what `answer(path, body, number of slot asks so far)` says (status and JSON), and keeps
    /// what it was asked, `path | Authorization | body`.
    pub(crate) struct Fake {
        pub(crate) address: String,
        pub(crate) seen: Arc<Mutex<Vec<String>>>,
    }

    pub(crate) fn fake(answer: impl Fn(&str, usize) -> (u16, &'static str) + Send + 'static) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            let mut asks = 0;
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let mut reader = BufReader::new(stream);
                let mut first = String::new();
                reader.read_line(&mut first).unwrap();
                let path = first.split_whitespace().nth(1).unwrap_or_default().to_string();
                let (mut length, mut auth) = (0, String::new());
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if line.trim().is_empty() {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if let Some(value) = lower.strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    if lower.starts_with("authorization:") {
                        auth = line.split_once(':').unwrap().1.trim().to_string();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(format!("{path} | {auth} | {}", String::from_utf8_lossy(&body)));
                let (status, text) = if path == "/internal/slot" {
                    asks += 1;
                    answer(&path, asks)
                } else {
                    answer(&path, asks)
                };
                let reply = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len());
                let _ = reader.get_mut().write_all(reply.as_bytes());
            }
        });
        Fake { address, seen }
    }

    const QUICK: Duration = Duration::from_millis(30);

    fn released(fake: &Fake) -> usize {
        fake.seen.lock().unwrap().iter().filter(|call| call.starts_with("/internal/slot/release")).count()
    }

    #[test]
    fn a_granted_slot_is_held_until_dropped_and_the_workers_token_is_sent() {
        let gateway = fake(|_, _| (200, r#"{"granted":true}"#));
        let client = Gateway::new(&gateway.address, Some("tok-1"));
        let slot = client.take(7, &Cancel::default(), QUICK, &mut |_| panic!("no waiting")).unwrap();
        assert_eq!(released(&gateway), 0);
        drop(slot);
        let seen = gateway.seen.lock().unwrap().clone();
        assert_eq!(seen[0], r#"/internal/slot | Bearer tok-1 | {"job_id":7}"#);
        assert_eq!(seen[1], r#"/internal/slot/release | Bearer tok-1 | {"job_id":7}"#);
    }

    #[test]
    fn a_queued_job_is_told_its_place_each_time_and_goes_when_granted() {
        let gateway = fake(|_, asks| match asks {
            1 => (202, r#"{"granted":false,"position":2}"#),
            2 => (202, r#"{"granted":false,"position":1}"#),
            _ => (200, r#"{"granted":true}"#),
        });
        let client = Gateway::new(&gateway.address, None);
        let mut places = Vec::new();
        let slot = client.take(3, &Cancel::default(), QUICK, &mut |place| places.push(place)).unwrap();
        assert_eq!(places, [2, 1]);
        drop(slot);
        assert_eq!(released(&gateway), 1);
    }

    #[test]
    fn stopping_a_job_that_waits_leaves_the_line() {
        let gateway = fake(|_, _| (202, r#"{"granted":false,"position":3}"#));
        let client = Gateway::new(&gateway.address, None);
        let cancel = Cancel::default();
        let stop = cancel.clone();
        let result = client.take(9, &cancel, QUICK, &mut |_| stop.cancel());
        let problem = Problem::of(&result.err().expect("stopped"));
        assert_eq!(problem.code, Code::Cancelled);
        assert_eq!(released(&gateway), 1, "the place in line is given up");
    }

    #[test]
    fn a_gateway_that_does_not_answer_ends_the_job_with_a_problem() {
        let dead = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://127.0.0.1:{}", dead.local_addr().unwrap().port());
        drop(dead);
        let client = Gateway::new(&address, None);
        let result = client.take(1, &Cancel::default(), Duration::from_millis(1), &mut |_| {});
        assert_eq!(Problem::of(&result.err().expect("failed")).code, Code::ServiceDown);
    }

    #[test]
    fn no_gateway_url_means_no_client() {
        crate::process::with_home("slot-env", || {
            std::env::remove_var("CLIPKIT_GATEWAY_URL");
            assert!(from_env().is_none());
            std::env::set_var("CLIPKIT_GATEWAY_URL", "http://127.0.0.1:1/");
            std::env::set_var("CLIPKIT_TOKEN", "t");
            let gateway = from_env().unwrap();
            assert_eq!((gateway.url.as_str(), gateway.token.as_deref()), ("http://127.0.0.1:1", Some("t")));
            std::env::remove_var("CLIPKIT_GATEWAY_URL");
            std::env::remove_var("CLIPKIT_TOKEN");
        });
    }
}
