//! The worker's side of Clipkit Cloud's credits (the gateway owns the money, see `crates/cloud/src/credits.rs`).
//!
//! Only when `CLIPKIT_MODE=cloud` and `CLIPKIT_GATEWAY_URL` is set; anywhere else every function here does nothing. The Credits API (the gateway's,
//! the worker's own `CLIPKIT_TOKEN` as `Authorization: Bearer`):
//! - `POST {gateway}/internal/credits/hold` `{job_id, estimate}` (credits): `200 {held}`, or `402 {code, balance, needed}`: the job does not start.
//! - `POST {gateway}/internal/credits/charge` `{job_id, kind: ai|speech|render|storage, cost_usd, detail}`: `200 {balance}`, or `402`: the job has used more
//!   than it held and the account is empty (or past its daily cap): it is stopped like a cancel and keeps what is finished.
//! - `POST {gateway}/internal/credits/release` `{job_id}`: the job ended; what it held and did not use is free again.
//!
//! What is charged is what *we* were charged in US dollars (`cost_usd`); the gateway turns it into credits (times its margin). Every AI request
//! reports a `prices::Usage` ([`on_usage`] is called from `prices::report_usage`), every speech run and every render charges where it ends.
//! A charge belongs to the job the calling thread works for ([`enter`]; threads started by `parallel` carry it along); a thread with none is
//! charged to the job that is the only one running, else to `other`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{json, Value};

use crate::export::Cancel;
use crate::mode;
use crate::model::prices::{self, Usage};
use crate::problem::{Code, Problem};
use crate::runner::{FindOptions, Request};
use crate::slot::{self, Gateway};

const CALL_TIMEOUT: Duration = Duration::from_secs(10);
/// What a render costs us a minute of finished video (the machine's share), when `CLIPKIT_RENDER_COST_PER_MIN` does not say.
const RENDER_COST_PER_MIN: f64 = 0.002;
/// The charges of a job with no job around it are put under this name.
const OTHER: &str = "other";

// What a typical video of one minute takes of a thinking model over a whole find: transcript, picking, stand-alone checks, titles. Tuned by
// hand, not measured against real use: the estimate is shown with "about" and the hold is only the first part of what a job may use.
const AI_INPUT_TOKENS_PER_MIN: f64 = 1200.0;
const AI_OUTPUT_TOKENS_PER_MIN: f64 = 150.0;
/// The seconds of one finished clip, and how many a find makes when it is left to decide.
const CLIP_SECONDS: f64 = 40.0;
const AUTO_CLIPS: usize = 6;
const ALL_CLIPS: usize = 12;
/// A video whose length cannot be told in advance is taken to be this long (minutes).
const ASSUMED_MINUTES: f64 = 30.0;

pub fn gateway() -> Option<Gateway> {
    if mode::is_cloud() {
        slot::from_env()
    } else {
        None
    }
}

/// Whether credits are in force in this process.
pub fn enabled() -> bool {
    gateway().is_some()
}

/// What the user is charged for each dollar we are: the gateway's `CLIPKIT_CREDIT_MARGIN`, which it hands to its workers.
pub fn margin() -> f64 {
    std::env::var("CLIPKIT_CREDIT_MARGIN").ok().and_then(|value| value.trim().parse::<f64>().ok()).filter(|margin| *margin > 0.0).unwrap_or(3.0)
}

/// Credits for `usd` at cost, rounded up, at least 1 for anything.
pub fn credits_for(usd: f64) -> i64 {
    if usd <= 0.0 {
        return 0;
    }
    ((usd * margin() * 100.0) - 1e-9).ceil().max(1.0) as i64
}

fn render_cost_per_min() -> f64 {
    std::env::var("CLIPKIT_RENDER_COST_PER_MIN").ok().and_then(|value| value.trim().parse::<f64>().ok()).filter(|cost| *cost >= 0.0).unwrap_or(RENDER_COST_PER_MIN)
}

// ---- which job a charge belongs to ----

#[derive(Default)]
struct Jobs {
    /// The switch of each job being worked on, and why it was stopped if it was.
    running: HashMap<String, Running>,
    /// Dollars that could not be sent (the gateway did not answer), added to the next charge of the same job and kind.
    unsent: HashMap<(String, String), f64>,
}

struct Running {
    cancel: Cancel,
    stopped: Option<Problem>,
}

static JOBS: Mutex<Option<Jobs>> = Mutex::new(None);

fn jobs() -> MutexGuard<'static, Option<Jobs>> {
    JOBS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

thread_local! {
    static CURRENT: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The job this thread works for.
pub fn current() -> Option<String> {
    CURRENT.with(|current| current.borrow().clone())
}

/// The thread works for `job` until the guard is dropped.
pub struct Scope(Option<String>);

impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.with(|current| *current.borrow_mut() = self.0.take());
    }
}

pub fn enter_as(job: Option<String>) -> Scope {
    Scope(CURRENT.with(|current| current.replace(job)))
}

pub fn enter(job: i64) -> Scope {
    enter_as(Some(job.to_string()))
}

/// Remembers the job's switch, so that a charge the account cannot pay can stop it.
pub fn register(job: i64, cancel: &Cancel) {
    if enabled() {
        jobs().get_or_insert_default().running.entry(job.to_string()).or_insert_with(|| Running { cancel: cancel.clone(), stopped: None }).cancel = cancel.clone();
    }
}

/// Why the job was stopped, if it ran out of credits: it ends with this instead of "Stopped.".
pub fn stopped(job: i64) -> Option<Problem> {
    jobs().as_ref()?.running.get(&job.to_string())?.stopped.clone()
}

fn stop(job: &str, problem: Problem) {
    if let Some(running) = jobs().as_mut().and_then(|jobs| jobs.running.get_mut(job)) {
        running.stopped.get_or_insert(problem);
        running.cancel.cancel();
    }
}

fn job_for_charge() -> String {
    current().or_else(|| {
        let guard = jobs();
        let running = &guard.as_ref()?.running;
        (running.len() == 1).then(|| running.keys().next().cloned()).flatten()
    }).unwrap_or_else(|| OTHER.to_string())
}

// ---- the gateway ----

enum Answer {
    Ok,
    /// `402`: out of credits or past the cap.
    Stop(Value),
    Failed(String),
}

fn call(gateway: &Gateway, path: &str, body: Value) -> Answer {
    let agent = ureq::AgentBuilder::new().timeout(CALL_TIMEOUT).build();
    let mut request = agent.post(&format!("{}{path}", gateway.url));
    if let Some(token) = &gateway.token {
        request = request.set("Authorization", &format!("Bearer {token}"));
    }
    match request.send_json(body) {
        Ok(_) => Answer::Ok,
        Err(ureq::Error::Status(402, response)) => Answer::Stop(response.into_json().unwrap_or(Value::Null)),
        Err(ureq::Error::Status(status, _)) => Answer::Failed(format!("the gateway answered {status}")),
        Err(error) => Answer::Failed(error.to_string()),
    }
}

fn refusal(answer: &Value) -> Problem {
    if answer["code"] == "daily_cap" {
        return Problem::new(Code::OutOfCredits, "You have reached today's limit of credits.").fix("Try again tomorrow.");
    }
    let (balance, needed) = (answer["balance"].as_i64(), answer["needed"].as_i64());
    let message = match (balance, needed) {
        (Some(balance), Some(needed)) if needed > 0 => format!("Out of credits: you have {} and this needs about {needed}.", balance.max(0)),
        _ => "Out of credits.".to_string(),
    };
    Problem::new(Code::OutOfCredits, message).fix("Add credits, then start again.")
}

/// Sets the credits `request` is estimated to need aside, before it starts. `Err` (out of credits, the day's limit) means: do not start it.
/// A gateway that does not answer lets the job go: it is charged as it runs all the same.
pub fn hold(job: i64, request: &Request) -> Result<(), Problem> {
    let Some(gateway) = gateway() else { return Ok(()) };
    hold_key(&gateway, json!(job), estimate(request).credits.max(1))
}

fn hold_key(gateway: &Gateway, job: Value, credits: i64) -> Result<(), Problem> {
    match call(gateway, "/internal/credits/hold", json!({ "job_id": job, "estimate": credits })) {
        Answer::Ok => Ok(()),
        Answer::Stop(answer) => Err(refusal(&answer)),
        Answer::Failed(error) => {
            tracing::warn!(%job, "could not hold credits: {error}");
            Ok(())
        }
    }
}

/// The job is over: what it held and did not use is free again, and its switch is forgotten.
pub fn end(job: i64) {
    end_key(&job.to_string(), json!(job));
}

fn end_key(key: &str, job: Value) {
    if let Some(jobs) = jobs().as_mut() {
        jobs.running.remove(key);
        jobs.unsent.retain(|(unsent, _), _| unsent != key);
    }
    let Some(gateway) = gateway() else { return };
    if let Answer::Failed(error) = call(&gateway, "/internal/credits/release", json!({ "job_id": job })) {
        tracing::warn!(%job, "could not release the credits held: {error}");
    }
}

/// What one chat message sets aside before it is sent (credits): enough that an empty account cannot chat. It is charged what it used.
const CHAT_TURN_HOLD: i64 = 2;
static TURNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// One chat message, charged as a small job of its own (`chat-…` in the history): a hold before it is sent, every request the thread makes
/// charged to it, released when it is dropped.
pub struct Turn {
    key: String,
    _scope: Scope,
}

impl Turn {
    /// Why the message must stop: the account ran out while it was being answered.
    pub fn stopped(&self) -> Option<Problem> {
        jobs().as_ref()?.running.get(&self.key)?.stopped.clone()
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        end_key(&self.key, json!(self.key));
    }
}

/// Starts a chat message's charges. `Ok(None)` when credits are not in force; `Err` when the account cannot pay for a message.
pub fn begin_turn() -> Result<Option<Turn>, Problem> {
    let Some(gateway) = gateway() else { return Ok(None) };
    let key = format!("chat-{}-{}", std::process::id(), TURNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    hold_key(&gateway, json!(key), CHAT_TURN_HOLD)?;
    jobs().get_or_insert_default().running.insert(key.clone(), Running { cancel: Cancel::default(), stopped: None });
    Ok(Some(Turn { _scope: enter_as(Some(key.clone())), key }))
}

/// Charges `usd` (what we were charged) of `kind` to the job this thread works for. When the account cannot pay for more, the job is stopped.
pub fn charge(kind: &str, usd: f64, detail: Value) {
    let Some(gateway) = gateway() else { return };
    if !(usd.is_finite() && usd >= 0.0) {
        return;
    }
    let job = job_for_charge();
    let carried = jobs().as_mut().and_then(|jobs| jobs.unsent.remove(&(job.clone(), kind.to_string()))).unwrap_or(0.0);
    let body = json!({ "job_id": job, "kind": kind, "cost_usd": usd + carried, "detail": detail });
    match call(&gateway, "/internal/credits/charge", body) {
        Answer::Ok => {}
        Answer::Stop(answer) => {
            tracing::warn!(job, kind, "out of credits: the job is stopped");
            stop(&job, refusal(&answer));
        }
        Answer::Failed(error) => {
            // Not lost: it goes with the next charge.
            tracing::warn!(job, kind, usd, "could not charge: {error}");
            *jobs().get_or_insert_default().unsent.entry((job, kind.to_string())).or_default() += usd + carried;
        }
    }
}

/// Called by `prices::report_usage` for every request a model answered.
pub fn on_usage(usage: &Usage) {
    if usage.included_in_plan || !enabled() {
        return;
    }
    // A model with no price is charged at Sonnet's rate, which is on the safe side of what the models offered cost.
    let usd = usage.cost_usd.unwrap_or_else(|| prices::cost(&prices::SONNET_5_5, usage));
    charge(
        "ai",
        usd,
        json!({ "model": usage.model, "input_tokens": usage.input_tokens, "output_tokens": usage.output_tokens, "cache_read_tokens": usage.cache_read_tokens, "cache_write_tokens": usage.cache_write_tokens }),
    );
}

/// A cloud speech service listened to `minutes` of sound, which cost `usd`.
pub fn charge_speech(service: &str, minutes: f64, usd: f64) {
    charge("speech", usd, json!({ "service": service, "minutes": minutes }));
}

/// A clip of `seconds` was rendered.
pub fn charge_render(seconds: f64) {
    charge("render", seconds / 60.0 * render_cost_per_min(), json!({ "seconds": seconds }));
}

// ---- the estimate ----

/// What a job is expected to cost, shown before it starts and held when it does.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Estimate {
    /// What we would be charged, in US dollars.
    pub usd: f64,
    /// What the user would be charged; 0 when credits are not in force.
    pub credits: i64,
    /// The length of the video the estimate is for, when it was found out.
    pub minutes: Option<f64>,
    /// The length could not be told and was assumed.
    pub approximate: bool,
}

/// US dollars at cost of the thinking model over `minutes` of video, on the model chosen (Sonnet 5.5 when that is not known).
fn ai_usd(minutes: f64) -> f64 {
    let chosen = crate::model::default_provider().ok().and_then(|provider| provider.model_for(&crate::model::AskOptions::default()));
    let price = chosen.as_deref().and_then(prices::price_of).unwrap_or(&prices::SONNET_5_5);
    let usage = Usage { input_tokens: (minutes * AI_INPUT_TOKENS_PER_MIN) as u64, output_tokens: (minutes * AI_OUTPUT_TOKENS_PER_MIN) as u64, ..Usage::default() };
    prices::cost(price, &usage)
}

fn render_usd(clips: usize) -> f64 {
    clips as f64 * CLIP_SECONDS / 60.0 * render_cost_per_min()
}

fn clips_of(count: &str) -> usize {
    match count {
        "all" => ALL_CLIPS,
        number => number.parse().unwrap_or(AUTO_CLIPS),
    }
}

/// The lengths looked up so far, so that asking again when the job starts does not ask the site again.
static LENGTHS: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

fn minutes_of(options: &FindOptions) -> (f64, bool) {
    let known = LENGTHS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref().and_then(|seen| seen.get(options.input.trim()).copied());
    let seconds = known.or_else(|| {
        let seconds = crate::intake::peek_duration(&options.input)?;
        LENGTHS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get_or_insert_default().insert(options.input.trim().to_string(), seconds);
        Some(seconds)
    });
    let Some(seconds) = seconds else { return (ASSUMED_MINUTES, true) };
    let from = options.from.unwrap_or(0.0).clamp(0.0, seconds);
    let to = options.to.unwrap_or(seconds).clamp(from, seconds);
    ((to - from) / 60.0, false)
}

fn video_minutes(video: &str) -> Option<f64> {
    crate::intake::open(&crate::results::folder_of(video)).ok().map(|manifest| manifest.info.duration / 60.0)
}

fn clips_in(video: &str) -> usize {
    crate::library::Library::open().ok().and_then(|library| library.clips(video).ok()).map_or(AUTO_CLIPS, |clips| clips.len())
}

/// What `request` is expected to cost. The numbers are rough (see the constants): it is an estimate, and the charges are by what is used.
pub fn estimate(request: &Request) -> Estimate {
    let (usd, minutes, approximate) = match request {
        Request::Find(options) => {
            let (minutes, approximate) = minutes_of(options);
            (ai_usd(minutes) + prices::speech_cost(minutes) + render_usd(clips_of(&options.count)), Some(minutes), approximate)
        }
        // Picks again from the transcript that is there: no listening, and fewer questions than a find.
        Request::More { video } => {
            let minutes = video_minutes(video);
            (ai_usd(minutes.unwrap_or(ASSUMED_MINUTES) / 2.0) + render_usd(3), minutes, minutes.is_none())
        }
        Request::Restyle { video, .. } | Request::Camera { video, .. } => (render_usd(clips_in(video)), None, false),
        Request::Export { ids, .. } => (render_usd(ids.len()), None, false),
    };
    Estimate { usd, credits: if enabled() { credits_for(usd) } else { 0 }, minutes, approximate }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::with_home;

    fn find(input: &str, count: &str) -> Request {
        serde_json::from_value(json!({ "kind": "find", "input": input, "content_type": "podcast", "count": count })).unwrap()
    }

    #[test]
    fn credits_are_cents_times_the_margin_rounded_up() {
        std::env::remove_var("CLIPKIT_CREDIT_MARGIN");
        assert_eq!(credits_for(0.0), 0);
        assert_eq!(credits_for(0.0001), 1, "anything costs at least a credit");
        assert_eq!(credits_for(0.05), 15);
        assert_eq!(credits_for(0.0401), 13);
    }

    #[test]
    fn nothing_happens_outside_the_cloud_or_without_a_gateway() {
        with_home("credits-off", || {
            std::env::remove_var("CLIPKIT_MODE");
            std::env::set_var("CLIPKIT_GATEWAY_URL", "http://127.0.0.1:1");
            assert!(!enabled());
            charge("ai", 1.0, json!({}));
            assert_eq!(hold(1, &find("/x.mp4", "3")), Ok(()));
            assert_eq!(estimate(&find("/x.mp4", "3")).credits, 0);
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::remove_var("CLIPKIT_GATEWAY_URL");
            assert!(!enabled());
            std::env::remove_var("CLIPKIT_MODE");
        });
    }

    #[test]
    fn an_export_costs_its_renders_and_a_find_more_for_a_longer_video() {
        with_home("credits-estimate", || {
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::set_var("CLIPKIT_GATEWAY_URL", "http://127.0.0.1:1");
            std::env::remove_var("CLIPKIT_CREDIT_MARGIN");
            std::env::set_var("CLIPKIT_RENDER_COST_PER_MIN", "0.6");
            let export = estimate(&Request::Export { video: "v".into(), ids: vec!["a".into(), "b".into(), "c".into()], size: "1080".into() });
            // 3 clips x 40 s = 2 minutes at $0.6 = $1.2, x3 margin = 360 credits.
            assert_eq!(export.credits, 360);
            // Nothing to tell the length from: assumed, and said so.
            let find_unknown = estimate(&find("/nowhere.mp4", "auto"));
            assert!(find_unknown.approximate && find_unknown.minutes == Some(ASSUMED_MINUTES));
            assert!(find_unknown.usd > prices::speech_cost(ASSUMED_MINUTES));
            let bounded = estimate(&serde_json::from_value(json!({ "kind": "find", "input": "/nowhere.mp4", "content_type": "podcast", "from": 0.0, "to": 600.0 })).unwrap());
            assert_eq!(bounded.minutes, Some(ASSUMED_MINUTES), "a window cannot be told from a length that is not known");
            for name in ["CLIPKIT_MODE", "CLIPKIT_GATEWAY_URL", "CLIPKIT_RENDER_COST_PER_MIN"] {
                std::env::remove_var(name);
            }
        });
    }

    #[test]
    fn a_chat_message_holds_first_is_refused_on_an_empty_account_and_stops_when_it_runs_out() {
        with_home("credits-chat", || {
            let empty = slot::tests::fake(|path, _| match path {
                "/internal/credits/hold" => (402, r#"{"code":"out_of_credits","balance":0,"needed":2}"#),
                _ => (200, "{}"),
            });
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::set_var("CLIPKIT_GATEWAY_URL", &empty.address);
            std::env::set_var("CLIPKIT_TOKEN", "tok");
            assert_eq!(begin_turn().err().map(|problem| problem.code), Some(Code::OutOfCredits));

            let runs_out = slot::tests::fake(|path, _| match path {
                "/internal/credits/charge" => (402, r#"{"code":"out_of_credits","balance":-1,"needed":0}"#),
                _ => (200, "{}"),
            });
            std::env::set_var("CLIPKIT_GATEWAY_URL", &runs_out.address);
            let turn = begin_turn().unwrap().expect("credits are in force");
            assert!(turn.stopped().is_none());
            on_usage(&Usage { cost_usd: Some(0.01), ..Usage::default() });
            assert_eq!(turn.stopped().map(|problem| problem.code), Some(Code::OutOfCredits));
            drop(turn);
            assert_eq!(current(), None, "the thread works for no job again");
            let seen = runs_out.seen.lock().unwrap().clone();
            let paths: Vec<&str> = seen.iter().map(|line| line.split(" | ").next().unwrap()).collect();
            assert_eq!(paths, ["/internal/credits/hold", "/internal/credits/charge", "/internal/credits/release"]);
            assert!(seen.iter().all(|line| line.contains("\"job_id\":\"chat-")), "{seen:?}");
            for name in ["CLIPKIT_MODE", "CLIPKIT_GATEWAY_URL", "CLIPKIT_TOKEN"] {
                std::env::remove_var(name);
            }
        });
    }

    #[test]
    fn a_charge_goes_to_the_job_of_the_thread_and_a_402_stops_that_job_with_out_of_credits() {
        with_home("credits-charge", || {
            let gateway = slot::tests::fake(|path, _| match path {
                "/internal/credits/charge" => (402, r#"{"code":"out_of_credits","balance":-3,"needed":40}"#),
                _ => (200, "{}"),
            });
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::set_var("CLIPKIT_GATEWAY_URL", &gateway.address);
            std::env::set_var("CLIPKIT_TOKEN", "tok");
            let cancel = Cancel::default();
            register(7, &cancel);
            {
                let _scope = enter(7);
                on_usage(&Usage { input_tokens: 10, output_tokens: 5, cost_usd: Some(0.02), model: Some("Sonnet 5.5".into()), ..Usage::default() });
            }
            assert!(cancel.is_cancelled());
            let problem = stopped(7).expect("stopped for credits");
            assert_eq!(problem.code, Code::OutOfCredits);
            assert!(problem.message.contains("40"), "{}", problem.message);
            end(7);
            assert!(stopped(7).is_none());
            let seen = gateway.seen.lock().unwrap().clone();
            assert!(seen[0].starts_with("/internal/credits/charge | Bearer tok | "), "{seen:?}");
            let sent: Value = serde_json::from_str(seen[0].rsplit(" | ").next().unwrap()).unwrap();
            assert_eq!((sent["job_id"].clone(), sent["kind"].clone(), sent["cost_usd"].clone(), sent["detail"]["model"].clone()), (json!("7"), json!("ai"), json!(0.02), json!("Sonnet 5.5")));
            assert!(seen[1].starts_with("/internal/credits/release"));
            // A plan's use is not charged; a request with no cost is charged at Sonnet's rate.
            on_usage(&Usage { cost_usd: Some(5.0), included_in_plan: true, ..Usage::default() });
            on_usage(&Usage { input_tokens: 1_000_000, ..Usage::default() });
            let seen = gateway.seen.lock().unwrap().clone();
            assert_eq!(seen.len(), 3);
            assert!(seen[2].contains("\"cost_usd\":2.0") && seen[2].contains("\"job_id\":\"other\""), "{seen:?}");
            for name in ["CLIPKIT_MODE", "CLIPKIT_GATEWAY_URL", "CLIPKIT_TOKEN"] {
                std::env::remove_var(name);
            }
        });
    }

    #[test]
    fn a_hold_the_account_cannot_cover_refuses_the_job_and_a_dead_gateway_lets_it_go() {
        with_home("credits-hold", || {
            let gateway = slot::tests::fake(|_, _| (402, r#"{"code":"out_of_credits","balance":2,"needed":15}"#));
            std::env::set_var("CLIPKIT_MODE", "cloud");
            std::env::set_var("CLIPKIT_GATEWAY_URL", &gateway.address);
            let problem = hold(4, &Request::Export { video: "v".into(), ids: vec!["a".into()], size: "1080".into() }).unwrap_err();
            assert_eq!(problem.code, Code::OutOfCredits);
            assert!(problem.message.contains("you have 2"), "{}", problem.message);
            let sent = gateway.seen.lock().unwrap()[0].clone();
            assert!(sent.contains("\"job_id\":4") && sent.contains("\"estimate\":"), "{sent}");
            std::env::set_var("CLIPKIT_GATEWAY_URL", "http://127.0.0.1:1");
            assert_eq!(hold(4, &find("/x.mp4", "3")), Ok(()));
            // What could not be sent is not lost: it goes with the next charge.
            let _scope = enter(9);
            charge("render", 0.25, json!({}));
            let gateway = slot::tests::fake(|_, _| (200, "{}"));
            std::env::set_var("CLIPKIT_GATEWAY_URL", &gateway.address);
            charge("render", 0.25, json!({}));
            assert!(gateway.seen.lock().unwrap()[0].contains("\"cost_usd\":0.5"));
            for name in ["CLIPKIT_MODE", "CLIPKIT_GATEWAY_URL"] {
                std::env::remove_var(name);
            }
        });
    }
}
