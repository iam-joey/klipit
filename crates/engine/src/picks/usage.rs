//! A record of every request made to the language model for a video, so the
//! person can see how much of their plan a video took.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::cache::Answers;
use crate::model::prices::{self, Usage};
use crate::model::tiers::Tiers;
use crate::model::{self, AskOptions, ModelProvider, ProviderStatus};
use crate::paths;
use crate::problem::{Code, Problem};

const USAGE_FILE: &str = "pick-usage.json";
/// The most US dollars one run of requests may spend before no more are sent.
const CEILING_VARIABLE: &str = "CLIPKIT_JOB_MAX_USD";
/// The ceiling in Clipkit Cloud when none is given: several times what a long video takes. A person's own Mac has none.
const CLOUD_CEILING: f64 = 3.0;

fn ceiling() -> Option<f64> {
    std::env::var(CEILING_VARIABLE).ok().and_then(|text| text.trim().parse().ok()).or_else(|| crate::mode::is_cloud().then_some(CLOUD_CEILING))
}

/// One request to the model, whether or not it was answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Call {
    /// What it was for: "window 3 of 11", "ranking", "kind of video".
    pub step: String,
    /// When it was sent, in seconds since 1970.
    pub at: u64,
    pub seconds: f64,
    pub answered: bool,
    /// The model it went to, by name ("Sonnet"); not known for a request made before this was recorded, or when the
    /// program chose its own.
    #[serde(default)]
    pub model: Option<String>,
    /// What it used and what that costs at API prices; not there for a request made before this was recorded, or when the
    /// program did not say.
    #[serde(default)]
    pub usage: Option<Usage>,
}

/// Everything asked of the model for one video, over all the runs it took.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Log {
    pub calls: Vec<Call>,
    /// Questions answered from the saved answers, which asked nothing of the model and cost nothing.
    #[serde(default)]
    pub cached: usize,
}

impl Log {
    pub fn seconds(&self) -> f64 {
        seconds(&self.calls)
    }
}

/// The model that answered most recently, by name.
pub fn last_model(folder: &Path) -> Option<String> {
    saved(folder)
        .calls
        .iter()
        .rev()
        .find(|call| call.answered)
        .and_then(|call| call.model.clone())
}

/// How long the model took over `calls`, added up.
fn seconds(calls: &[Call]) -> f64 {
    calls.iter().fold(0.0, |total, call| total + call.seconds)
}

/// The saved log of the video in `folder`.
pub fn saved(folder: &Path) -> Log {
    paths::read_json(&folder.join(USAGE_FILE)).unwrap_or_default()
}

/// Adds the requests of another log to the video's saved one.
pub fn add(folder: &Path, more: &Log) -> Result<()> {
    if more.calls.is_empty() && more.cached == 0 {
        return Ok(());
    }
    let mut log = saved(folder);
    log.calls.extend(more.calls.iter().cloned());
    log.cached += more.cached;
    paths::write_atomic(&folder.join(USAGE_FILE), &serde_json::to_string_pretty(&log)?)
}

pub fn remove(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(USAGE_FILE));
}

/// Collects the requests of one run, from every thread, and adds them to the saved log.
#[derive(Default)]
pub struct Meter {
    calls: Mutex<Vec<Call>>,
    /// Where answers are kept by what was asked; `None` asks the model every time.
    answers: Option<Answers>,
    cached: AtomicUsize,
}

impl Meter {
    /// A meter that keeps answers in `answers`, and gives a question asked before the answer it had.
    pub fn keeping(answers: Option<Answers>) -> Self {
        Self { answers, ..Self::default() }
    }

    /// The meter for a step on `provider`: answers are kept when the video's work is split between two models.
    pub fn for_provider(provider: &dyn ModelProvider) -> Self {
        Self::keeping(Tiers::for_provider(provider).and_then(|_| Answers::standard()))
    }

    /// A provider that does what `inner` does and notes each request under `step`.
    pub fn step<'a>(
        &'a self,
        inner: &'a dyn ModelProvider,
        step: impl Into<String>,
    ) -> Metered<'a> {
        Metered {
            inner,
            meter: self,
            step: step.into(),
        }
    }

    /// What the requests of this run have cost, where it is known.
    fn spent(&self) -> f64 {
        self.calls.lock().unwrap().iter().filter_map(|call| call.usage.as_ref()?.cost_usd).sum()
    }

    /// The requests of this run, and how long the model took over them.
    pub fn this_run(&self) -> (usize, f64) {
        let calls = self.calls.lock().unwrap();
        (calls.len(), seconds(&calls))
    }

    /// Adds this run's requests to the video's saved log.
    pub fn save(&self, folder: &Path) -> Result<()> {
        let log = Log { calls: self.calls.lock().unwrap().clone(), cached: self.cached.load(Ordering::SeqCst) };
        add(folder, &log)
    }
}

pub struct Metered<'a> {
    inner: &'a dyn ModelProvider,
    meter: &'a Meter,
    step: String,
}

impl ModelProvider for Metered<'_> {
    fn id(&self) -> &str {
        self.inner.id()
    }

    fn label(&self) -> &str {
        self.inner.label()
    }

    fn status(&self) -> ProviderStatus {
        self.inner.status()
    }

    fn sees_pictures(&self) -> bool {
        self.inner.sees_pictures()
    }

    fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let started = Instant::now();
        let asked = self.inner.model_for(options).filter(|model| !model.is_empty());
        prices::reset_usage();
        let kept = self.meter.answers.as_ref().and_then(|answers| Answers::key(self.inner.id(), asked.as_deref(), prompt, schema, options).map(|key| (answers, key)));
        if let Some(answer) = kept.as_ref().and_then(|(answers, key)| answers.get(key, schema)) {
            self.meter.cached.fetch_add(1, Ordering::SeqCst);
            tracing::info!(step = self.step, "model answer reused");
            return Ok(answer);
        }
        if ceiling().is_some_and(|most| self.meter.spent() >= most) {
            return Err(Problem::new(Code::Refused, "This video reached the most that may be spent on it, so no more was asked of the AI.").into());
        }
        let model = asked.map(|model| model::model_label(self.inner.id(), &model));
        let reply = self.inner.ask_json(prompt, schema, options);
        let call = Call {
            step: self.step.clone(),
            at,
            seconds: (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
            answered: reply.is_ok(),
            model,
            usage: prices::last_usage(),
        };
        self.meter.calls.lock().unwrap().push(call);
        if let (Some((answers, key)), Ok(reply)) = (&kept, &reply) {
            answers.put(key, schema, reply);
        }
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Answers(&'static str);

    impl ModelProvider for Answers {
        fn id(&self) -> &str {
            self.0
        }
        fn label(&self) -> &str {
            self.0
        }
        fn status(&self) -> ProviderStatus {
            ProviderStatus::missing(self)
        }
        fn ask_json(&self, _: &str, _: &Value, _: &AskOptions) -> Result<Value> {
            Ok(Value::Null)
        }
    }

    #[test]
    fn the_log_names_the_model_each_request_went_to() {
        let folder = crate::process::scratch("usage-model");
        let meter = Meter::default();
        let asked = |model: Option<&str>| AskOptions {
            model: model.map(str::to_string),
            ..AskOptions::default()
        };
        meter
            .step(&Answers("claude"), "ranking")
            .ask_json("x", &Value::Null, &asked(Some("opus")))
            .unwrap();
        // A model set up by hand with nothing chosen has no name to show.
        meter
            .step(&Answers("somewhere"), "ranking")
            .ask_json("x", &Value::Null, &asked(None))
            .unwrap();
        meter.save(&folder).unwrap();
        let models: Vec<_> = saved(&folder)
            .calls
            .into_iter()
            .map(|call| call.model)
            .collect();
        assert_eq!(models, [Some("Opus 5.5".to_string()), None]);
        assert_eq!(
            last_model(&folder),
            None,
            "the last answered request has no name"
        );
        assert_eq!(
            serde_json::from_str::<Log>(
                r#"{"calls":[{"step":"a","at":1,"seconds":1.0,"answered":true}]}"#
            )
            .unwrap()
            .calls[0]
                .model,
            None
        );
    }
}
