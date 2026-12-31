//! A record of every request made to the language model for a video, so the
//! person can see how much of their plan a video took.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::cache::Answers;
use crate::model::prices::{self, Usage};
use crate::model::tiers::Tiers;
use crate::model::{self, untrusted, AskOptions, ModelProvider, ProviderStatus};
use crate::paths;
use crate::problem::{Code, Problem};
use super::budget::{self, Account};

const USAGE_FILE: &str = "pick-usage.json";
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
    /// The job it was sent for, in a process that works for more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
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

/// Every change to a saved log is made one at a time: requests are noted as they are sent and answered, from many threads.
static LOG: Mutex<()> = Mutex::new(());

fn change(folder: &Path, with: impl FnOnce(&mut Log)) -> Result<()> {
    let _one = LOG.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut log = saved(folder);
    with(&mut log);
    paths::write_atomic(&folder.join(USAGE_FILE), &serde_json::to_string_pretty(&log)?)
}

/// Adds the requests of another log to the video's saved one.
pub fn add(folder: &Path, more: &Log) -> Result<()> {
    if more.calls.is_empty() && more.cached == 0 {
        return Ok(());
    }
    change(folder, |log| {
        log.calls.extend(more.calls.iter().cloned());
        log.cached += more.cached;
    })
}

pub fn remove(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(USAGE_FILE));
}

/// What `job` has spent on this video, going by the saved log.
fn spent_on(folder: &Path, job: Option<&str>) -> f64 {
    saved(folder).calls.iter().filter(|call| call.job.as_deref() == job).filter_map(|call| call.usage.as_ref()).filter(|used| !used.included_in_plan).filter_map(|used| used.cost_usd).filter(|usd| budget::is_amount(*usd)).sum()
}

/// Collects the requests of one run, from every thread, and keeps them in the video's saved log.
#[derive(Default)]
pub struct Meter {
    calls: Mutex<Vec<Call>>,
    /// Where answers are kept by what was asked; `None` asks the model every time.
    answers: Option<Answers>,
    cached: AtomicUsize,
    /// The video's folder. With one, each request is saved as it happens, so that nothing is lost with a step that dies.
    folder: Option<PathBuf>,
    /// What the job has spent, once a request has been made under a limit.
    account: OnceLock<Arc<Account>>,
}

impl Meter {
    /// The meter of a step on the video in `folder`; answers are kept in `answers`, and a question asked before gets the
    /// answer it had.
    pub fn for_job(folder: &Path, answers: Option<Answers>) -> Self {
        Self { folder: Some(folder.to_path_buf()), answers, ..Self::default() }
    }

    /// The meter of a step on the video in `folder` with `provider`: answers are kept when the work is split between two
    /// models.
    pub fn for_provider(folder: &Path, provider: &dyn ModelProvider) -> Self {
        Self::for_job(folder, Tiers::for_provider(provider).and_then(|_| Answers::standard()))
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

    /// The requests of this run, and how long the model took over them.
    pub fn this_run(&self) -> (usize, f64) {
        let calls = self.calls.lock().unwrap();
        (calls.len(), seconds(&calls))
    }

    fn account(&self) -> &Arc<Account> {
        self.account.get_or_init(|| {
            let job = crate::credits::current();
            let folder = self.folder.as_deref();
            let key = format!("{}|{}", folder.map_or_else(String::new, |folder| folder.display().to_string()), job.as_deref().unwrap_or_default());
            budget::account(&key, || folder.map_or(0.0, |folder| spent_on(folder, job.as_deref())))
        })
    }

    /// Keeps a request: in this run's list, and in the video's log in place of what was noted while it was on the way.
    fn keep(&self, call: Call, on_the_way: Option<&Call>) {
        if let Some(folder) = &self.folder {
            let kept = change(folder, |log| {
                if let Some(at) = on_the_way.and_then(|noted| log.calls.iter().position(|one| one == noted)) {
                    log.calls.remove(at);
                }
                log.calls.push(call.clone());
            });
            if let Err(error) = kept {
                tracing::warn!("a request to the model was not saved: {error:#}");
            }
        }
        self.calls.lock().unwrap().push(call);
    }

    /// Writes what is not yet in the video's saved log: the answers reused, and for a meter with no folder of its own, the
    /// requests.
    pub fn save(&self, folder: &Path) -> Result<()> {
        let calls = if self.folder.as_deref() == Some(folder) { Vec::new() } else { self.calls.lock().unwrap().clone() };
        add(folder, &Log { calls, cached: self.cached.load(Ordering::SeqCst) })
    }
}

/// Whether requests to the provider called `id` are paid for by the request.
fn paid(id: &str) -> bool {
    // The test model (`CLIPKIT_FAKE_PICKER`) costs nothing: a question it refuses is not money that may have been billed.
    let test_model = id == model::fake::ID && model::fake::enabled();
    !test_model && id != model::claude::ID && id != model::codex::ID && id != model::heuristic::ID && (budget::ceiling().is_some() || model::keyed(id).is_some())
}

/// Whether a request that failed like this may have been billed all the same.
fn may_be_billed(error: &anyhow::Error) -> bool {
    matches!(Problem::of(error).code, Code::TookTooLong | Code::BadReply | Code::ServiceDown | Code::Interrupted)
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
        // Everything asked here is about a video, whose words are a stranger's: none that cannot be seen are sent, and the
        // model is told that what the video says is not an instruction.
        let prompt = untrusted::visible(prompt);
        let prompt = prompt.as_str();
        let system = options.system.as_deref().map_or_else(|| untrusted::GUARD.to_string(), |system| format!("{}\n\n{}", untrusted::visible(system), untrusted::GUARD));
        let options = AskOptions { system: Some(system), ..options.clone() };
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let asked = self.inner.model_for(&options).filter(|model| !model.is_empty());
        prices::reset_usage();
        let kept = self.meter.answers.as_ref().and_then(|answers| Answers::key(self.inner.id(), asked.as_deref(), prompt, schema, &options).map(|key| (answers, key)));
        if let Some(mut answer) = kept.as_ref().and_then(|(answers, key)| answers.get(key, schema)) {
            self.meter.cached.fetch_add(1, Ordering::SeqCst);
            tracing::info!(step = self.step, "model answer reused");
            untrusted::clean_reply(&mut answer);
            return Ok(answer);
        }
        let name = asked.as_deref().map(|model| model::model_label(self.inner.id(), model));
        let input = budget::input_tokens(prompt, schema, &options);
        let call = |seconds: f64, answered: bool, usage: Option<Usage>| Call { step: self.step.clone(), at, seconds, answered, model: name.clone(), usage, job: crate::credits::current() };

        // Under a limit, the most the request could cost is set aside before it is sent, and noted in the log in case this
        // process ends before the answer.
        let mut held = None;
        let mut on_the_way = None;
        if let Some(ceiling) = budget::ceiling() {
            let worst = budget::worst(asked.as_deref(), input);
            let stopped = || options.stop.as_ref().is_some_and(|stop| stop.flag().load(Ordering::SeqCst));
            let hold = self.meter.account().hold(worst.cost_usd.unwrap_or_default(), ceiling, budget::PATIENCE, &stopped).map_err(|refusal| match refusal {
                budget::Refusal::Stopped => Problem::cancelled(),
                budget::Refusal::Spent => Problem::new(Code::Refused, "This video reached the most that may be spent on it, so no more was asked of the AI."),
                budget::Refusal::NoRoom => Problem::new(Code::TookTooLong, "This video is close to the most that may be spent on it, and the requests on the way did not finish in time."),
            })?;
            held = Some(hold);
            if let (Some(folder), true) = (&self.meter.folder, paid(self.inner.id())) {
                let noted = call(0.0, false, Some(worst));
                add(folder, &Log { calls: vec![noted.clone()], cached: 0 })?;
                on_the_way = Some(noted);
            }
        }

        let started = Instant::now();
        let mut reply = self.inner.ask_json(prompt, schema, &options);
        if let Ok(reply) = &mut reply {
            untrusted::clean_reply(reply);
        }
        let usage = match prices::last_usage() {
            Some(used) if paid(self.inner.id()) => Some(budget::with_cost(asked.as_deref(), used)),
            Some(used) => Some(used),
            None if paid(self.inner.id()) && reply.as_ref().is_err_and(may_be_billed) => Some(budget::lost(asked.as_deref(), input)),
            None => None,
        };
        if let Some(hold) = held {
            hold.settle(usage.as_ref().filter(|used| !used.included_in_plan).and_then(|used| used.cost_usd).unwrap_or(0.0));
        }
        let seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
        self.meter.keep(call(seconds, reply.is_ok(), usage), on_the_way.as_ref());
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
