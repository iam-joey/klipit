//! Meta's Marketing API, the part Boost uses to run a posted Reel as an ad: list the ad accounts, make a campaign, an ad set, a creative and an ad
//! (always paused), switch them on or off, delete them again, and read how the ad is doing.
//!
//! Every call goes to the same Graph server as posting (a fake one in the tests and the practice mode) with the person's *user* token that has
//! `ads_management` and `ads_read`; the Page token that posts Reels cannot manage ads. A token or permission that is missing or ran out is
//! [`AdsError::NeedsSetup`] ("Set up Boost" again), everything else is a plain [`Failure`]. See `docs/research/instagram-boost-api.md`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::graph::{explain, from_ureq, temporary, Client, Failure};
use crate::redact::redact;

/// The two extra permissions Boost asks for, only when the person sets Boost up.
pub const ADS_SCOPES: [&str; 2] = ["ads_management", "ads_read"];

/// Why an ads call did not work.
#[derive(Debug, Clone, PartialEq)]
pub enum AdsError {
    /// The ads login is missing, ran out, or does not have `ads_management` / `ads_read`: the person has to run "Set up Boost".
    NeedsSetup(String),
    Failed(Failure),
}

impl From<Failure> for AdsError {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::Login(message) => AdsError::NeedsSetup(message),
            other => AdsError::Failed(other),
        }
    }
}

impl AdsError {
    pub fn message(&self) -> &str {
        match self {
            AdsError::NeedsSetup(message) => message,
            AdsError::Failed(failure) => failure.message(),
        }
    }
}

/// Whether Meta's answer says the ads permission is missing (or the login ran out), as opposed to a problem with what was asked.
fn needs_setup(body: &Value) -> bool {
    let error = &body["error"];
    let code = error["code"].as_i64().unwrap_or(0);
    let message = error["message"].as_str().unwrap_or("").to_lowercase();
    matches!(code, 10 | 190) || (200..=299).contains(&code) || message.contains("ads_management") || message.contains("ads_read")
}

/// One ad account the person can pay ads from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdAccount {
    /// Meta's id with the `act_` in front.
    pub id: String,
    pub name: String,
    /// "INR", "USD"...
    pub currency: String,
    /// Meta's `account_status`: 1 is active.
    pub status: u32,
}

impl AdAccount {
    pub fn is_active(&self) -> bool {
        self.status == 1
    }

    /// Why this account cannot run ads right now, in plain words; none when it can.
    pub fn problem(&self) -> Option<&'static str> {
        match self.status {
            1 => None,
            2 => Some("This ad account is disabled by Meta."),
            3 => Some("This ad account has an unpaid balance."),
            7 => Some("Meta is reviewing this ad account."),
            8 => Some("This ad account is waiting for a payment to settle."),
            9 => Some("This ad account is in a grace period for a failed payment."),
            100 | 101 | 202 => Some("This ad account is closed or closing."),
            _ => Some("This ad account is not active."),
        }
    }

    fn from_json(item: &Value) -> Option<Self> {
        let id = item["id"].as_str()?;
        let id = if id.starts_with("act_") { id.to_string() } else { format!("act_{id}") };
        Some(Self {
            id,
            name: item["name"].as_str().unwrap_or("(no name)").to_string(),
            currency: item["currency"].as_str().unwrap_or("").to_uppercase(),
            status: item["account_status"].as_u64().unwrap_or(0) as u32,
        })
    }
}

/// How many of the currency's smallest units make one whole unit (INR: 100 paise to the rupee). Budgets go to Meta in the smallest unit.
/// The offset-1 list is Meta's own table (developers.facebook.com/docs/marketing-api/currencies): every other currency there has offset 100.
/// A currency missing from this list is sent x100, which for a true offset-1 currency would be 100 times the amount shown: keep it complete.
pub fn currency_offset(currency: &str) -> u64 {
    match currency {
        "CLP" | "COP" | "CRC" | "HUF" | "ISK" | "IDR" | "JPY" | "KRW" | "PYG" | "TWD" | "VND" => 1,
        _ => 100,
    }
}

/// What Meta says about one ad: where it is in review, and why not when it was turned down.
#[derive(Debug, Clone, PartialEq)]
pub struct AdState {
    pub effective_status: String,
    pub reason: Option<String>,
}

/// An ad's results so far. Money is in whole units of the ad account's currency, as Meta gives it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AdNumbers {
    pub spend: f64,
    pub reach: u64,
    pub impressions: u64,
    pub clicks: u64,
    /// Meta's `actions`: `(action_type, count)`.
    pub actions: Vec<(String, u64)>,
}

impl AdNumbers {
    pub fn action(&self, names: &[&str]) -> Option<u64> {
        names.iter().find_map(|name| self.actions.iter().find(|(kind, _)| kind == name).map(|(_, count)| *count))
    }
}

/// Reads a number Meta sends as a string ("42.50") or as a number.
fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok())).filter(|n| n.is_finite() && *n >= 0.0)
}

impl AdNumbers {
    /// Reads the answer of `GET /{ad}/insights`: `data[0]`. An empty `data` is "no numbers yet" (`None`), not zero.
    pub fn from_insights(said: &Value) -> Option<Self> {
        let row = said["data"].as_array()?.first()?;
        let count = |name: &str| number(&row[name]).map_or(0, |n| n.round() as u64);
        let actions = row["actions"]
            .as_array()
            .map(|items| items.iter().filter_map(|item| Some((item["action_type"].as_str()?.to_string(), number(&item["value"])?.round() as u64))).collect())
            .unwrap_or_default();
        // Clicks that open the link: for profile ads these are the closest thing to a visit when Meta does not name one.
        let clicks = number(&row["inline_link_clicks"]).or_else(|| number(&row["clicks"])).map_or(0, |n| n.round() as u64);
        Some(Self { spend: number(&row["spend"]).unwrap_or(0.0), reach: count("reach"), impressions: count("impressions"), clicks, actions })
    }
}

/// The words Meta gives for why an ad was turned down: `ad_review_feedback` (policy name to explanation, maybe nested), else `issues_info`.
fn reason_of(ad: &Value) -> Option<String> {
    fn collect(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) if !text.trim().is_empty() => out.push(text.trim().to_string()),
            Value::Object(map) => map.values().for_each(|inner| collect(inner, out)),
            Value::Array(items) => items.iter().for_each(|inner| collect(inner, out)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    collect(&ad["ad_review_feedback"], &mut found);
    if found.is_empty() {
        for issue in ad["issues_info"].as_array().map(Vec::as_slice).unwrap_or_default() {
            if let Some(text) = issue["error_message"].as_str().or(issue["error_summary"].as_str()) {
                found.push(text.to_string());
            }
        }
    }
    found.dedup();
    if found.is_empty() {
        None
    } else {
        Some(redact(&found.into_iter().take(2).collect::<Vec<_>>().join(" ")))
    }
}

impl Client {
    /// One Marketing API call (a form POST when `form` is given, else a GET with `query`, or a DELETE), with the ads token in a header.
    fn ads_call(&self, method: &str, path: &str, query: &[(&str, &str)], form: Option<&[(&str, &str)]>, token: &str) -> Result<Value, AdsError> {
        let url = self.url(path);
        let mut request = match method {
            "POST" => self.agent.post(&url),
            "DELETE" => self.agent.delete(&url),
            _ => self.agent.get(&url),
        };
        for (key, value) in query {
            request = request.query(key, value);
        }
        let request = request.timeout(Duration::from_secs(60)).set("Authorization", &format!("Bearer {token}"));
        let sent = match form {
            Some(form) => request.send_form(form),
            None => request.call(),
        };
        match sent {
            Ok(response) => response.into_json().map_err(|_| AdsError::Failed(temporary("Meta sent an answer that could not be read."))),
            Err(ureq::Error::Status(status, response)) => {
                let text = response.into_string().unwrap_or_default();
                let body = serde_json::from_str::<Value>(&text).unwrap_or(Value::Null);
                if needs_setup(&body) {
                    Err(AdsError::NeedsSetup(redact(body["error"]["message"].as_str().unwrap_or("Meta says the ads permission is missing."))))
                } else {
                    // A request that went wrong at Meta's end after it was sent is the caller's to judge (see `Boosts`): it never retries a create.
                    Err(AdsError::from(explain(status, &body)))
                }
            }
            Err(error) => Err(AdsError::from(from_ureq(error))),
        }
    }

    /// The ad accounts the login can use. Needs `ads_management` (or `ads_read`).
    pub fn ad_accounts(&self, token: &str) -> Result<Vec<AdAccount>, AdsError> {
        let said = self.ads_call("GET", "me/adaccounts", &[("fields", "name,currency,account_status"), ("limit", "100")], None, token)?;
        Ok(said["data"].as_array().map(Vec::as_slice).unwrap_or_default().iter().filter_map(AdAccount::from_json).collect())
    }

    pub fn ad_account(&self, id: &str, token: &str) -> Result<AdAccount, AdsError> {
        let said = self.ads_call("GET", id, &[("fields", "name,currency,account_status")], None, token)?;
        AdAccount::from_json(&said).ok_or_else(|| AdsError::Failed(temporary("Meta did not describe the ad account.")))
    }

    /// Makes something under an ad account (`campaigns`, `adsets`, `adcreatives`, `ads`) and gives its id. A form value that is an object is
    /// given as JSON text, as the Marketing API wants.
    pub fn make(&self, ad_account: &str, edge: &str, fields: &[(&str, String)], token: &str) -> Result<String, AdsError> {
        let form: Vec<(&str, &str)> = fields.iter().map(|(key, value)| (*key, value.as_str())).collect();
        let said = self.ads_call("POST", &format!("{ad_account}/{edge}"), &[], Some(&form), token)?;
        said["id"].as_str().map(str::to_string).ok_or_else(|| AdsError::Failed(temporary("Meta did not say what it made.")))
    }

    /// Sets the status (`ACTIVE`, `PAUSED`, `ARCHIVED`) of a campaign, ad set or ad.
    pub fn set_status(&self, id: &str, status: &str, token: &str) -> Result<(), AdsError> {
        self.ads_call("POST", id, &[], Some(&[("status", status)]), token).map(|_| ())
    }

    /// Deletes a campaign, ad set, creative or ad.
    pub fn remove(&self, id: &str, token: &str) -> Result<(), AdsError> {
        self.ads_call("DELETE", id, &[], None, token).map(|_| ())
    }

    /// Where an ad is in Meta's review and delivery, and why not when it was turned down.
    pub fn ad_state(&self, ad: &str, token: &str) -> Result<AdState, AdsError> {
        let said = self.ads_call("GET", ad, &[("fields", "effective_status,configured_status,ad_review_feedback,issues_info")], None, token)?;
        let effective_status = said["effective_status"].as_str().unwrap_or("").to_string();
        let reason = reason_of(&said);
        Ok(AdState { effective_status, reason })
    }

    /// What the ad has done so far (all time); `None` while Meta has no numbers (it is still in review).
    pub fn ad_numbers(&self, ad: &str, token: &str) -> Result<Option<AdNumbers>, AdsError> {
        let said = self.ads_call(
            "GET",
            &format!("{ad}/insights"),
            &[("fields", "spend,reach,impressions,clicks,inline_link_clicks,actions"), ("date_preset", "maximum")],
            None,
            token,
        )?;
        Ok(AdNumbers::from_insights(&said))
    }
}

/// The JSON text of a value, for a form field.
pub fn json_text(value: Value) -> String {
    value.to_string()
}

/// The targeting of an ad set.
pub fn targeting(countries: &[String], age_min: u8, age_max: u8) -> Value {
    json!({
        "geo_locations": {"countries": countries},
        "age_min": age_min,
        "age_max": age_max,
        "publisher_platforms": ["instagram"],
        "instagram_positions": ["stream", "reels", "explore"],
        "targeting_automation": {"advantage_audience": 0}
    })
}
