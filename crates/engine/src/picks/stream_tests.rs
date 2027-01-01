//! Clips handed on while the picking goes on, and how long the two-model way takes to have them. The measurement runs against a
//! model that waits as a real one would, with time run [`FASTER`] times faster:
//! `cargo test -p clipkit-engine how_long_picking_takes -- --ignored --nocapture` prints the figures.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{json, Value};

use super::*;
use crate::model::fake::FakePicker;
use crate::model::prices::{self, Usage};
use crate::model::tiers::{Tier, Tiers};
use crate::model::ProviderStatus;
use crate::process::{scratch, with_home};

/// A simulated second is this much shorter than a real one.
const FASTER: f64 = 25.0;

/// What one model is assumed to do: seconds before it starts writing, and tokens it writes a second (thinking included).
/// Public benchmarks of Haiku 5.5 (low) and Sonnet 5.5 (medium), rounded down.
const CHEAP: (f64, f64) = (1.5, 200.0);
const STRONG: (f64, f64) = (5.0, 100.0);

/// Bills as a real model would, and waits as one when `waits`; answers well enough for every step of picking to have something
/// to do.
struct Timed {
    waits: bool,
    /// Finds (first sentence) that every window holding the whole of them proposes, above all others.
    standouts: Vec<usize>,
    /// The first request for final picks (which is one asked ahead) fails.
    fails_once: AtomicBool,
    began: Instant,
    /// The job's switch, set as the first window is asked about: what a person who cancels does.
    cancels: Option<Cancel>,
    /// How many requests after the kind of video had a switch to be stopped by.
    stoppable: std::sync::atomic::AtomicUsize,
    /// Each request: its step, when it was sent and answered (simulated seconds), and what it cost.
    asked: Mutex<Vec<(&'static str, f64, f64, f64)>>,
}

impl Timed {
    fn new(waits: bool) -> Self {
        Self { waits, standouts: Vec::new(), fails_once: AtomicBool::new(false), began: Instant::now(), cancels: None, stoppable: Default::default(), asked: Mutex::default() }
    }

    fn requests(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64() * FASTER
    }

    fn cost(&self) -> f64 {
        self.asked.lock().unwrap().iter().map(|(.., cost)| cost).sum()
    }
}

/// Eight proposals spread over a window's lines, each about 40 seconds, scored 5 to 9, and the standouts it holds, scored 10.
fn finds(prompt: &str, standouts: &[usize]) -> Value {
    let numbers: Vec<usize> = prompt.split("Transcript:\n").nth(1).unwrap_or_default().lines().filter_map(|line| line.split_whitespace().next()?.parse().ok()).collect();
    let (first, count) = (numbers.first().copied().unwrap_or(1), numbers.len());
    let find = |start: usize, score: usize| json!({"first": start, "last": start + 7, "category": "funny", "length_kind": "long", "score": score, "why": "A fixed test moment.", "sponsor_or_intro": false});
    let clips: Vec<Value> = standouts
        .iter()
        .filter(|start| **start >= first && *start + 7 < first + count)
        .map(|start| find(*start, 10))
        .chain((0..8).map(|at| first + at * count / 8 + 2).filter(|start| start + 8 < first + count).map(|start| find(start, 5 + (start / 7) % 5)))
        .collect();
    json!({"clips": clips})
}

impl ModelProvider for Timed {
    fn id(&self) -> &str {
        "openrouter"
    }
    fn label(&self) -> &str {
        "The timed model"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }
    fn model_for(&self, options: &AskOptions) -> Option<String> {
        Some(options.model.clone().unwrap_or_else(|| "anthropic/claude-sonnet-5.5".into()))
    }
    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        let sent = self.now();
        self.stoppable.fetch_add(usize::from(options.stop.is_some()), Ordering::SeqCst);
        if let (Some(cancel), true) = (&self.cancels, prompt.contains("This is a quick first pass")) {
            cancel.cancel();
        }
        let cheap = options.model.as_deref() == Some("anthropic/claude-haiku-5.5");
        let proposals = prompt.matches("\nProposed: sentences ").count();
        let ids = prompt.matches("\n--- id ").count().max(prompt.matches("\nid ").count());
        // The step, and how much it writes: what a reply of that kind holds, plus the thinking before it.
        let (step, written, answer) = if prompt.starts_with("What kind of video") {
            ("kind", 60, FakePicker.ask_json(prompt, schema, options))
        } else if prompt.contains("only the opening of a longer video") {
            // A clip as strong as a real model's best of an opening would be.
            let mut answer = FakePicker.ask_json(prompt, schema, options);
            // Past the start, where this talk of one repeated sentence reads as a teaser.
            if let Ok(reply) = &mut answer {
                if let Some(clip) = reply.pointer_mut("/clips/0") {
                    (clip["first"], clip["last"]) = (json!(70), json!(77));
                    clip["scores"].as_object_mut().into_iter().for_each(|scores| scores.values_mut().for_each(|score| *score = json!(9)));
                }
            }
            ("opening", 1500, answer)
        } else if prompt.contains("This is a quick first pass") {
            ("first pass", 1100, Ok(finds(prompt, &self.standouts)))
        } else if proposals > 0 && self.fails_once.swap(false, Ordering::SeqCst) {
            return Err(crate::problem::Problem::busy("The timed model", "openrouter").into());
        } else if proposals > 0 {
            ("final picks", 1200 + 220 * proposals, FakePicker.ask_json(prompt, schema, options))
        } else if prompt.contains("CLIP ENDS HERE") {
            let verdicts: Vec<Value> = (1..=ids).map(|id| json!({"id": id, "reason": "It lands.", "finished": true, "end": 0, "end_finishes": false})).collect();
            ("endings", 700 + 60 * ids, Ok(json!({"clips": verdicts})))
        } else {
            ("ranking", 900 + 50 * ids, FakePicker.ask_json(prompt, schema, options))
        };
        let (start, rate) = if cheap { CHEAP } else { STRONG };
        if self.waits {
            std::thread::sleep(Duration::from_secs_f64((start + written as f64 / rate) / FASTER));
        }
        let read = (prompt.len() + options.system.as_deref().map_or(0, str::len)) / 4;
        let (input, output) = if cheap { (0.10, 0.50) } else { (2.00, 10.00) };
        let cost = (read as f64 * input + written as f64 * output) / 1e6;
        prices::report_usage(Usage { input_tokens: read as u64, output_tokens: written as u64, cost_usd: Some(cost), ..Usage::default() });
        self.asked.lock().unwrap().push((step, sent, self.now(), cost));
        answer
    }
}

/// Two hours and six minutes of talk, a sentence every five seconds, as the founder's log had.
fn long_talk() -> Transcript {
    let sentences = (0..1512)
        .map(|at| crate::speech::Sentence { text: format!("Kai said thing {} about the way the show works.", at + 1), start: at as f64 * 5.0, end: at as f64 * 5.0 + 4.5, first_word: 0, word_count: 1 })
        .collect();
    Transcript { language: "en".into(), model: "test".into(), words: Vec::new(), sentences }
}

fn long_info() -> VideoInfo {
    VideoInfo { duration: 7560.0, ..super::tiered_tests::info() }
}

fn tiers() -> Tiers {
    let tier = |model: &str| Tier { model: model.into(), effort: None };
    Tiers { cheap: tier("anthropic/claude-haiku-5.5"), strong: tier("anthropic/claude-sonnet-5.5") }
}

/// The run's picks and the clips told while it went on, as (first, last).
fn streamed(folder: &Path, provider: &Timed, early: bool) -> (Finished, Vec<Pick>) {
    let options = Options { count: Some(12), ..Options::default() };
    let recipe = Recipe { tiers: Some(tiers()), answers: None, early };
    let mut told = Vec::new();
    let finished = pick_by(folder, &long_info(), &long_talk(), provider, &options, recipe, &Cancel::default(), &mut |progress| {
        if let Progress::Clip(pick) = progress {
            assert!(provider.asked.lock().unwrap().iter().all(|(step, ..)| *step != "ranking"), "a clip told only after the last request is not early");
            told.push(pick.clone());
        }
    })
    .unwrap();
    (finished, told)
}

fn ready(name: &str) -> std::path::PathBuf {
    let folder = scratch(name);
    crate::moments::save_without_sound(&folder, &long_talk(), "podcast").unwrap();
    folder
}

#[test]
fn clips_told_early_are_the_first_of_the_picks_and_nothing_repeats_them() {
    with_home("stream-home", || {
        let folder = ready("stream");
        // Sentence 130 lies where the first two windows overlap; 141 runs past the end of the first.
        let provider = Timed { standouts: vec![130, 141], ..Timed::new(false) };
        let _job = crate::credits::enter(7);
        let (finished, told) = streamed(&folder, &provider, true);
        assert!(!told.is_empty() && told.len() <= early::MOST, "{}", told.len());
        assert_eq!(&finished.picks.best()[..told.len()], &told[..], "a clip told keeps its place, ends, title and scores");
        // Sentence 141 is one window's only, and whether it has a place among the proposals goes by which window answered first.
        assert_eq!(finished.picks.picks.iter().filter(|pick| pick.first == 130).count(), 1, "sentence 130, found by two windows");
        let picks = &finished.picks.picks;
        for (at, pick) in picks.iter().enumerate() {
            let twice = picks[at + 1..].iter().any(|other| other.length_kind == pick.length_kind && other.end.min(pick.end) - other.start.max(pick.start) > 0.5 * pick.seconds().min(other.seconds()));
            assert!(!twice, "{}-{} is there twice", pick.first, pick.last);
        }
        // What was asked ahead was asked on other threads, and is counted against the job all the same.
        let calls = usage::saved(&folder).calls;
        assert!(calls.iter().any(|call| call.step.starts_with("early picks")) && calls.iter().all(|call| call.job.as_deref() == Some("7")), "{calls:?}");
        // The opening of a long video is asked about by itself, in place of one of the requests ahead of the rest.
        let early: Vec<&str> = calls.iter().map(|call| call.step.as_str()).filter(|step| step.starts_with("early picks")).collect();
        assert!(early.contains(&"early picks of the opening") && early.len() <= early::MOST_REQUESTS, "{early:?}");
    });
}

#[test]
fn the_likely_first_clip_is_named_before_any_clip_is_told_and_never_after() {
    with_home("stream-likely-home", || {
        let folder = ready("stream-likely");
        let heard = |folder: &Path| {
            let options = Options { count: Some(12), ..Options::default() };
            let recipe = Recipe { tiers: Some(tiers()), answers: None, early: true };
            let (mut likely, mut told) = (Vec::new(), Vec::new());
            let provider = Timed { standouts: vec![130, 141], ..Timed::new(false) };
            pick_by(folder, &long_info(), &long_talk(), &provider, &options, recipe, &Cancel::default(), &mut |progress| match progress {
                Progress::Likely(pick) => {
                    assert!(told.is_empty(), "named after a clip was told");
                    likely.push((pick.first, pick.last));
                }
                Progress::Clip(pick) => told.push((pick.first, pick.last)),
                _ => {}
            })
            .unwrap();
            (likely, told)
        };
        let (likely, told) = heard(&folder);
        // The check of the ends left it as it was: the clip named is the one told.
        assert!(likely.contains(&told[0]), "{likely:?} {told:?}");
        // Taken up again, the clips handed on are known: there is nothing to guess.
        std::fs::remove_file(folder.join(PICKS_FILE)).unwrap();
        assert_eq!(heard(&folder), (Vec::new(), told));
    });
}

#[test]
fn a_run_taken_up_again_tells_the_same_clips_and_asks_nothing() {
    with_home("stream-again-home", || {
        let folder = ready("stream-again");
        let provider = Timed { standouts: vec![130, 141], ..Timed::new(false) };
        let (_, told) = streamed(&folder, &provider, true);
        let asked = provider.requests();
        // Stopped before the picks were written: the answers are there.
        std::fs::remove_file(folder.join(PICKS_FILE)).unwrap();
        let again = Timed { standouts: provider.standouts.clone(), ..Timed::new(false) };
        let (finished, retold) = streamed(&folder, &again, true);
        assert!(asked > 0 && again.requests() == 0, "{} asked again", again.requests());
        assert_eq!(retold, told);
        assert_eq!(&finished.picks.best()[..told.len()], &told[..]);
    });
}

#[test]
fn a_find_whose_early_request_fails_is_judged_with_the_rest() {
    with_home("stream-fails-home", || {
        let provider = Timed { standouts: vec![130], fails_once: AtomicBool::new(true), ..Timed::new(false) };
        let (finished, _) = streamed(&ready("stream-fails"), &provider, true);
        assert!(!provider.fails_once.load(Ordering::SeqCst));
        assert_eq!(finished.picks.picks.iter().filter(|pick| pick.first == 130).count(), 1, "{:?}", finished.picks.picks.iter().map(|pick| pick.first).collect::<Vec<_>>());
    });
}

#[test]
fn without_streaming_nothing_is_told_or_asked_ahead() {
    with_home("stream-off-home", || {
        let folder = ready("stream-off");
        let (finished, told) = streamed(&folder, &Timed::new(false), false);
        assert!(told.is_empty() && !finished.picks.picks.is_empty());
        assert!(usage::saved(&folder).calls.iter().all(|call| !call.step.starts_with("early")));
    });
}

#[test]
#[ignore = "a measurement: it prints how long picking takes"]
fn how_long_picking_takes() {
    with_home("speed-home", || {
        std::env::set_var("CLIPKIT_JOB_MAX_USD", "3");
        for early in [false, true] {
            let folder = scratch(if early { "speed-early" } else { "speed" });
            crate::moments::save_without_sound(&folder, &long_talk(), "podcast").unwrap();
            let provider = Timed::new(true);
            let options = Options { count: Some(26), ..Options::default() };
            let recipe = Recipe { tiers: Some(tiers()), answers: None, early };
            let mut told = Vec::new();
            let finished = pick_by(&folder, &long_info(), &long_talk(), &provider, &options, recipe, &Cancel::default(), &mut |progress| {
                if let Progress::Clip(_) = progress {
                    told.push(provider.now().round());
                }
            })
            .unwrap();
            println!("early {early}: total {:.0} s, clips told at {told:?}, {} clips, ${:.3}", provider.now(), finished.picks.best().len(), provider.cost());
            let asked = provider.asked.lock().unwrap();
            for step in ["kind", "first pass", "opening", "final picks", "endings", "ranking"] {
                let of: Vec<_> = asked.iter().filter(|(name, ..)| *name == step).collect();
                if of.is_empty() {
                    continue;
                }
                let from = of.iter().map(|(_, sent, ..)| *sent).fold(f64::MAX, f64::min);
                let until = of.iter().map(|(_, _, answered, _)| *answered).fold(0.0, f64::max);
                println!("  {step}: {} requests, {from:.0} to {until:.0} s, ${:.3}", of.len(), of.iter().map(|(.., cost)| cost).sum::<f64>());
            }
        }
        std::env::remove_var("CLIPKIT_JOB_MAX_USD");
    });
}

// Security review (`SECURITY-REVIEW-fastpick.md`). Each fails while the finding stands.

/// A job stopped while the first windows are being read sends nothing more: the requests on the way are given the switch,
/// and no new one is made. Every request after the switch is money spent for nothing (the person's own, on their Mac).
#[test]
fn a_stopped_job_asks_no_more_of_the_model() {
    with_home("stream-cancel-home", || {
        let folder = ready("stream-cancel");
        let cancel = Cancel::default();
        let provider = Timed { cancels: Some(cancel.clone()), ..Timed::new(false) };
        let options = Options { count: Some(12), content_type: Some("podcast".into()), ..Options::default() };
        let recipe = Recipe { tiers: Some(tiers()), answers: None, early: true };
        let _ = pick_by(&folder, &long_info(), &long_talk(), &provider, &options, recipe, &cancel, &mut |_| {});
        // At most the windows read side by side (8) were already on the way when the switch was set.
        let asked = provider.requests();
        assert!(asked <= 9, "{asked} requests were made of a job that was stopped");
        assert!(provider.stoppable.load(Ordering::SeqCst) >= asked, "a request on the way was given no switch");
    });
}

/// `pick-answers.json` is brought back on a second try. What it says was handed on goes straight into the picks, past every
/// check, and a sentence number that is not in the transcript stops the step on every try.
#[test]
fn a_saved_clip_that_does_not_fit_the_transcript_is_not_taken() {
    with_home("stream-poison-home", || {
        let folder = ready("stream-poison");
        let provider = Timed { standouts: vec![130, 141], ..Timed::new(false) };
        let (_, told) = streamed(&folder, &provider, true);
        assert!(!told.is_empty());
        std::fs::remove_file(folder.join(PICKS_FILE)).unwrap();
        let file = folder.join("pick-answers.json");
        let mut saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        saved["handed_on"][0]["last"] = json!(999_999);
        saved["handed_on"][0]["end"] = json!(999_999.0);
        std::fs::write(&file, saved.to_string()).unwrap();
        let again = Timed { standouts: provider.standouts.clone(), ..Timed::new(false) };
        let options = Options { count: Some(12), ..Options::default() };
        let recipe = Recipe { tiers: Some(tiers()), answers: None, early: true };
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pick_by(&folder, &long_info(), &long_talk(), &again, &options, recipe, &Cancel::default(), &mut |_| {})
        }));
        let finished = run.expect("the run broke off on a saved sentence number").unwrap();
        assert!(finished.picks.picks.iter().all(|pick| pick.last <= 1512 && pick.end <= 7560.0), "a clip past the end of the video was picked");
    });
}
