//! What a job may still spend on the AI (`CLIPKIT_JOB_MAX_USD`; on a server, $3 when not set).
//!
//! Before a request is sent the most it could cost is set aside, and what it did cost takes that place when it is answered.
//! Requests sent side by side wait for each other once what is set aside would pass the ceiling, so the ceiling can be passed
//! by no more than one request that was sent with nothing else on the way. The count is one for the whole job: every step and
//! every thread shares it, and it starts from what the video's saved log says was already spent, which is how a step on
//! another machine knows (the log is carried between steps).

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::Duration;

use crate::model::compat::MOST_TOKENS;
use crate::model::prices::{self, Price, Usage};
use crate::model::AskOptions;

const CEILING_VARIABLE: &str = "CLIPKIT_JOB_MAX_USD";
const SERVER_CEILING: f64 = 3.0;
/// What a picture shown to a model is taken to be, in tokens.
const PICTURE_TOKENS: u64 = 2000;
/// The answer a request that gave none is taken to have written, when it may have been billed.
const LOST_ANSWER_TOKENS: u64 = 8000;

/// The most US dollars a job may spend on the AI, when there is a limit.
pub(crate) fn ceiling() -> Option<f64> {
    std::env::var(CEILING_VARIABLE).ok().and_then(|text| text.trim().parse().ok()).or_else(|| crate::mode::on_a_server().then_some(SERVER_CEILING))
}

/// The price a model is counted at; one with no known price is counted as the dearest there is.
fn price(model: Option<&str>) -> &'static Price {
    model.and_then(prices::price_of).unwrap_or(&prices::FABLE_5_1)
}

/// About how many tokens a request is: three letters to a token, which counts more rather than fewer.
pub(crate) fn input_tokens(prompt: &str, shape: &serde_json::Value, options: &AskOptions) -> u64 {
    let letters = prompt.len() + options.system.as_deref().map_or(0, str::len) + shape.to_string().len();
    letters as u64 / 3 + PICTURE_TOKENS * options.images.len() as u64
}

fn priced(model: Option<&str>, input: u64, output: u64) -> Usage {
    let mut usage = Usage { input_tokens: input, output_tokens: output, ..Usage::default() };
    let price = price(model);
    usage.cost_usd = Some(prices::cost(price, &usage));
    usage.model = Some(model.map_or_else(|| price.label.to_string(), |model| prices::price_of(model).map_or(model, |price| price.label).to_string()));
    usage
}

/// The most a request can cost: all it sends, and the longest answer allowed.
pub(crate) fn worst(model: Option<&str>, input: u64) -> Usage {
    priced(model, input, u64::from(MOST_TOKENS))
}

/// What a request that gave no answer to read is counted as.
pub(crate) fn lost(model: Option<&str>, input: u64) -> Usage {
    priced(model, input, LOST_ANSWER_TOKENS)
}

/// A reply's usage with a cost, worked out when the model has no price of its own.
pub(crate) fn with_cost(model: Option<&str>, mut usage: Usage) -> Usage {
    if usage.cost_usd.is_none() && !usage.included_in_plan {
        usage.cost_usd = Some(prices::cost(price(model), &usage));
    }
    usage
}

#[derive(Default)]
struct Spent {
    spent: f64,
    held: f64,
}

pub(crate) struct Account {
    state: Mutex<Spent>,
    settled: Condvar,
}

/// The accounts in use. One goes when the last meter of its job does: the next starts again from the saved log.
static ACCOUNTS: Mutex<Option<HashMap<String, Weak<Account>>>> = Mutex::new(None);

/// The account called `key`, which starts at `already` when nothing is using it.
pub(crate) fn account(key: &str, already: impl FnOnce() -> f64) -> Arc<Account> {
    let mut accounts = ACCOUNTS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let accounts = accounts.get_or_insert_default();
    if let Some(account) = accounts.get(key).and_then(Weak::upgrade) {
        return account;
    }
    accounts.retain(|_, account| account.strong_count() > 0);
    let account = Arc::new(Account { state: Mutex::new(Spent { spent: already(), held: 0.0 }), settled: Condvar::new() });
    accounts.insert(key.to_string(), Arc::downgrade(&account));
    account
}

impl Account {
    fn state(&self) -> MutexGuard<'_, Spent> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Sets `most` aside for a request, waiting for those on the way when there may not be room. `None` when the job has
    /// spent all it may, or `stopped` says to give up.
    pub(crate) fn hold(self: &Arc<Self>, most: f64, ceiling: f64, stopped: &dyn Fn() -> bool) -> Option<Hold> {
        let mut state = self.state();
        loop {
            if state.spent >= ceiling || stopped() {
                return None;
            }
            if state.held <= 0.0 || state.spent + state.held + most <= ceiling {
                state.held += most;
                return Some(Hold { account: self.clone(), most, settled: false });
            }
            state = self.settled.wait_timeout(state, Duration::from_millis(100)).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
    }
}

/// Money set aside for one request.
pub(crate) struct Hold {
    account: Arc<Account>,
    most: f64,
    settled: bool,
}

impl Hold {
    fn give_back(&mut self, cost: f64) {
        let mut state = self.account.state();
        state.held = (state.held - self.most).max(0.0);
        state.spent += cost;
        self.settled = true;
        drop(state);
        self.account.settled.notify_all();
    }

    /// The request is over and cost `cost`.
    pub(crate) fn settle(mut self, cost: f64) {
        self.give_back(cost);
    }
}

impl Drop for Hold {
    /// A request that never came back to say what it cost is counted at its most.
    fn drop(&mut self) {
        if !self.settled {
            self.give_back(self.most);
        }
    }
}
