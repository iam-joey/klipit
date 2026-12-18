//! Boost: running a Reel that Clipkit posted as a paid Instagram ad, through Meta's Marketing API, with strict money safety.
//!
//! The rules, all enforced here and not only in the window:
//! * Nothing is ever boosted by itself. [`Boosts::start`] needs the person's explicit confirm *and* the total they were shown, and refuses when
//!   the two differ.
//! * A most-per-boost limit ([`DEFAULT_CAP_INR`] unless the person sets another) that a boost cannot exceed. The budget is sent as a *lifetime*
//!   budget (daily x days) with an end time, so that the total really is the most that can be spent (a daily budget can overspend a day by a quarter).
//! * Everything is made `PAUSED` first and switched on only when the campaign, ad set, creative and ad all exist. A failure anywhere deletes
//!   what was made, and a boost that was being made when the app closed is cleaned up the next time it opens ([`Boosts::recover`]).
//! * One boost per post at a time, and each submit carries a key, so a double click or a retry cannot make two.
//! * The ads login is the person's own, kept in the Keychain, and only asked for when they set Boost up.
//!
//! Results come from the ads insights, asked at most every 30 minutes per boost (by the same background worker as the Reel stats).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use clipkit_engine::export::Cancel;
use clipkit_engine::paths;
use clipkit_engine::problem::{Code, Problem};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::ads::{currency_offset, json_text, targeting, AdAccount, AdNumbers, AdsError, ADS_SCOPES};
use crate::graph::Failure;
use crate::queue::{Queue, State};
use crate::service::{problem_of, Instagram};

const FILE: &str = "instagram-boosts.json";
const PRACTICE_FILE: &str = "instagram-practice-boosts.json";

/// The most one boost may cost, in whole rupees, when the person has not set another. Used only for an ad account in rupees.
pub const DEFAULT_CAP_INR: u32 = 500;
/// A boost runs at most this many days.
pub const MOST_DAYS: u32 = 30;
/// A boost's results are not asked for more often than this (seconds).
pub const REFRESH_GAP: i64 = 30 * 60;
/// What `Problem::about` says when the answer is "set Boost up first".
pub const SETUP_SUBJECT: &str = "boost_setup";

/// The people can be aimed at in these countries; the EU's are left out because Meta wants extra paperwork (DSA payer and beneficiary) there.
const EU: [&str; 27] = [
    "AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GR", "HU", "IE", "IT", "LV", "LT", "LU", "MT", "NL", "PL", "PT", "RO", "SK", "SI", "ES", "SE",
];
/// Meta's `actions` names for a profile visit that I could not confirm from the documentation; the first one present is used.
const PROFILE_VISIT_ACTIONS: [&str; 4] = ["instagram_profile_visits", "profile_visit", "ig_profile_visit", "instagram_profile_visit"];

/// What the boost is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goal {
    /// People who open the Instagram profile.
    ProfileVisits,
    /// Followers and other activity on the profile.
    ProfileEngagement,
    /// Likes, comments, shares and saves on the reel itself.
    PostEngagement,
}

impl Goal {
    pub fn label(self) -> &'static str {
        match self {
            Goal::ProfileVisits => "Profile visits",
            Goal::ProfileEngagement => "Followers and profile activity",
            Goal::PostEngagement => "Likes and comments on the reel",
        }
    }

    fn objective(self) -> &'static str {
        match self {
            Goal::ProfileVisits => "OUTCOME_TRAFFIC",
            Goal::ProfileEngagement | Goal::PostEngagement => "OUTCOME_ENGAGEMENT",
        }
    }

    fn optimization_goal(self) -> &'static str {
        match self {
            Goal::ProfileVisits => "PROFILE_VISIT",
            Goal::ProfileEngagement => "PROFILE_AND_PAGE_ENGAGEMENT",
            Goal::PostEngagement => "POST_ENGAGEMENT",
        }
    }

    fn on_profile(self) -> bool {
        self != Goal::PostEngagement
    }
}

/// How far a boost is. `Creating` .. `Problem` are the open ones: the post cannot be boosted again until the boost is over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Being made at Meta (a few seconds); nothing can spend yet.
    Creating,
    /// Could not be made; what was made was removed. Nothing was spent.
    Failed,
    /// Meta is reviewing the ad.
    InReview,
    Running,
    Paused,
    /// The time was up (or the budget spent).
    Finished,
    /// Meta turned the ad down; `reason` says why.
    Rejected,
    /// The ad account has no way to pay: it does not start until one is added in Ads Manager.
    NeedsPayment,
    /// The person stopped it.
    Stopped,
    /// Meta says something is wrong with the ad (`reason`).
    Problem,
}

impl Stage {
    pub fn is_open(self) -> bool {
        matches!(self, Stage::Creating | Stage::InReview | Stage::Running | Stage::Paused | Stage::NeedsPayment | Stage::Problem)
    }
}

/// What an ad has achieved so far, in the units a person thinks in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoostNumbers {
    /// Money spent so far, in whole units of the ad account's currency (with the fraction).
    pub spend: f64,
    pub reach: u64,
    pub impressions: u64,
    pub clicks: u64,
    /// The thing the goal is about (profile visits...), when Meta says it.
    pub results: Option<u64>,
    pub result_label: String,
    pub cost_per_result: Option<f64>,
    pub taken_at: i64,
}

/// One boost of one posted reel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Boost {
    pub id: String,
    /// What the window sent with the submit: the same key twice is the same boost.
    pub key: String,
    pub post_id: String,
    pub media_id: String,
    /// The Instagram account's id and user name.
    pub account: String,
    pub username: String,
    pub ad_account: String,
    pub currency: String,
    pub goal: Goal,
    /// Whole units of the currency.
    pub daily: u32,
    pub days: u32,
    /// The most this boost can cost: `daily` x `days`.
    pub total: u32,
    pub countries: Vec<String>,
    pub age_min: u8,
    pub age_max: u8,
    pub stage: Stage,
    /// Why it is rejected, stopped short, or failed, in plain words.
    pub reason: Option<String>,
    pub campaign_id: Option<String>,
    pub adset_id: Option<String>,
    pub creative_id: Option<String>,
    pub ad_id: Option<String>,
    pub created_at: i64,
    pub start_at: i64,
    pub end_at: i64,
    pub numbers: Option<BoostNumbers>,
    /// When Meta was last asked about it (0: never).
    pub last_checked: i64,
    /// Its results were read after it ended: no more asking.
    pub final_read: bool,
    /// Something was made at Meta that Clipkit could not remove or pause: look in Ads Manager.
    pub leftovers: Vec<String>,
}

/// What the window sends to start a boost.
#[derive(Debug, Clone, Deserialize)]
pub struct BoostRequest {
    pub post_id: String,
    /// Made once when the dialog opens: submitting twice with it is one boost.
    pub key: String,
    pub daily: u32,
    pub days: u32,
    pub goal: Goal,
    pub countries: Vec<String>,
    pub age_min: u8,
    pub age_max: u8,
    /// The total the person was shown ("You'll spend at most ... in all") and said yes to: it must be what `daily` x `days` makes.
    pub confirmed_total: u32,
    pub confirmed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    ad_account: Option<AdAccount>,
    /// The most per boost the person set, with the currency it was set for.
    cap: Option<u32>,
    cap_currency: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Data {
    settings: Settings,
    boosts: Vec<Boost>,
}

/// What the window shows of Boost's setup.
#[derive(Debug, Clone, Serialize)]
pub struct BoostStatus {
    /// The ads login exists (the permission login was done).
    pub logged_in: bool,
    pub ad_account: Option<AdAccount>,
    /// Boosting is possible: the ads login and an ad account.
    pub ready: bool,
    /// The most one boost may cost, in whole units of the ad account's currency; none while it has to be set (an account not in rupees).
    pub cap: Option<u32>,
    /// The cap is the built-in default (the person has not set one).
    pub cap_is_default: bool,
    pub most_days: u32,
    pub practice: bool,
    pub scopes: Vec<&'static str>,
}

/// What "Set up Boost" gives back: the status and the ad accounts to choose from.
#[derive(Debug, Clone, Serialize)]
pub struct BoostSetup {
    pub status: BoostStatus,
    pub ad_accounts: Vec<AdAccount>,
}

/// What a round of asking did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct BoostRound {
    pub checked: usize,
    pub failed: usize,
    /// The ads login does not work any more: Boost has to be set up again.
    pub needs_setup: bool,
}

type Now = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct Boosts {
    instagram: Arc<Instagram>,
    queue: Arc<Queue>,
    file: PathBuf,
    data: Mutex<Data>,
    now: Now,
    /// One boost is made at a time: a second submit waits, and then finds the first one.
    making: Mutex<()>,
}

fn refused(message: impl Into<String>) -> Problem {
    Problem::new(Code::BadInput, message)
}

/// The answer "set Boost up (again)": the window shows the Set up Boost button for it.
fn needs_setup(detail: &str) -> anyhow::Error {
    Problem::new(Code::NotSignedIn, "Boost needs your permission to run ads.")
        .fix("Press Set up Boost, and tick every permission Facebook asks about.")
        .about(SETUP_SUBJECT)
        .detail(detail.to_string())
        .into()
}

fn ads_problem(error: AdsError) -> anyhow::Error {
    match error {
        AdsError::NeedsSetup(message) => needs_setup(&message),
        AdsError::Failed(failure) => problem_of(&failure).into(),
    }
}

/// What Meta's refusal of the ad set means for the goal: the person picks another one, nothing is switched silently.
fn goal_problem(goal: Goal, error: AdsError) -> anyhow::Error {
    match error {
        AdsError::Failed(Failure::Permanent(said)) => Problem::new(Code::Refused, format!("Meta did not accept the goal “{}” for this ad account. {said}", goal.label()))
            .fix("Pick another goal and try again. Nothing was spent.")
            .into(),
        other => ads_problem(other),
    }
}

fn valid_country(code: &str) -> bool {
    code.len() == 2 && code.chars().all(|c| c.is_ascii_uppercase())
}

/// The whole-currency amount the boost can cost at most.
pub fn total_of(daily: u32, days: u32) -> Option<u32> {
    daily.checked_mul(days)
}

fn cap_for(settings: &Settings, currency: &str) -> (Option<u32>, bool) {
    if let (Some(cap), Some(set_for)) = (settings.cap, settings.cap_currency.as_deref()) {
        if set_for == currency {
            return (Some(cap), false);
        }
    }
    if currency == "INR" {
        (Some(DEFAULT_CAP_INR), true)
    } else {
        (None, true)
    }
}

/// Meta's `effective_status` of an ad as a stage.
fn stage_of(effective: &str, end_at: i64, now: i64, current: Stage) -> Stage {
    match effective {
        "DISAPPROVED" => Stage::Rejected,
        "PENDING_BILLING_INFO" => Stage::NeedsPayment,
        "WITH_ISSUES" => Stage::Problem,
        "ARCHIVED" | "DELETED" => {
            if now >= end_at && current != Stage::Stopped {
                Stage::Finished
            } else {
                Stage::Stopped
            }
        }
        _ if now >= end_at => Stage::Finished,
        "PENDING_REVIEW" | "IN_PROCESS" | "PREAPPROVED" => Stage::InReview,
        "PAUSED" | "CAMPAIGN_PAUSED" | "ADSET_PAUSED" => Stage::Paused,
        "ACTIVE" => Stage::Running,
        _ => current,
    }
}

fn numbers_of(goal: Goal, found: &AdNumbers, now: i64) -> BoostNumbers {
    let (results, label) = match goal {
        Goal::ProfileVisits => match found.action(&PROFILE_VISIT_ACTIONS) {
            Some(visits) => (Some(visits), "profile visits"),
            // Meta did not say how many visits: its link clicks are the nearest thing, and the label says so.
            None => (Some(found.clicks), "clicks (Meta gave no profile visit count)"),
        },
        Goal::ProfileEngagement => (found.action(&["page_engagement", "post_engagement"]), "profile and post actions"),
        Goal::PostEngagement => (found.action(&["post_engagement"]), "likes, comments and shares"),
    };
    let cost_per_result = results.filter(|count| *count > 0).map(|count| found.spend / count as f64);
    BoostNumbers { spend: found.spend, reach: found.reach, impressions: found.impressions, clicks: found.clicks, results, result_label: label.to_string(), cost_per_result, taken_at: now }
}

impl Boosts {
    pub fn open(instagram: Arc<Instagram>, queue: Arc<Queue>, practice: bool) -> Self {
        Self::open_at(&paths::home().join(if practice { PRACTICE_FILE } else { FILE }), instagram, queue, Arc::new(clipkit_engine::library::now))
    }

    pub fn open_at(file: &Path, instagram: Arc<Instagram>, queue: Arc<Queue>, now: Now) -> Self {
        Self { instagram, queue, file: file.to_path_buf(), data: Mutex::new(paths::read_json(file).unwrap_or_default()), now, making: Mutex::new(()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn save(&self, data: &Data) {
        if let Err(error) = self.try_save(data) {
            tracing::error!("instagram: the boosts could not be saved: {error}");
        }
    }

    fn try_save(&self, data: &Data) -> Result<()> {
        let text = serde_json::to_string_pretty(data)?;
        paths::write_atomic(&self.file, &text)
    }

    /// Changes one boost and saves it. Returns the boost as it is now.
    fn change(&self, id: &str, edit: impl FnOnce(&mut Boost)) -> Option<Boost> {
        let mut data = self.lock();
        let boost = data.boosts.iter_mut().find(|boost| boost.id == id)?;
        edit(boost);
        let boost = boost.clone();
        self.save(&data);
        Some(boost)
    }

    fn token(&self) -> Result<String> {
        self.instagram.ads_token().ok_or_else(|| needs_setup("No ads login is saved."))
    }

    // ---- setting up

    pub fn status(&self) -> BoostStatus {
        let data = self.lock();
        let ad_account = data.settings.ad_account.clone();
        let logged_in = self.instagram.ads_token().is_some();
        let (cap, cap_is_default) = ad_account.as_ref().map_or((None, true), |account| cap_for(&data.settings, &account.currency));
        BoostStatus { logged_in, ready: logged_in && ad_account.is_some(), ad_account, cap, cap_is_default, most_days: MOST_DAYS, practice: self.instagram.is_practice(), scopes: ADS_SCOPES.to_vec() }
    }

    /// "Set up Boost": the Facebook login again with `ads_management` and `ads_read` added, then the ad accounts to choose from.
    pub fn set_up(&self, cancel: &Cancel, open: &dyn Fn(&str) -> Result<()>) -> Result<BoostSetup> {
        self.instagram.connect_for_ads(cancel, open)?;
        let ad_accounts = match self.ad_accounts() {
            Ok(accounts) => accounts,
            Err(error) if Problem::of(&error).about_is(SETUP_SUBJECT) => {
                return Err(Problem::new(Code::Refused, "Facebook did not give Clipkit permission to run ads.")
                    .fix("Press Set up Boost again, and in Facebook's window keep every box ticked, including the ad accounts.")
                    .detail(Problem::of(&error).detail.unwrap_or_default())
                    .into());
            }
            Err(error) => return Err(error),
        };
        Ok(BoostSetup { status: self.status(), ad_accounts })
    }

    /// The ad accounts the ads login can use. Meta's `account_status` says which of them can run ads.
    pub fn ad_accounts(&self) -> Result<Vec<AdAccount>> {
        let token = self.token()?;
        self.instagram.client.ad_accounts(&token).map_err(ads_problem)
    }

    /// Saves the ad account the person chose. It must be active.
    pub fn choose_ad_account(&self, id: &str) -> Result<BoostStatus> {
        let account = self.ad_accounts()?.into_iter().find(|account| account.id == id).ok_or_else(|| refused("That ad account is not one of yours any more.").fix("Press Set up Boost to see the list again."))?;
        if let Some(why) = account.problem() {
            return Err(refused(why).fix("Fix it in Meta's Ads Manager, or choose another ad account.").into());
        }
        {
            let mut data = self.lock();
            data.settings.ad_account = Some(account);
            self.save(&data);
        }
        Ok(self.status())
    }

    /// Sets the most one boost may cost, in whole units of the chosen ad account's currency.
    pub fn set_cap(&self, max: u32) -> Result<BoostStatus> {
        if !(1..=1_000_000).contains(&max) {
            return Err(refused("That limit does not make sense.").fix("Type a whole amount, such as 500.").into());
        }
        {
            let mut data = self.lock();
            let Some(account) = data.settings.ad_account.clone() else {
                return Err(refused("Choose an ad account first: the limit is in its currency.").into());
            };
            data.settings.cap = Some(max);
            data.settings.cap_currency = Some(account.currency);
            self.save(&data);
        }
        Ok(self.status())
    }

    // ---- the boosts

    /// Every boost, oldest first.
    pub fn list(&self) -> Vec<Boost> {
        self.lock().boosts.clone()
    }

    pub fn get(&self, id: &str) -> Option<Boost> {
        self.lock().boosts.iter().find(|boost| boost.id == id).cloned()
    }

    /// Checks what can be checked about a request without asking Meta: the amounts, the audience, the confirm. Returns the total.
    fn check_request(&self, request: &BoostRequest, cap: Option<u32>, currency: &str) -> Result<u32, Problem> {
        if !request.confirmed {
            return Err(refused("A boost starts only when you confirm it.").fix("Tick the box that says you agree to spend that amount, then press Boost."));
        }
        if request.daily == 0 {
            return Err(refused("The daily amount must be at least 1.").fix("Type a whole amount."));
        }
        if request.days == 0 || request.days > MOST_DAYS {
            return Err(refused(format!("A boost runs for 1 to {MOST_DAYS} days.")));
        }
        let total = total_of(request.daily, request.days).ok_or_else(|| refused("That amount is far too large."))?;
        if request.confirmed_total != total {
            return Err(refused("The total you confirmed is not the total of this boost.").fix("Look at the total in the box, then confirm again."));
        }
        let Some(cap) = cap else {
            return Err(refused(format!("Set the most you will ever spend on one boost first, in {currency}.")).fix("Type it in the Boost settings."));
        };
        if total > cap {
            return Err(refused(format!("This boost would cost up to {total} {currency}, but your limit per boost is {cap} {currency}.")).fix("Lower the daily amount or the days, or raise the limit in the Boost settings."));
        }
        if request.countries.is_empty() || request.countries.len() > 10 || !request.countries.iter().all(|code| valid_country(code)) {
            return Err(refused("Choose one to ten countries, by their two-letter code (IN for India)."));
        }
        if let Some(eu) = request.countries.iter().find(|code| EU.contains(&code.as_str())) {
            return Err(refused(format!("Boosting to {eu} is not supported yet: Meta asks for extra paperwork for the European Union.")));
        }
        if request.age_min < 18 || request.age_max > 65 || request.age_min > request.age_max {
            return Err(refused("The ages must be between 18 and 65, the first not above the second."));
        }
        Ok(total)
    }

    /// Makes a boost: checks, then campaign, ad set, creative and ad, all paused, then switches them on. When anything fails, what was made is removed.
    pub fn start(&self, request: BoostRequest) -> Result<Boost> {
        let _making = self.making.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // The same key again is the same boost: whatever became of the first try is the answer (a boost that could not be made is an answer of "no",
        // not a boost that started).
        if let Some(have) = self.lock().boosts.iter().find(|boost| boost.key == request.key && !request.key.is_empty()) {
            if have.stage == Stage::Failed {
                let why = have.reason.clone().unwrap_or_else(|| "The boost could not be made.".into());
                return Err(refused(why).fix("Nothing was spent. Press Boost again to make a new try.").into());
            }
            return Ok(have.clone());
        }
        if request.key.trim().is_empty() {
            return Err(refused("The boost has no key.").into());
        }
        let post = self.queue.get(&request.post_id).ok_or_else(|| refused("That post is not in Clipkit any more."))?;
        let (Some(media_id), State::Posted) = (post.media_id.clone(), post.state) else {
            return Err(refused("Only a reel that is posted to Instagram can be boosted.").into());
        };
        if self.lock().boosts.iter().any(|boost| boost.post_id == post.id && boost.stage.is_open()) {
            return Err(refused("This reel already has a boost that is not over.").fix("Stop it first, or wait until it ends.").into());
        }
        let account = self.instagram.accounts().into_iter().find(|account| account.ig_user_id == post.account).ok_or_else(|| refused("That Instagram account is not connected any more.").fix("Connect it again in Settings."))?;
        if account.needs_reconnect {
            return Err(refused(format!("The login of @{} no longer works.", account.username)).fix("Reconnect it in Settings → Instagram.").into());
        }
        let token = self.token()?;
        let chosen = self.lock().settings.ad_account.clone().ok_or_else(|| needs_setup("No ad account is chosen."))?;
        // The account as Meta has it now: its currency or state may have changed since it was chosen, and the limit is in its currency.
        let current = self.instagram.client.ad_account(&chosen.id, &token).map_err(ads_problem)?;
        if let Some(why) = current.problem() {
            return Err(refused(why).fix("Fix it in Meta's Ads Manager, or choose another ad account.").into());
        }
        if current != chosen {
            let mut data = self.lock();
            data.settings.ad_account = Some(current.clone());
            self.save(&data);
        }
        // The amounts the person confirmed were shown in the currency they chose the account with: money in another currency is not what they agreed to.
        if current.currency != chosen.currency {
            return Err(refused(format!("This ad account is now in {}, not {}: the amounts you saw were in {}.", current.currency, chosen.currency, chosen.currency)).fix("Close the window, open Boost again and check the amounts.").into());
        }
        let cap = cap_for(&self.lock().settings, &current.currency).0;
        let total = self.check_request(&request, cap, &current.currency).map_err(anyhow::Error::from)?;

        let now = (self.now)();
        let start_at = now + 60;
        let end_at = start_at + i64::from(request.days) * 86_400;
        let boost = Boost {
            id: format!("boost-{now}-{}", self.lock().boosts.len() + 1),
            key: request.key.clone(),
            post_id: post.id.clone(),
            media_id: media_id.clone(),
            account: post.account.clone(),
            username: post.username.clone(),
            ad_account: current.id.clone(),
            currency: current.currency.clone(),
            goal: request.goal,
            daily: request.daily,
            days: request.days,
            total,
            countries: request.countries.clone(),
            age_min: request.age_min,
            age_max: request.age_max,
            stage: Stage::Creating,
            reason: None,
            campaign_id: None,
            adset_id: None,
            creative_id: None,
            ad_id: None,
            created_at: now,
            start_at,
            end_at,
            numbers: None,
            last_checked: 0,
            final_read: false,
            leftovers: Vec::new(),
        };
        // Written down before anything is made at Meta: a crash from here on is found by `recover`. When it cannot be written down, nothing is made.
        {
            let mut data = self.lock();
            data.boosts.push(boost.clone());
            if let Err(error) = self.try_save(&data) {
                data.boosts.pop();
                tracing::error!("instagram: the boost could not be written down: {error}");
                return Err(Problem::new(Code::Unexpected, "Clipkit could not save the boost, so it was not made. Nothing was spent.").fix("Check that the disk is not full, then try again.").into());
            }
        }
        match self.make_and_switch_on(&boost, &token, &account.page_id, &account.username) {
            Ok(()) => {}
            Err(error) => {
                let leftovers = self.clean_up(&boost.id, &token);
                let problem = Problem::of(&error);
                let said = if leftovers.is_empty() { problem.message.clone() } else { format!("{} Clipkit could not remove everything it made at Meta: look for “Clipkit boost” in Ads Manager and delete it there.", problem.message) };
                self.change(&boost.id, |boost| {
                    boost.stage = Stage::Failed;
                    boost.reason = Some(said);
                    boost.leftovers = leftovers;
                });
                return Err(error);
            }
        }
        let made = self.change(&boost.id, |boost| {
            boost.stage = Stage::InReview;
            boost.reason = None;
        });
        tracing::info!(post = %post.id, total, "instagram: a boost was started");
        made.ok_or_else(|| refused("The boost was lost.").into())
    }

    /// Campaign, ad set, creative and ad, each paused and its id written down at once; then the ad, the ad set and last the campaign are switched on.
    fn make_and_switch_on(&self, boost: &Boost, token: &str, page_id: &str, username: &str) -> Result<()> {
        let client = &self.instagram.client;
        let goal = boost.goal;
        let label: String = {
            let post = self.queue.get(&boost.post_id);
            let words = post.map(|post| if post.title.trim().is_empty() { post.caption } else { post.title }).unwrap_or_default();
            words.split_whitespace().take(6).collect::<Vec<_>>().join(" ")
        };
        let name = format!("Clipkit boost · {} · {}", if label.is_empty() { &boost.media_id } else { &label }, boost.username);
        let offset = currency_offset(&boost.currency);
        let minor = |whole: u32| (u64::from(whole) * offset).to_string();

        let campaign = client
            .make(
                &boost.ad_account,
                "campaigns",
                &[("name", name.clone()), ("objective", goal.objective().into()), ("special_ad_categories", "[]".into()), ("status", "PAUSED".into())],
                token,
            )
            .map_err(ads_problem)?;
        self.change(&boost.id, |boost| boost.campaign_id = Some(campaign.clone()));

        let mut adset = vec![
            ("name", name.clone()),
            ("campaign_id", campaign.clone()),
            ("status", "PAUSED".into()),
            ("billing_event", "IMPRESSIONS".into()),
            ("optimization_goal", goal.optimization_goal().into()),
            ("bid_strategy", "LOWEST_COST_WITHOUT_CAP".into()),
            // A lifetime budget is a hard total for the ad set's whole run: "at most daily x days".
            ("lifetime_budget", minor(boost.total)),
            ("start_time", boost.start_at.to_string()),
            ("end_time", boost.end_at.to_string()),
            ("targeting", json_text(targeting(&boost.countries, boost.age_min, boost.age_max))),
        ];
        if goal.on_profile() {
            adset.push(("destination_type", "INSTAGRAM_PROFILE".into()));
            adset.push(("promoted_object", json_text(json!({"page_id": page_id}))));
        }
        let adset = client.make(&boost.ad_account, "adsets", &adset, token).map_err(|error| goal_problem(goal, error))?;
        self.change(&boost.id, |boost| boost.adset_id = Some(adset.clone()));

        let mut creative = vec![
            ("name", name.clone()),
            ("object_id", page_id.to_string()),
            ("instagram_user_id", boost.account.clone()),
            ("source_instagram_media_id", boost.media_id.clone()),
        ];
        if goal.on_profile() {
            creative.push(("call_to_action", json_text(json!({"type": "VIEW_INSTAGRAM_PROFILE", "value": {"link": format!("https://www.instagram.com/{username}/")}}))));
        }
        let creative = client.make(&boost.ad_account, "adcreatives", &creative, token).map_err(ads_problem)?;
        self.change(&boost.id, |boost| boost.creative_id = Some(creative.clone()));

        let ad = client
            .make(
                &boost.ad_account,
                "ads",
                &[("name", name), ("adset_id", adset.clone()), ("creative", json_text(json!({"creative_id": creative}))), ("status", "PAUSED".into())],
                token,
            )
            .map_err(ads_problem)?;
        self.change(&boost.id, |boost| boost.ad_id = Some(ad.clone()));

        // Only now, with all four made, is anything switched on; the campaign last, because nothing can deliver while it is paused.
        for id in [&ad, &adset, &campaign] {
            client.set_status(id, "ACTIVE", token).map_err(ads_problem)?;
        }
        Ok(())
    }

    /// Deletes what a boost made at Meta (and pauses what cannot be deleted). Returns what could be neither.
    fn clean_up(&self, id: &str, token: &str) -> Vec<String> {
        let Some(boost) = self.get(id) else { return Vec::new() };
        let mut left = Vec::new();
        for object in [&boost.ad_id, &boost.creative_id, &boost.adset_id, &boost.campaign_id].into_iter().flatten() {
            if self.instagram.client.remove(object, token).is_ok() {
                continue;
            }
            // Not deletable (or not found): at least paused, which costs nothing. A creative cannot be paused and costs nothing anyway.
            let creative = boost.creative_id.as_deref() == Some(object.as_str());
            if !creative && self.instagram.client.set_status(object, "PAUSED", token).is_err() {
                left.push(object.clone());
            }
        }
        left
    }

    /// A boost that was being made when the app closed: what it had made is removed (a half-made boost might be half switched on).
    pub fn recover(&self) {
        // Not while a boost is being made right now: that one is not a leftover.
        let _making = self.making.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let creating: Vec<Boost> = self.list().into_iter().filter(|boost| boost.stage == Stage::Creating).collect();
        for boost in creating {
            let leftovers = match self.instagram.ads_token() {
                Some(token) => self.clean_up(&boost.id, &token),
                None => [&boost.campaign_id, &boost.adset_id, &boost.creative_id, &boost.ad_id].into_iter().flatten().cloned().collect(),
            };
            self.change(&boost.id, |boost| {
                boost.stage = Stage::Failed;
                boost.reason = Some(if leftovers.is_empty() {
                    "Clipkit was closed while this boost was being made. What was made was removed; nothing was spent.".to_string()
                } else {
                    "Clipkit was closed while this boost was being made, and could not remove all of it. Look for “Clipkit boost” in Ads Manager and delete it there.".to_string()
                });
                boost.leftovers = leftovers;
            });
        }
    }

    // ---- pause, resume, stop

    fn open_boost(&self, id: &str) -> Result<Boost> {
        let boost = self.get(id).ok_or_else(|| refused("That boost is not in the list any more."))?;
        if boost.campaign_id.is_none() {
            return Err(refused("That boost was never made.").into());
        }
        Ok(boost)
    }

    /// Pauses the campaign: nothing more is spent.
    pub fn pause(&self, id: &str) -> Result<Boost> {
        let boost = self.open_boost(id)?;
        if !matches!(boost.stage, Stage::InReview | Stage::Running | Stage::NeedsPayment | Stage::Problem) {
            return Err(refused("This boost is not running, so there is nothing to pause.").into());
        }
        let token = self.token()?;
        self.instagram.client.set_status(boost.campaign_id.as_deref().unwrap_or_default(), "PAUSED", &token).map_err(|error| match error {
            AdsError::NeedsSetup(message) => needs_setup(&message),
            other => Problem::new(Code::Refused, format!("Meta did not pause it: {}", other.message())).fix("Pause or stop it in Meta's Ads Manager.").into(),
        })?;
        self.change(id, |boost| boost.stage = Stage::Paused).ok_or_else(|| refused("The boost was lost.").into())
    }

    /// Switches a paused boost on again (while its time is not over; the total it may cost does not change).
    pub fn resume(&self, id: &str) -> Result<Boost> {
        let boost = self.open_boost(id)?;
        if boost.stage != Stage::Paused {
            return Err(refused("This boost is not paused.").into());
        }
        if (self.now)() >= boost.end_at {
            return Err(refused("This boost's time is over.").into());
        }
        let token = self.token()?;
        self.instagram.client.set_status(boost.campaign_id.as_deref().unwrap_or_default(), "ACTIVE", &token).map_err(ads_problem)?;
        self.change(id, |boost| boost.stage = Stage::InReview);
        // What Meta says now: running, or back in review.
        let _ = self.check_one(id, &token);
        self.get(id).ok_or_else(|| refused("The boost was lost.").into())
    }

    /// Stops the boost for good (the campaign is archived: it cannot be switched on again from Clipkit), and reads its final numbers.
    pub fn stop(&self, id: &str) -> Result<Boost> {
        let boost = self.open_boost(id)?;
        if !boost.stage.is_open() || boost.stage == Stage::Creating {
            return Err(refused("This boost is already over.").into());
        }
        let token = self.token()?;
        self.instagram.client.set_status(boost.campaign_id.as_deref().unwrap_or_default(), "ARCHIVED", &token).map_err(|error| match error {
            AdsError::NeedsSetup(message) => needs_setup(&message),
            other => Problem::new(Code::Refused, format!("Meta did not stop it: {}", other.message())).fix("Stop it in Meta's Ads Manager.").into(),
        })?;
        let now = (self.now)();
        self.change(id, |boost| {
            boost.stage = Stage::Stopped;
            boost.reason = Some("You stopped it.".into());
        });
        if let Some(ad) = boost.ad_id.as_deref() {
            if let Ok(Some(found)) = self.instagram.client.ad_numbers(ad, &token) {
                self.change(id, |boost| {
                    boost.numbers = Some(numbers_of(boost.goal, &found, now));
                    boost.last_checked = now;
                    boost.final_read = true;
                });
            }
        }
        self.get(id).ok_or_else(|| refused("The boost was lost.").into())
    }

    // ---- results

    /// Asks Meta about one boost now and writes down the answer.
    fn check_one(&self, id: &str, token: &str) -> Result<(), AdsError> {
        let Some(boost) = self.get(id) else { return Ok(()) };
        let Some(ad) = boost.ad_id.clone() else { return Ok(()) };
        let now = (self.now)();
        let state = self.instagram.client.ad_state(&ad, token)?;
        let numbers = self.instagram.client.ad_numbers(&ad, token);
        if let Err(AdsError::NeedsSetup(message)) = &numbers {
            return Err(AdsError::NeedsSetup(message.clone()));
        }
        self.change(id, |boost| {
            boost.last_checked = now;
            let before = boost.stage;
            if boost.stage != Stage::Stopped {
                boost.stage = stage_of(&state.effective_status, boost.end_at, now, boost.stage);
            }
            boost.reason = match boost.stage {
                Stage::Rejected => Some(state.reason.clone().unwrap_or_else(|| "Meta did not say why.".into())),
                Stage::NeedsPayment => Some("The ad account has no payment method Meta can charge. Add one in Ads Manager and the ad will start.".into()),
                Stage::Problem => Some(state.reason.clone().unwrap_or_else(|| "Meta says there is a problem with this ad.".into())),
                Stage::Stopped if before == Stage::Stopped => boost.reason.clone(),
                Stage::Stopped => Some("It was stopped in Ads Manager.".into()),
                _ => None,
            };
            if let Ok(Some(found)) = &numbers {
                boost.numbers = Some(numbers_of(boost.goal, found, now));
                boost.final_read = !boost.stage.is_open() && boost.stage != Stage::Failed;
            } else if !boost.stage.is_open() && matches!(numbers, Ok(None)) {
                // Over, and Meta has no numbers (turned down before it ever ran): nothing more to ask.
                boost.final_read = true;
            }
        });
        Ok(())
    }

    /// Asks Meta about every boost that is due: one not asked about in the last [`REFRESH_GAP`], or never. An ended boost is read once more and
    /// then left alone. One boost's trouble does not stop the others; a login that does not work stops the round.
    pub fn refresh(&self) -> BoostRound {
        let now = (self.now)();
        let due: Vec<String> = self
            .list()
            .into_iter()
            .filter(|boost| boost.ad_id.is_some() && boost.stage != Stage::Creating && boost.stage != Stage::Failed && (boost.stage.is_open() || !boost.final_read))
            .filter(|boost| boost.last_checked == 0 || now - boost.last_checked >= REFRESH_GAP)
            .map(|boost| boost.id)
            .collect();
        let mut round = BoostRound::default();
        if due.is_empty() {
            return round;
        }
        let Some(token) = self.instagram.ads_token() else {
            round.needs_setup = true;
            return round;
        };
        for id in due {
            match self.check_one(&id, &token) {
                Ok(()) => round.checked += 1,
                Err(AdsError::NeedsSetup(message)) => {
                    tracing::warn!("instagram: boost results cannot be read, the ads login is not good ({message})");
                    round.needs_setup = true;
                    return round;
                }
                Err(AdsError::Failed(failure)) => {
                    tracing::info!("instagram: a boost was not read: {}", failure.message());
                    round.failed += 1;
                    if matches!(failure, Failure::Temporary { .. }) {
                        return round;
                    }
                }
            }
        }
        round
    }
}

trait AboutIs {
    fn about_is(&self, subject: &str) -> bool;
}

impl AboutIs for Problem {
    fn about_is(&self, subject: &str) -> bool {
        self.subject.as_deref() == Some(subject)
    }
}

#[cfg(test)]
mod tests;
