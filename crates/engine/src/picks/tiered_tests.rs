//! The two-model way of picking, run against the fake model.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use anyhow::Result;
use serde_json::Value;

use super::*;
use crate::intake::Kind;
use crate::model::cache::Answers;
use crate::model::fake::FakePicker;
use crate::model::tiers::{Tier, Tiers};
use crate::model::ProviderStatus;
use crate::process::{scratch, with_home};
use crate::speech::Sentence;

/// The fake model, keeping which model each question went to.
#[derive(Default)]
struct Recording {
    asked: Mutex<Vec<(String, String)>>,
    /// How many questions got an answer (the fake does not check endings, and says it is busy).
    answered: AtomicUsize,
    /// The cheap model answers nothing that can be read.
    cheap_is_useless: bool,
}

impl ModelProvider for Recording {
    fn id(&self) -> &str {
        "fake"
    }
    fn label(&self) -> &str {
        "The fake model"
    }
    fn status(&self) -> ProviderStatus {
        ProviderStatus { installed: true, signed_in: true, ..ProviderStatus::missing(self) }
    }
    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        let model = options.model.clone().unwrap_or_default();
        self.asked.lock().unwrap().push((model.clone(), prompt.to_string()));
        if self.cheap_is_useless && model == "cheap" {
            return Ok(serde_json::json!({"nothing": true}));
        }
        let answer = FakePicker.ask_json(prompt, schema, options)?;
        self.answered.fetch_add(1, Ordering::SeqCst);
        Ok(answer)
    }
}

impl Recording {
    /// The questions `model` got that hold `part`.
    fn to(&self, model: &str, part: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|(asked, prompt)| asked == model && prompt.contains(part)).count()
    }

    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }

    fn answered(&self) -> usize {
        self.answered.load(Ordering::SeqCst)
    }
}

/// An hour of talk: a sentence every five seconds.
fn talk() -> Transcript {
    let sentences = (0..720)
        .map(|at| Sentence { text: format!("Kai said thing {}.", at + 1), start: at as f64 * 5.0, end: at as f64 * 5.0 + 5.0, first_word: 0, word_count: 1 })
        .collect();
    Transcript { language: "en".into(), model: "test".into(), words: Vec::new(), sentences }
}

pub(super) fn info() -> VideoInfo {
    VideoInfo {
        key: "test".into(),
        kind: Kind::Link,
        origin: "https://example.com/watch".into(),
        title: "Kai talks".into(),
        channel: Some("Kai".into()),
        duration: 3600.0,
        width: 1920,
        height: 1080,
        fps: 30.0,
        chapters: Vec::new(),
        has_captions: false,
        description: None,
        language: Some("en".into()),
    }
}

fn recipe(answers: Option<Answers>) -> Recipe {
    let tier = |model: &str| Tier { model: model.into(), effort: None };
    Recipe { tiers: Some(Tiers { cheap: tier("cheap"), strong: tier("strong") }), answers, early: false }
}

/// A work folder ready for picking: the sound is taken as measured already.
fn work(name: &str) -> std::path::PathBuf {
    let folder = scratch(name);
    crate::moments::save_without_sound(&folder, &talk(), "podcast").unwrap();
    folder
}

fn picked(folder: &Path, provider: &Recording, recipe: Recipe) -> Finished {
    let options = Options { count: Some(8), ..Options::default() };
    pick_by(folder, &info(), &talk(), provider, &options, recipe, &Cancel::default(), &mut |_| {}).unwrap()
}

#[test]
fn the_cheap_model_reads_every_window_once_and_the_strong_one_only_the_proposals() {
    with_home("tiered-home", || {
        let folder = work("tiered");
        let provider = Recording::default();
        let finished = picked(&folder, &provider, recipe(None));
        let windows = finished.picks.windows;
        assert!(windows > 1, "an hour is more than one window");
        assert_eq!(provider.to("cheap", "What kind of video"), 1);
        assert_eq!(provider.to("cheap", "This is a quick first pass"), windows);
        assert_eq!(provider.to("strong", "This is a quick first pass"), 0);
        assert!(provider.to("strong", "\nProposed: sentences ") >= 1);
        assert_eq!(provider.to("cheap", "\nProposed: sentences "), 0);
        assert!(!finished.picks.picks.is_empty());

        // What the strong model reads is a small part of the video, each line once.
        let shown: usize = provider
            .asked
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, prompt)| prompt.contains("\nProposed: sentences "))
            .map(|(_, prompt)| prompt.matches("Kai said thing ").count())
            .sum();
        assert!(shown < talk().sentences.len() / 2, "{shown} lines went to the strong model");

        // Asked again, nothing goes to the model: the picks are already saved.
        let before = provider.count();
        picked(&folder, &provider, recipe(None));
        assert_eq!(provider.count(), before);
    });
}

#[test]
fn the_same_video_brought_in_again_costs_nothing() {
    with_home("tiered-home-again", || {
        let answers = Answers::at(scratch("tiered-answers"));
        let provider = Recording::default();
        let first = picked(&work("tiered-one"), &provider, recipe(Some(answers.clone())));
        let before = provider.answered();
        let second = picked(&work("tiered-two"), &provider, recipe(Some(answers)));
        assert_eq!(provider.answered(), before, "a question already answered went to the model again");
        // The one request is the check of endings, which the fake refuses: a failure is not kept.
        assert_eq!(second.calls, 1);
        assert_eq!(first.picks.picks.len(), second.picks.picks.len());
    });
}

#[test]
fn a_window_the_cheap_model_cannot_answer_is_asked_of_the_strong_one_but_only_a_few() {
    with_home("tiered-home-useless", || {
        let provider = Recording { cheap_is_useless: true, ..Recording::default() };
        // The kind of video is given, so that only the windows go to the cheap model.
        let options = Options { count: Some(8), content_type: Some("podcast".into()), ..Options::default() };
        let finished = pick_by(&work("tiered-useless"), &info(), &talk(), &provider, &options, recipe(None), &Cancel::default(), &mut |_| {}).unwrap();
        assert_eq!(provider.to("strong", "This is a quick first pass"), finished.picks.windows.min(scout::MOST_FALLBACKS));
        assert!(!finished.picks.picks.is_empty());
    });
}

#[test]
fn a_run_stops_asking_at_its_spending_ceiling() {
    use crate::model::prices::{self, Usage};

    struct Dear;
    impl ModelProvider for Dear {
        fn id(&self) -> &str {
            "fake"
        }
        fn label(&self) -> &str {
            "The fake model"
        }
        fn status(&self) -> ProviderStatus {
            ProviderStatus::missing(self)
        }
        fn ask_json(&self, _: &str, _: &Value, _: &AskOptions) -> Result<Value> {
            prices::report_usage(Usage { cost_usd: Some(0.6), ..Usage::default() });
            Ok(serde_json::json!({}))
        }
    }

    with_home("ceiling-home", || {
        std::env::set_var("CLIPKIT_JOB_MAX_USD", "1");
        let meter = usage::Meter::default();
        let metered = meter.step(&Dear, "window");
        let asked: Vec<bool> = (0..3).map(|_| metered.ask_json("q", &Value::Null, &AskOptions::default()).is_ok()).collect();
        std::env::remove_var("CLIPKIT_JOB_MAX_USD");
        assert_eq!(asked, [true, true, false]);
    });
}

#[test]
fn a_later_step_counts_what_the_log_says_was_spent_and_a_request_that_timed_out() {
    use crate::problem::{Code, Problem};

    /// A request that may be billed and never says what it used.
    struct Silent;
    impl ModelProvider for Silent {
        fn id(&self) -> &str {
            "openrouter"
        }
        fn label(&self) -> &str {
            "Silent"
        }
        fn status(&self) -> ProviderStatus {
            ProviderStatus::missing(self)
        }
        fn model_for(&self, _: &AskOptions) -> Option<String> {
            Some("anthropic/claude-sonnet-5.5".into())
        }
        fn ask_json(&self, _: &str, _: &Value, _: &AskOptions) -> Result<Value> {
            Err(Problem::new(Code::TookTooLong, "too long").into())
        }
    }

    with_home("ceiling-log-home", || {
        std::env::set_var("CLIPKIT_JOB_MAX_USD", "0.5");
        let folder = scratch("ceiling-log");
        let ask = |folder: &Path| usage::Meter::for_job(folder, None).step(&Silent, "window").ask_json("q", &Value::Null, &AskOptions::default());
        // Each step is a meter of its own, as on a machine of its own: what the ones before spent is read from the log.
        let codes: Vec<Code> = (0..8).map(|_| Problem::of(&ask(&folder).unwrap_err()).code).collect();
        std::env::remove_var("CLIPKIT_JOB_MAX_USD");
        let log = usage::saved(&folder);
        let spent: f64 = log.calls.iter().filter_map(|call| call.usage.as_ref()?.cost_usd).sum();
        // $0.08 each (8,000 tokens written at Sonnet's price): seven fit before the eighth is refused.
        assert_eq!((log.calls.len(), codes[6], codes[7]), (7, Code::TookTooLong, Code::SpendLimit), "{codes:?}");
        assert!(spent > 0.5 && spent < 0.6, "{spent}");
    });
}
