//! What a job may still spend on the AI (`CLIPKIT_JOB_MAX_USD`; on a server, $3 when not set).
//!
//! Before a request is sent the most it could cost is set aside, and what it did cost takes that place when it is answered.
//! Requests sent side by side wait for each other once what is set aside would pass the ceiling, so the ceiling can be passed
//! by no more than one request that was sent with nothing else on the way. The count is one for the whole job: every step and
//! every thread shares it, and it starts from what the video's saved log says was already spent, which is how a step on
//! another machine knows (the log is carried between steps).

use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use crate::model::compat::MOST_TOKENS;
use crate::model::prices::{self, Price, Usage};
use crate::model::AskOptions;

const CEILING_VARIABLE: &str = "CLIPKIT_JOB_MAX_USD";
const SERVER_CEILING: f64 = 3.0;
/// The longest a request waits for those on the way to leave it room, before the job is failed: longer than any one of them
/// may take.
pub(crate) const PATIENCE: Duration = Duration::from_secs(15 * 60);
/// What a picture shown to a model is taken to be, in tokens.
const PICTURE_TOKENS: u64 = 2000;
/// The answer a request that gave none is taken to have written, when it may have been billed.
const LOST_ANSWER_TOKENS: u64 = 8000;

/// An amount of money that can be counted with: a number of dollars, zero or more.
pub(crate) fn is_amount(usd: f64) -> bool {
    usd.is_finite() && usd >= 0.0
}

/// The most US dollars a job may spend on the AI, when there is a limit. A setting that is not an amount of money does not
/// take the limit away: the server's holds.
pub(crate) fn ceiling() -> Option<f64> {
    let set = std::env::var(CEILING_VARIABLE).ok().map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
    let Some(set) = set else {
        return crate::mode::on_a_server().then_some(SERVER_CEILING);
    };
    let amount = set.parse().ok().filter(|usd| is_amount(*usd));
    if amount.is_none() {
        tracing::warn!("{CEILING_VARIABLE} is not an amount of money: the limit is ${SERVER_CEILING}");
    }
    Some(amount.unwrap_or(SERVER_CEILING))
}

/// Money is added up in millionths of a dollar: whole numbers come back to exactly nothing when taken away again, as
/// fractions do not.
fn millionths(usd: f64) -> u64 {
    (usd * 1e6).round() as u64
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
pub(crate) fn worst(model: Option<&str>, input: u64, most_tokens: Option<u32>) -> Usage {
    priced(model, input, u64::from(most_tokens.unwrap_or(MOST_TOKENS)))
}

/// What a request that gave no answer to read is counted as.
pub(crate) fn lost(model: Option<&str>, input: u64) -> Usage {
    priced(model, input, LOST_ANSWER_TOKENS)
}

/// A reply's usage with a cost, worked out when the model has no price of its own.
pub(crate) fn with_cost(model: Option<&str>, mut usage: Usage) -> Usage {
    if !usage.cost_usd.is_some_and(is_amount) && !usage.included_in_plan {
        usage.cost_usd = Some(prices::cost(price(model), &usage));
    }
    usage
}

/// What a job has spent and what is set aside, in millionths of a dollar.
#[derive(Default)]
struct Spent {
    spent: u64,
    held: u64,
    /// The requests sent and not yet answered.
    on_the_way: usize,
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
    let account = Arc::new(Account { state: Mutex::new(Spent { spent: millionths(already()), ..Spent::default() }), settled: Condvar::new() });
    accounts.insert(key.to_string(), Arc::downgrade(&account));
    account
}

/// Why nothing was set aside for a request.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Refusal {
    /// The job has spent all it may.
    Spent,
    /// Those on the way did not leave room in time.
    NoRoom,
    /// The job was stopped.
    Stopped,
}

impl Account {
    fn state(&self) -> MutexGuard<'_, Spent> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Sets `most` aside for a request. With others on the way and no room beside them, it waits for them, for `patience`
    /// at the longest; with none on the way it never waits.
    pub(crate) fn hold(self: &Arc<Self>, most: f64, ceiling: f64, patience: Duration, stopped: &dyn Fn() -> bool) -> Result<Hold, Refusal> {
        let (most, ceiling) = (millionths(most), millionths(ceiling));
        let began = Instant::now();
        let mut state = self.state();
        loop {
            if stopped() {
                return Err(Refusal::Stopped);
            }
            if state.spent >= ceiling {
                return Err(Refusal::Spent);
            }
            if state.on_the_way == 0 || state.spent.saturating_add(state.held).saturating_add(most) <= ceiling {
                state.held = state.held.saturating_add(most);
                state.on_the_way += 1;
                return Ok(Hold { account: self.clone(), most, settled: false });
            }
            if began.elapsed() >= patience {
                return Err(Refusal::NoRoom);
            }
            state = self.settled.wait_timeout(state, Duration::from_millis(100)).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
    }
}

/// Money set aside for one request.
pub(crate) struct Hold {
    account: Arc<Account>,
    most: u64,
    settled: bool,
}

impl Hold {
    fn give_back(&mut self, cost: u64) {
        let mut state = self.account.state();
        state.held = state.held.saturating_sub(self.most);
        state.on_the_way = state.on_the_way.saturating_sub(1);
        state.spent = state.spent.saturating_add(cost);
        self.settled = true;
        drop(state);
        self.account.settled.notify_all();
    }

    /// The request is over and cost `cost`; one that is not an amount of money is counted at the most it could have been.
    pub(crate) fn settle(mut self, cost: f64) {
        let cost = if is_amount(cost) { millionths(cost) } else { self.most };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_waits_only_so_long_for_room_and_not_at_all_with_none_on_the_way() {
        let account = account("budget-waits", || 0.0);
        let going = || false;
        let first = account.hold(0.9, 1.0, PATIENCE, &going).expect("nothing is on the way");
        assert_eq!(account.hold(0.9, 1.0, Duration::from_millis(30), &going).err(), Some(Refusal::NoRoom));
        first.settle(f64::NAN);
        // What was no amount is counted at the most: $0.90 of $1 is spent, and a request that does not fit goes at once.
        let second = account.hold(0.9, 1.0, Duration::ZERO, &going).expect("nothing is on the way");
        second.settle(0.2);
        assert_eq!(account.hold(0.1, 1.0, PATIENCE, &going).err(), Some(Refusal::Spent));
    }
}
