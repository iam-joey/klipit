//! The ads side of the fake Meta: ad accounts, campaigns, ad sets, creatives and ads (made, switched on and off, deleted), Meta's review of an ad
//! and its results. It checks the fields the way the Marketing API documentation says (see `docs/research/instagram-boost-api.md`), so a
//! test fails when Clipkit sends something Meta would refuse, and it remembers every object so that a test can see what was left behind.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::{Call, FakeMeta, Reply, State};

/// What Meta's review says about an ad.
#[derive(Debug, Clone, PartialEq)]
pub enum Review {
    Pending,
    Approved,
    /// Turned down, with Meta's reason.
    Disapproved(String),
}

/// A campaign, ad set, creative or ad that was made.
#[derive(Debug, Clone, PartialEq)]
pub struct AdObject {
    pub id: String,
    /// "campaign", "adset", "creative" or "ad".
    pub kind: &'static str,
    /// What was sent when it was made.
    pub form: HashMap<String, String>,
    /// ACTIVE, PAUSED or ARCHIVED.
    pub status: String,
    pub deleted: bool,
    /// The campaign of an ad set, the ad set of an ad.
    pub parent: Option<String>,
}

pub(super) struct AdsState {
    /// Whether the login dialog was asked for `ads_management` (until then every ads call is refused as Meta does).
    pub granted: bool,
    /// `(id, name, currency, account_status)`.
    pub accounts: Vec<(String, String, String, u32)>,
    pub objects: Vec<AdObject>,
    /// Profile-visit ads are "in limited availability": when set, an ad set that optimizes for them is refused.
    pub no_profile_visit: bool,
    pub reviews: HashMap<String, Review>,
    /// Reads of an ad before its review is over (`None`: it stays in review until a test says otherwise).
    pub approve_after: Option<usize>,
    pub reads: HashMap<String, usize>,
    /// `(spend, reach, profile visits)` of an ad, instead of the usual ones.
    pub numbers: HashMap<String, (f64, u64, u64)>,
}

impl Default for AdsState {
    fn default() -> Self {
        Self {
            granted: false,
            accounts: vec![
                ("act_1111".into(), "Clipkit India".into(), "INR".into(), 1),
                ("act_2222".into(), "Old US account".into(), "USD".into(), 2),
            ],
            objects: Vec::new(),
            no_profile_visit: false,
            reviews: HashMap::new(),
            approve_after: None,
            reads: HashMap::new(),
            numbers: HashMap::new(),
        }
    }
}

const OBJECTIVES: [&str; 6] = ["OUTCOME_APP_PROMOTION", "OUTCOME_AWARENESS", "OUTCOME_ENGAGEMENT", "OUTCOME_LEADS", "OUTCOME_SALES", "OUTCOME_TRAFFIC"];

fn refuse(message: &str, user_message: Option<&str>) -> Reply {
    let mut error = json!({"message": message, "type": "OAuthException", "code": 100});
    if let Some(user) = user_message {
        error["error_user_msg"] = json!(user);
    }
    Reply::Json(400, json!({ "error": error }))
}

fn kind_of(id: &str) -> Option<&'static str> {
    let digits = |rest: &str| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit());
    if id.strip_prefix("CAMP").is_some_and(digits) {
        Some("campaign")
    } else if id.strip_prefix("ADSET").is_some_and(digits) {
        Some("adset")
    } else if id.strip_prefix("ADCREATIVE").is_some_and(digits) {
        Some("creative")
    } else if id.strip_prefix("AD").is_some_and(digits) {
        Some("ad")
    } else {
        None
    }
}

fn find<'a>(ads: &'a AdsState, id: &str) -> Option<&'a AdObject> {
    ads.objects.iter().find(|object| object.id == id)
}

/// What Meta calls the ad's status taking its ad set, campaign and review into account.
fn effective_status(ads: &AdsState, ad: &AdObject) -> String {
    let adset = ad.parent.as_deref().and_then(|id| find(ads, id));
    let campaign = adset.and_then(|adset| adset.parent.as_deref()).and_then(|id| find(ads, id));
    let gone = |object: Option<&AdObject>, word: &str| object.is_some_and(|object| object.deleted || object.status == word);
    if ad.deleted || adset.is_some_and(|a| a.deleted) || campaign.is_some_and(|c| c.deleted) {
        return "DELETED".into();
    }
    if ad.status == "ARCHIVED" || gone(adset, "ARCHIVED") || gone(campaign, "ARCHIVED") {
        return "ARCHIVED".into();
    }
    if ad.status == "PAUSED" {
        return "PAUSED".into();
    }
    if gone(adset, "PAUSED") {
        return "ADSET_PAUSED".into();
    }
    if gone(campaign, "PAUSED") {
        return "CAMPAIGN_PAUSED".into();
    }
    match ads.reviews.get(&ad.id).unwrap_or(&Review::Pending) {
        Review::Pending => "PENDING_REVIEW".into(),
        Review::Approved => "ACTIVE".into(),
        Review::Disapproved(_) => "DISAPPROVED".into(),
    }
}

fn valid_targeting(text: &str) -> Result<(), String> {
    let targeting: Value = serde_json::from_str(text).map_err(|_| "targeting is not JSON".to_string())?;
    let countries = targeting["geo_locations"]["countries"].as_array().filter(|list| !list.is_empty()).ok_or("targeting needs geo_locations.countries")?;
    if countries.iter().any(|country| country.as_str().map_or(true, |code| code.len() != 2)) {
        return Err("a country must be a two-letter code".into());
    }
    let (min, max) = (targeting["age_min"].as_u64().unwrap_or(0), targeting["age_max"].as_u64().unwrap_or(0));
    if !(13..=65).contains(&min) || !(13..=65).contains(&max) || min > max {
        return Err("targeting age range is not valid".into());
    }
    if targeting["publisher_platforms"] != json!(["instagram"]) {
        return Err("this boost is for Instagram placements only".into());
    }
    if targeting["targeting_automation"]["advantage_audience"].is_null() {
        return Err("targeting_automation.advantage_audience is needed".into());
    }
    Ok(())
}

pub(super) fn route(state: &mut State, call: &Call, tail: &str) -> Option<Reply> {
    let parts: Vec<&str> = tail.split('/').collect();
    let first = parts[0];
    let method = call.method.as_str();
    let is_ads = tail == "me/adaccounts" || first.starts_with("act_") || kind_of(first).is_some();
    if !is_ads {
        return None;
    }
    if !state.ads.granted {
        return Some(Reply::Json(403, json!({"error": {"message": "(#200) Requires ads_management permission to manage the object", "type": "OAuthException", "code": 200}})));
    }
    let ads = &mut state.ads;
    let account_json = |(id, name, currency, status): &(String, String, String, u32)| json!({"id": id, "account_id": id.trim_start_matches("act_"), "name": name, "currency": currency, "account_status": status});
    if tail == "me/adaccounts" && method == "GET" {
        return Some(Reply::Json(200, json!({"data": ads.accounts.iter().map(account_json).collect::<Vec<_>>()})));
    }
    if first.starts_with("act_") {
        let Some(account) = ads.accounts.iter().find(|account| account.0 == first).cloned() else {
            return Some(refuse("(#100) Unsupported get request. Object with ID does not exist", None));
        };
        return Some(match (method, parts.get(1).copied()) {
            ("GET", None) => Reply::Json(200, account_json(&account)),
            ("POST", Some(edge)) => {
                if account.3 != 1 {
                    return Some(refuse("(#100) This ad account is disabled", Some("This ad account is disabled.")));
                }
                make(ads, call, edge)
            }
            _ => Reply::Json(404, json!({"error": {"message": "Unsupported request", "code": 100}})),
        });
    }
    // An object made earlier.
    let kind = kind_of(first)?;
    let at = ads.objects.iter().position(|object| object.id == first);
    let Some(at) = at else { return Some(refuse("(#100) Object does not exist", None)) };
    Some(match (method, parts.get(1).copied()) {
        ("POST", None) => {
            let status = call.form.get("status").cloned().unwrap_or_default();
            if !["ACTIVE", "PAUSED", "ARCHIVED", "DELETED"].contains(&status.as_str()) {
                return Some(refuse("(#100) Invalid status", None));
            }
            if ads.objects[at].deleted {
                return Some(refuse("(#100) Object is deleted", None));
            }
            if status == "DELETED" {
                ads.objects[at].deleted = true;
            } else {
                ads.objects[at].status = status;
            }
            Reply::Json(200, json!({"success": true}))
        }
        ("DELETE", None) => {
            ads.objects[at].deleted = true;
            Reply::Json(200, json!({"success": true}))
        }
        ("GET", None) if kind == "ad" => {
            let id = first.to_string();
            let reads = {
                let reads = ads.reads.entry(id.clone()).or_insert(0);
                *reads += 1;
                *reads
            };
            if let Some(after) = ads.approve_after {
                if reads > after && ads.reviews.get(&id).unwrap_or(&Review::Pending) == &Review::Pending {
                    ads.reviews.insert(id.clone(), Review::Approved);
                }
            }
            let ad = ads.objects[at].clone();
            let mut body = json!({"id": id, "effective_status": effective_status(ads, &ad), "configured_status": ad.status});
            if let Some(Review::Disapproved(reason)) = ads.reviews.get(&id) {
                body["ad_review_feedback"] = json!({"global": {"Instagram policy": reason}});
            }
            Reply::Json(200, body)
        }
        ("GET", None) => {
            let object = &ads.objects[at];
            Reply::Json(200, json!({"id": object.id, "status": object.status}))
        }
        ("GET", Some("insights")) if kind == "ad" => {
            let ad = ads.objects[at].clone();
            let status = effective_status(ads, &ad);
            if matches!(status.as_str(), "PENDING_REVIEW" | "DISAPPROVED") {
                return Some(Reply::Json(200, json!({"data": []})));
            }
            let (spend, reach, visits) = ads.numbers.get(&ad.id).copied().unwrap_or((42.5, 3100, 88));
            Reply::Json(
                200,
                json!({"data": [{
                    "spend": format!("{spend:.2}"), "reach": reach.to_string(), "impressions": (reach * 5 / 3).to_string(), "clicks": (visits + 40).to_string(),
                    "inline_link_clicks": (visits + 30).to_string(),
                    "actions": [{"action_type": "instagram_profile_visits", "value": visits.to_string()}, {"action_type": "post_engagement", "value": "210"}, {"action_type": "link_click", "value": (visits + 30).to_string()}],
                    "date_start": "2026-12-01", "date_stop": "2026-12-02"
                }]}),
            )
        }
        _ => Reply::Json(404, json!({"error": {"message": "Unsupported request", "code": 100}})),
    })
}

/// `POST /act_x/{campaigns|adsets|adcreatives|ads}`.
fn make(ads: &mut AdsState, call: &Call, edge: &str) -> Reply {
    let form = &call.form;
    let need = |name: &str| form.get(name).filter(|value| !value.is_empty()).cloned();
    let status = form.get("status").cloned().unwrap_or_else(|| "ACTIVE".into());
    if need("name").is_none() {
        return refuse("(#100) The parameter name is required", None);
    }
    if edge != "adcreatives" && !["ACTIVE", "PAUSED"].contains(&status.as_str()) {
        return refuse("(#100) status can only be ACTIVE or PAUSED when creating", None);
    }
    let (kind, prefix, parent): (&'static str, &str, Option<String>) = match edge {
        "campaigns" => {
            if !need("objective").is_some_and(|objective| OBJECTIVES.contains(&objective.as_str())) {
                return refuse("(#100) Invalid parameter: objective must be one of the ODAX outcomes", None);
            }
            if form.get("special_ad_categories").is_none() {
                return refuse("(#100) The parameter special_ad_categories is required", None);
            }
            ("campaign", "CAMP", None)
        }
        "adsets" => {
            let Some(campaign) = need("campaign_id").and_then(|id| find(ads, &id).filter(|object| object.kind == "campaign" && !object.deleted).cloned()) else {
                return refuse("(#100) campaign_id is not a campaign of this account", None);
            };
            let (Some(goal), Some(_)) = (need("optimization_goal"), need("billing_event")) else { return refuse("(#100) optimization_goal and billing_event are required", None) };
            let lifetime = need("lifetime_budget").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
            let daily = need("daily_budget").and_then(|value| value.parse::<u64>().ok()).unwrap_or(0);
            if lifetime == 0 && daily == 0 {
                return refuse("(#100) Either daily_budget or lifetime_budget must be greater than 0", None);
            }
            if lifetime > 0 && need("end_time").is_none() {
                return refuse("(#100) end_time is required when lifetime_budget is specified", None);
            }
            if let Err(why) = valid_targeting(&need("targeting").unwrap_or_default()) {
                return refuse(&format!("(#100) {why}"), None);
            }
            let objective = campaign.form.get("objective").map(String::as_str).unwrap_or("");
            let profile = matches!(goal.as_str(), "PROFILE_VISIT" | "PROFILE_AND_PAGE_ENGAGEMENT");
            if profile {
                let expected = if goal == "PROFILE_VISIT" { "OUTCOME_TRAFFIC" } else { "OUTCOME_ENGAGEMENT" };
                if objective != expected || need("destination_type").as_deref() != Some("INSTAGRAM_PROFILE") || form.get("billing_event").map(String::as_str) != Some("IMPRESSIONS") {
                    return refuse("(#100) The destination type, optimization goal and campaign objective do not fit together", None);
                }
                if !need("promoted_object").is_some_and(|text| serde_json::from_str::<Value>(&text).is_ok_and(|value| value["page_id"].is_string())) {
                    return refuse("(#100) promoted_object with the page_id is required", None);
                }
                if ads.no_profile_visit && goal == "PROFILE_VISIT" {
                    return Reply::Json(
                        400,
                        json!({"error": {"message": "(#100) Invalid parameter", "type": "OAuthException", "code": 100, "error_subcode": 2490408, "error_user_title": "Profile visit ads are not available", "error_user_msg": "Profile visit ads are not available for this ad account yet."}}),
                    );
                }
            } else if goal != "POST_ENGAGEMENT" || objective != "OUTCOME_ENGAGEMENT" {
                return refuse("(#100) That optimization goal does not fit the campaign's objective", None);
            }
            ("adset", "ADSET", Some(campaign.id))
        }
        "adcreatives" => {
            if need("object_id").is_none() || need("instagram_user_id").is_none() || need("source_instagram_media_id").is_none() {
                return refuse("(#100) object_id, instagram_user_id and source_instagram_media_id are required", None);
            }
            ("creative", "ADCREATIVE", None)
        }
        "ads" => {
            let Some(adset) = need("adset_id").and_then(|id| find(ads, &id).filter(|object| object.kind == "adset" && !object.deleted).cloned()) else {
                return refuse("(#100) adset_id is not an ad set of this account", None);
            };
            let creative = need("creative").and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|value| value["creative_id"].as_str().map(str::to_string));
            if !creative.is_some_and(|id| find(ads, &id).is_some_and(|object| object.kind == "creative" && !object.deleted)) {
                return refuse("(#100) creative must name a creative_id of this account", None);
            }
            ("ad", "AD", Some(adset.id))
        }
        _ => return Reply::Json(404, json!({"error": {"message": "Unsupported request", "code": 100}})),
    };
    let n = ads.objects.iter().filter(|object| object.kind == kind).count() + 1;
    let id = format!("{prefix}{n}");
    ads.objects.push(AdObject { id: id.clone(), kind, form: form.clone(), status, deleted: false, parent });
    Reply::Json(200, json!({ "id": id }))
}

impl FakeMeta {
    /// Whether the login dialog was asked for the ads permissions (what makes the ads calls work).
    pub fn ads_granted(&self) -> bool {
        self.lock().ads.granted
    }

    /// Gives or takes away the ads permissions without a login (to test a login that ran out).
    pub fn set_ads_granted(&self, granted: bool) {
        self.lock().ads.granted = granted;
    }

    pub fn set_ad_account_status(&self, id: &str, status: u32) {
        if let Some(account) = self.lock().ads.accounts.iter_mut().find(|account| account.0 == id) {
            account.3 = status;
        }
    }

    pub fn set_ad_account_currency(&self, id: &str, currency: &str) {
        if let Some(account) = self.lock().ads.accounts.iter_mut().find(|account| account.0 == id) {
            account.2 = currency.to_string();
        }
    }

    /// Profile-visit ads are refused (as for an ad account without the limited access).
    pub fn refuse_profile_visit(&self) {
        self.lock().ads.no_profile_visit = true;
    }

    /// Meta's review ends after this many reads of an ad (the ad is then approved), so the practice mode goes from "in review" to "running".
    pub fn approve_ads_after(&self, reads: usize) {
        self.lock().ads.approve_after = Some(reads);
    }

    pub fn review_ad(&self, ad: &str, review: Review) {
        self.lock().ads.reviews.insert(ad.to_string(), review);
    }

    /// What an ad's results say, instead of the usual ones.
    pub fn set_ad_numbers(&self, ad: &str, spend: f64, reach: u64, profile_visits: u64) {
        self.lock().ads.numbers.insert(ad.to_string(), (spend, reach, profile_visits));
    }

    /// Everything made so far of one kind (`campaign`, `adset`, `creative`, `ad`), oldest first, deleted ones included.
    pub fn ad_objects(&self, kind: &str) -> Vec<AdObject> {
        self.lock().ads.objects.iter().filter(|object| object.kind == kind).cloned().collect()
    }

    /// One object by id.
    pub fn ad_object(&self, id: &str) -> Option<AdObject> {
        self.lock().ads.objects.iter().find(|object| object.id == id).cloned()
    }

    /// Whether anything made could be spending money: not deleted, and its own status and its parents' are all ACTIVE and its review passed.
    pub fn ad_delivering(&self) -> bool {
        let state = self.lock();
        state.ads.objects.iter().filter(|object| object.kind == "ad" && !object.deleted).any(|ad| effective_status(&state.ads, ad) == "ACTIVE")
    }
}
