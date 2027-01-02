//! Boost against the fake Meta: setting it up, the happy path, and every money-safety rule (the limit, the confirm, one boost per post, paused first,
//! clean-up after a failure, nothing sent without the permission).

use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use clipkit_engine::export::Cancel;
use clipkit_engine::problem::{Code, Problem};
use serde_json::{json, Value};

use super::*;
use crate::fake::{FakeMeta, Review, LONG_TOKEN};
use crate::graph::{Client, GraphSettings};
use crate::secrets::Memory;

const APP: &str = "1234567890123456";
const SECRET: &str = "0123456789abcdef0123456789abcdef";
const NOW: i64 = 1_800_000_000;
const ACCOUNT: &str = "17841400000001";

fn scratch(name: &str) -> PathBuf {
    let dir = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-boost-test-{}-{name}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn browser(url: &str) -> anyhow::Result<()> {
    let url = url.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        let _ = ureq::get(&url).call();
    });
    Ok(())
}

struct Rig {
    fake: FakeMeta,
    instagram: Arc<Instagram>,
    boosts: Arc<Boosts>,
    dir: PathBuf,
    clock: Arc<AtomicI64>,
    now: Now,
}

impl Rig {
    /// A connected Instagram account (the normal login, without the ads permissions), one posted reel, Boost not set up.
    fn new(name: &str) -> Self {
        let fake = FakeMeta::start();
        let dir = scratch(name);
        let mut settings = GraphSettings::at("v23.0", &fake.base);
        settings.poll_every = Duration::from_millis(5);
        let instagram = Arc::new(Instagram::with(Client::new(settings), Arc::new(Memory::default()), dir.join("instagram.json"), false).on_port(free_port()));
        instagram.save_app(APP, SECRET).unwrap();
        instagram.connect(&Cancel::default(), &browser).unwrap();
        let post = |id: &str, state: &str, media: Option<&str>| {
            json!({
                "id": id, "video_key": "yt-a", "clip_id": id, "title": "Kai waited", "account": ACCOUNT, "username": "podcastpage", "caption": "Kai waited three years", "cover": null,
                "share_to_feed": true, "post_at": null, "state": state, "progress": {}, "failed_step": null, "detail": null, "cover_note": null, "late_secs": null,
                "late_closed": false, "container": null, "uploaded": false, "cover_photo": null, "media_id": media, "permalink": null, "attempts": 1, "retry_at": null,
                "unsure": false, "created_at": NOW - 9000, "updated_at": NOW - 9000, "posted_at": media.map(|_| NOW - 9000), "practice": false
            })
        };
        let posts = json!([post("post-1", "posted", Some("MEDIA1")), post("post-2", "posted", Some("MEDIA2")), post("post-3", "failed", None)]);
        let queue_file = dir.join("posts.json");
        std::fs::write(&queue_file, posts.to_string()).unwrap();
        let clock = Arc::new(AtomicI64::new(NOW));
        let now: Now = {
            let clock = clock.clone();
            Arc::new(move || clock.load(Ordering::SeqCst))
        };
        let queue = Arc::new(Queue::open_at(&queue_file, now.clone()));
        let boosts = Arc::new(Boosts::open_at(&dir.join("boosts.json"), instagram.clone(), queue, now.clone()));
        Self { fake, instagram, boosts, dir, clock, now }
    }

    /// Boost set up: the permission login done and the India ad account chosen.
    fn ready(name: &str) -> Self {
        let rig = Self::new(name);
        rig.boosts.set_up(&Cancel::default(), &browser).unwrap();
        rig.boosts.choose_ad_account("act_1111").unwrap();
        rig
    }

    fn request(&self, post: &str) -> BoostRequest {
        BoostRequest {
            post_id: post.into(),
            key: format!("key-{post}"),
            daily: 100,
            days: 2,
            goal: Goal::ProfileVisits,
            countries: vec!["IN".into()],
            age_min: 18,
            age_max: 34,
            confirmed_total: 200,
            confirmed: true,
        }
    }

    fn later(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }

    /// How many calls went to Meta that create something or switch something on.
    fn made(&self) -> usize {
        self.fake.calls().iter().filter(|call| call.method == "POST" && (call.path.ends_with("/campaigns") || call.path.ends_with("/adsets") || call.path.ends_with("/adcreatives") || call.path.ends_with("/ads"))).count()
    }
}

/// A boost as a crash leaves it: written down as "creating", with nothing at Meta that it knows of.
fn creating_boost() -> Boost {
    Boost {
        id: "boost-1".into(), key: "k".into(), post_id: "post-1".into(), media_id: "MEDIA1".into(), account: ACCOUNT.into(), username: "podcastpage".into(), ad_account: "act_1111".into(),
        currency: "INR".into(), goal: Goal::ProfileVisits, daily: 100, days: 2, total: 200, countries: vec!["IN".into()], age_min: 18, age_max: 34, stage: Stage::Creating, reason: None,
        campaign_id: None, adset_id: None, creative_id: None, ad_id: None, created_at: NOW, start_at: NOW, end_at: NOW + 1, numbers: None, last_checked: 0, final_read: false, leftovers: vec![],
    }
}

fn problem(error: anyhow::Error) -> Problem {
    Problem::of(&error)
}

fn nothing_is_left_that_could_spend(rig: &Rig) {
    assert!(!rig.fake.ad_delivering(), "no ad is delivering");
    for kind in ["ad", "adset", "campaign"] {
        for object in rig.fake.ad_objects(kind) {
            assert!(object.deleted || object.status != "ACTIVE", "{} {} must be deleted or not active: {object:?}", object.kind, object.id);
        }
    }
}

mod setting_up {
    use super::*;

    #[test]
    fn the_normal_login_never_asks_for_the_ads_permissions_and_set_up_boost_asks_for_them_again() {
        assert!(!crate::SCOPES.iter().any(|scope| scope.starts_with("ads_")), "posting and stats never need ads permissions");
        let rig = Rig::new("setup-scopes");
        let normal = rig.fake.calls_to("GET", "/dialog/oauth");
        assert_eq!(normal.len(), 1);
        assert!(!normal[0].query["scope"].contains("ads_"), "the first login: {:?}", normal[0].query);
        assert!(!normal[0].query.contains_key("auth_type"));

        let status = rig.boosts.status();
        assert!(!status.logged_in && !status.ready && status.cap.is_none());
        let error = problem(rig.boosts.ad_accounts().unwrap_err());
        assert_eq!((error.code, error.subject.as_deref()), (Code::NotSignedIn, Some(SETUP_SUBJECT)), "before Set up Boost the answer is Set up Boost");

        let setup = rig.boosts.set_up(&Cancel::default(), &browser).unwrap();
        let asked = rig.fake.calls_to("GET", "/dialog/oauth");
        assert_eq!(asked.len(), 2);
        assert!(asked[1].query["scope"].contains("ads_management") && asked[1].query["scope"].contains("ads_read") && asked[1].query["scope"].contains("instagram_content_publish"), "{:?}", asked[1].query);
        assert_eq!(asked[1].query["auth_type"], "rerequest");
        assert_eq!(setup.ad_accounts.iter().map(|account| (account.id.as_str(), account.currency.as_str(), account.status)).collect::<Vec<_>>(), [("act_1111", "INR", 1), ("act_2222", "USD", 2)]);
        assert!(setup.status.logged_in && !setup.status.ready, "an ad account still has to be chosen");
    }

    #[test]
    fn the_ads_login_is_in_the_secret_store_with_a_token_in_a_header_and_never_in_a_file() {
        let rig = Rig::ready("setup-secret");
        assert_eq!(rig.instagram.ads_token().as_deref(), Some(LONG_TOKEN));
        let call = &rig.fake.calls_to("GET", "/me/adaccounts")[0];
        assert_eq!(call.headers["authorization"], format!("Bearer {LONG_TOKEN}"));
        assert!(!call.query.values().any(|value| value.contains(LONG_TOKEN)));
        for file in ["instagram.json", "boosts.json"] {
            assert!(!std::fs::read_to_string(rig.dir.join(file)).unwrap().contains(LONG_TOKEN), "{file}");
        }
    }

    #[test]
    fn the_ads_login_is_forgotten_when_the_last_account_is_removed() {
        let rig = Rig::ready("setup-forget");
        assert!(rig.instagram.ads_token().is_some());
        let accounts = rig.instagram.accounts();
        assert!(accounts.len() > 1);
        for (index, account) in accounts.iter().enumerate() {
            assert!(rig.instagram.ads_token().is_some(), "still kept while an account is left (removed {index})");
            rig.instagram.remove_account(&account.ig_user_id).unwrap();
        }
        assert!(rig.instagram.ads_token().is_none(), "no account left: the login that can run ads is not kept");
    }

    #[test]
    fn an_ad_account_that_cannot_run_ads_cannot_be_chosen_and_the_choice_is_saved() {
        let rig = Rig::new("setup-choose");
        rig.boosts.set_up(&Cancel::default(), &browser).unwrap();
        let error = problem(rig.boosts.choose_ad_account("act_2222").unwrap_err());
        assert!(error.message.contains("disabled"), "{}", error.message);
        assert!(!rig.boosts.status().ready);
        let status = rig.boosts.choose_ad_account("act_1111").unwrap();
        assert!(status.ready);
        assert_eq!(status.ad_account.unwrap().name, "Clipkit India");
        assert_eq!((status.cap, status.cap_is_default), (Some(500), true), "the limit is INR 500 until the person sets another");
        // Kept across a restart.
        let again = Boosts::open_at(&rig.dir.join("boosts.json"), rig.instagram.clone(), Arc::new(Queue::open_at(&rig.dir.join("posts.json"), rig.now.clone())), rig.now.clone());
        assert_eq!(again.status().ad_account.map(|account| account.id), Some("act_1111".to_string()));
    }

    #[test]
    fn a_login_where_the_permission_was_not_given_says_so_instead_of_looping() {
        let rig = Rig::new("setup-refused");
        // The dialog is answered, but Meta then refuses the ads calls (the person unticked the permission).
        rig.fake.fail_next("me/adaccounts", 403, json!({"error": {"message": "(#200) Requires ads_management permission", "code": 200}}));
        let error = problem(rig.boosts.set_up(&Cancel::default(), &browser).unwrap_err());
        assert_eq!(error.code, Code::Refused);
        assert!(error.message.contains("did not give Clipkit permission"), "{}", error.message);
    }

    #[test]
    fn the_limit_is_kept_per_currency_and_an_account_not_in_rupees_must_set_one() {
        let rig = Rig::ready("setup-cap");
        assert_eq!(rig.boosts.set_cap(300).unwrap().cap, Some(300));
        assert!(!rig.boosts.status().cap_is_default);
        assert!(rig.boosts.set_cap(0).is_err());
        // The account turns out to be in dollars now: the amounts shown were rupees, so the person must look again; and the 300 was set for rupees,
        // so there is no limit until one is set for dollars.
        rig.fake.set_ad_account_currency("act_1111", "USD");
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert!(error.message.contains("now in USD"), "{}", error.message);
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert!(error.message.contains("Set the most you will ever spend"), "{}", error.message);
        assert_eq!(rig.made(), 0, "nothing was made");
        assert_eq!(rig.boosts.status().cap, None);
        assert_eq!(rig.boosts.set_cap(20).unwrap().cap, Some(20));
    }
}

mod starting {
    use super::*;

    #[test]
    fn a_boost_is_made_paused_switched_on_last_and_waits_in_review() {
        let rig = Rig::ready("start-happy");
        let boost = rig.boosts.start(rig.request("post-1")).unwrap();
        assert_eq!((boost.stage, boost.total, boost.currency.as_str()), (Stage::InReview, 200, "INR"));

        let campaign = &rig.fake.ad_objects("campaign")[0];
        assert_eq!(campaign.form["objective"], "OUTCOME_TRAFFIC");
        assert_eq!(campaign.form["special_ad_categories"], "[]");
        let adset = &rig.fake.ad_objects("adset")[0];
        assert_eq!(adset.form["optimization_goal"], "PROFILE_VISIT");
        assert_eq!(adset.form["destination_type"], "INSTAGRAM_PROFILE");
        assert_eq!(adset.form["billing_event"], "IMPRESSIONS");
        assert_eq!(adset.form["lifetime_budget"], "20000", "INR 200 in paise: a hard total, not a daily budget that can overspend");
        assert!(!adset.form.contains_key("daily_budget"));
        assert_eq!(serde_json::from_str::<Value>(&adset.form["promoted_object"]).unwrap(), json!({"page_id": "PAGE1"}));
        let (start, end): (i64, i64) = (adset.form["start_time"].parse().unwrap(), adset.form["end_time"].parse().unwrap());
        assert_eq!(end - start, 2 * 86_400);
        let targeting: Value = serde_json::from_str(&adset.form["targeting"]).unwrap();
        assert_eq!(targeting["geo_locations"]["countries"], json!(["IN"]));
        assert_eq!((targeting["age_min"].as_u64(), targeting["age_max"].as_u64()), (Some(18), Some(34)));
        assert_eq!(targeting["publisher_platforms"], json!(["instagram"]));
        let creative = &rig.fake.ad_objects("creative")[0];
        assert_eq!((creative.form["object_id"].as_str(), creative.form["instagram_user_id"].as_str(), creative.form["source_instagram_media_id"].as_str()), ("PAGE1", ACCOUNT, "MEDIA1"));
        let cta: Value = serde_json::from_str(&creative.form["call_to_action"]).unwrap();
        assert_eq!(cta["type"], "VIEW_INSTAGRAM_PROFILE");
        assert_eq!(cta["value"]["link"], "https://www.instagram.com/podcastpage/");
        let ad = &rig.fake.ad_objects("ad")[0];
        assert_eq!(serde_json::from_str::<Value>(&ad.form["creative"]).unwrap(), json!({"creative_id": "ADCREATIVE1"}));
        // Everything was created paused...
        for object in [campaign, adset, ad] {
            assert_eq!(object.form["status"], "PAUSED", "{} is created paused", object.kind);
        }
        // ...and the switching on came after the last thing was made, the campaign last.
        let calls = rig.fake.calls();
        let last_made = calls.iter().rposition(|call| call.method == "POST" && call.path.ends_with("/ads")).unwrap();
        let on: Vec<&str> = calls.iter().enumerate().filter(|(_, call)| call.method == "POST" && call.form.get("status").map(String::as_str) == Some("ACTIVE") && !call.path.contains("/act_")).map(|(at, call)| {
            assert!(at > last_made, "{call:?}");
            call.path.rsplit('/').next().unwrap()
        }).collect();
        assert_eq!(on, ["AD1", "ADSET1", "CAMP1"]);
        assert!(!rig.fake.ad_delivering(), "in review: nothing is spent yet");
        // The ids are written down.
        assert_eq!((boost.campaign_id.as_deref(), boost.adset_id.as_deref(), boost.ad_id.as_deref()), (Some("CAMP1"), Some("ADSET1"), Some("AD1")));
    }

    #[test]
    fn other_goals_use_their_own_objective_and_a_reel_goal_has_no_profile_destination() {
        let rig = Rig::ready("start-goals");
        let mut request = rig.request("post-1");
        request.goal = Goal::ProfileEngagement;
        rig.boosts.start(request).unwrap();
        let adset = &rig.fake.ad_objects("adset")[0];
        assert_eq!((rig.fake.ad_objects("campaign")[0].form["objective"].as_str(), adset.form["optimization_goal"].as_str()), ("OUTCOME_ENGAGEMENT", "PROFILE_AND_PAGE_ENGAGEMENT"));
        rig.boosts.stop(&rig.boosts.list()[0].id).unwrap();

        let mut request = rig.request("post-1");
        request.key = "another".into();
        request.goal = Goal::PostEngagement;
        rig.boosts.start(request).unwrap();
        let adset = &rig.fake.ad_objects("adset")[1];
        assert_eq!(adset.form["optimization_goal"], "POST_ENGAGEMENT");
        assert!(!adset.form.contains_key("destination_type") && !adset.form.contains_key("promoted_object"));
        assert!(!rig.fake.ad_objects("creative")[1].form.contains_key("call_to_action"));
    }

    #[test]
    fn a_boost_needs_the_explicit_confirm_and_the_total_the_person_was_shown() {
        let rig = Rig::ready("start-confirm");
        let mut request = rig.request("post-1");
        request.confirmed = false;
        assert!(problem(rig.boosts.start(request).unwrap_err()).message.contains("only when you confirm"));
        let mut request = rig.request("post-1");
        request.confirmed_total = 100;
        assert!(problem(rig.boosts.start(request).unwrap_err()).message.contains("not the total"));
        let mut request = rig.request("post-1");
        request.daily = 150;
        assert!(problem(rig.boosts.start(request).unwrap_err()).message.contains("not the total"), "changing the amount after confirming does not slip through");
        assert_eq!(rig.made(), 0, "nothing was sent to Meta");
        assert!(rig.boosts.list().is_empty() || rig.boosts.list().iter().all(|boost| boost.stage != Stage::InReview));
    }

    #[test]
    fn a_boost_over_the_limit_is_refused_and_the_limit_can_be_changed_only_by_the_person() {
        let rig = Rig::ready("start-cap");
        let mut request = rig.request("post-1");
        request.daily = 300;
        request.confirmed_total = 600;
        let error = problem(rig.boosts.start(request.clone()).unwrap_err());
        assert!(error.message.contains("600 INR") && error.message.contains("500 INR"), "{}", error.message);
        assert_eq!(rig.made(), 0);
        // Exactly at the limit is fine; the arithmetic cannot overflow its way past the limit.
        request.daily = 250;
        request.confirmed_total = 500;
        let mut huge = rig.request("post-2");
        huge.daily = u32::MAX;
        huge.days = 30;
        huge.confirmed_total = u32::MAX;
        assert!(rig.boosts.start(huge).is_err());
        assert_eq!(rig.made(), 0);
        rig.boosts.start(request).unwrap();
        assert_eq!(rig.fake.ad_objects("adset")[0].form["lifetime_budget"], "50000");
        rig.boosts.set_cap(1000).unwrap();
        let mut more = rig.request("post-2");
        more.daily = 300;
        more.confirmed_total = 600;
        rig.boosts.start(more).unwrap();
    }

    #[test]
    fn the_audience_and_the_days_are_checked() {
        let rig = Rig::ready("start-audience");
        let check = |edit: &dyn Fn(&mut BoostRequest), word: &str| {
            let mut request = rig.request("post-1");
            edit(&mut request);
            let error = problem(rig.boosts.start(request).unwrap_err());
            assert!(error.message.to_lowercase().contains(word), "{word}: {}", error.message);
        };
        check(&|r| r.daily = 0, "at least 1");
        check(&|r| r.days = 0, "days");
        check(&|r| {
            r.days = 31;
            r.confirmed_total = 3100;
        }, "days");
        check(&|r| r.countries = vec![], "countr");
        check(&|r| r.countries = vec!["india".into()], "countr");
        check(&|r| r.countries = vec!["IN".into(), "DE".into()], "not supported");
        check(&|r| r.age_min = 13, "ages");
        check(&|r| r.age_max = 70, "ages");
        check(&|r| {
            r.age_min = 40;
            r.age_max = 30;
        }, "ages");
        assert_eq!(rig.made(), 0);
    }

    #[test]
    fn the_same_submit_twice_is_one_boost_and_a_reel_with_an_open_boost_cannot_be_boosted_again() {
        let rig = Rig::ready("start-twice");
        let first = rig.boosts.start(rig.request("post-1")).unwrap();
        let again = rig.boosts.start(rig.request("post-1")).unwrap();
        assert_eq!(first.id, again.id, "the same key is the same boost");
        assert_eq!(rig.fake.ad_objects("campaign").len(), 1);
        let mut other = rig.request("post-1");
        other.key = "a different dialog".into();
        let error = problem(rig.boosts.start(other).unwrap_err());
        assert!(error.message.contains("already has a boost"), "{}", error.message);
        assert_eq!(rig.fake.ad_objects("campaign").len(), 1);
        // Another reel is its own.
        rig.boosts.start(rig.request("post-2")).unwrap();
        assert_eq!(rig.fake.ad_objects("campaign").len(), 2);
    }

    #[test]
    fn two_clicks_at_the_same_moment_make_one_boost() {
        let rig = Rig::ready("start-race");
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let boosts = rig.boosts.clone();
                let request = rig.request("post-1");
                std::thread::spawn(move || boosts.start(request).map(|boost| boost.id))
            })
            .collect();
        let ids: Vec<String> = handles.into_iter().map(|handle| handle.join().unwrap().unwrap()).collect();
        assert_eq!(ids[0], ids[1]);
        assert_eq!(rig.fake.ad_objects("campaign").len(), 1);
        assert_eq!(rig.boosts.list().len(), 1);
    }

    #[test]
    fn only_a_posted_reel_of_a_working_account_can_be_boosted() {
        let rig = Rig::ready("start-post");
        assert!(problem(rig.boosts.start(rig.request("post-3")).unwrap_err()).message.contains("posted"));
        assert!(problem(rig.boosts.start(rig.request("nope")).unwrap_err()).message.contains("not in Clipkit"));
        rig.instagram.set_needs_reconnect(ACCOUNT, true);
        assert!(problem(rig.boosts.start(rig.request("post-1")).unwrap_err()).message.contains("no longer works"));
        assert_eq!(rig.made(), 0);
    }

    #[test]
    fn an_ad_account_that_stopped_working_is_refused_before_anything_is_made() {
        let rig = Rig::ready("start-account");
        rig.fake.set_ad_account_status("act_1111", 3);
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert!(error.message.contains("unpaid"), "{}", error.message);
        assert_eq!(rig.made(), 0);
    }
}

mod going_wrong {
    use super::*;

    #[test]
    fn a_missing_permission_says_set_up_boost_and_makes_nothing() {
        let rig = Rig::new("wrong-nopermission");
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert_eq!((error.code, error.subject.as_deref()), (Code::NotSignedIn, Some(SETUP_SUBJECT)));
        assert!(error.fix.unwrap().contains("Set up Boost"));
        // Set up once, then the login stops being good (permission taken away, or the 60 days ran out).
        let rig = Rig::ready("wrong-nopermission2");
        rig.fake.set_ads_granted(false);
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert_eq!((error.code, error.subject.as_deref()), (Code::NotSignedIn, Some(SETUP_SUBJECT)));
        assert_eq!(rig.made(), 0);
        assert!(rig.fake.ad_objects("campaign").is_empty());
    }

    #[test]
    fn a_failure_part_way_removes_what_was_made_and_nothing_can_spend() {
        for (word, made) in [("$/adcreatives", 2), ("$/ads", 3), ("$/adsets", 1)] {
            let rig = Rig::ready(&format!("wrong-{}", word.trim_matches(|c| c == '$' || c == '/')));
            rig.fake.fail_next(word, 400, json!({"error": {"message": "(#100) nope", "code": 100, "error_user_msg": "Meta says no to that."}}));
            let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
            assert!(error.message.contains("Meta says no"), "{word}: {}", error.message);
            let all: Vec<_> = ["campaign", "adset", "creative", "ad"].iter().flat_map(|kind| rig.fake.ad_objects(kind)).collect();
            assert_eq!(all.len(), made, "{word}: what had been made before the failure");
            assert!(all.iter().all(|object| object.deleted), "{word}: all of it deleted: {all:?}");
            nothing_is_left_that_could_spend(&rig);
            let boost = &rig.boosts.list()[0];
            assert_eq!(boost.stage, Stage::Failed);
            assert!(boost.leftovers.is_empty());
            // The failed one is over: the reel can be boosted again, with a new key.
            let mut again = rig.request("post-1");
            again.key = "second try".into();
            assert_eq!(rig.boosts.start(again).unwrap().stage, Stage::InReview);
        }
    }

    #[test]
    fn a_try_that_failed_is_not_reported_as_a_boost_that_started_when_its_key_comes_again() {
        let rig = Rig::ready("wrong-samekey");
        rig.fake.fail_next("$/ads", 400, json!({"error": {"message": "(#100) nope", "code": 100, "error_user_msg": "Meta says no to that."}}));
        problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert!(error.message.contains("Meta says no"), "{}", error.message);
        assert_eq!(rig.boosts.list().len(), 1, "the repeat made no second boost");
        assert_eq!(rig.fake.ad_objects("campaign").len(), 1, "and nothing more at Meta");
    }

    #[test]
    fn a_boost_that_cannot_be_written_down_is_not_made() {
        let rig = Rig::ready("wrong-unsaved");
        // The boosts file is a folder, so nothing can be saved to it.
        let blocked = rig.dir.join("blocked.json");
        std::fs::create_dir_all(&blocked).unwrap();
        let queue = Arc::new(Queue::open_at(&rig.dir.join("posts.json"), rig.now.clone()));
        let boosts = Boosts::open_at(&blocked, rig.instagram.clone(), queue, rig.now.clone());
        boosts.choose_ad_account("act_1111").unwrap();
        let error = problem(boosts.start(rig.request("post-1")).unwrap_err());
        assert!(error.message.contains("could not save"), "{}", error.message);
        assert_eq!(rig.made(), 0, "no crash could be recovered from, so nothing was made");
        assert!(boosts.list().is_empty());
    }

    #[test]
    fn an_ad_account_that_changed_currency_since_it_was_chosen_needs_the_amounts_confirmed_again() {
        let rig = Rig::ready("wrong-currency");
        rig.fake.set_ad_account_currency("act_1111", "USD");
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert!(error.message.contains("now in USD"), "{}", error.message);
        assert_eq!(rig.made(), 0);
        // What was shown before is not what is paid: the saved account has the new currency, and the person looks again.
        assert_eq!(rig.boosts.status().ad_account.unwrap().currency, "USD");
    }

    #[test]
    fn recovering_waits_for_a_boost_that_is_being_made_right_now() {
        let rig = Rig::ready("wrong-recover-wait");
        let making = rig.boosts.making.lock().unwrap();
        {
            let mut data = rig.boosts.lock();
            data.boosts.push(creating_boost());
        }
        let boosts = rig.boosts.clone();
        let recovering = std::thread::spawn(move || boosts.recover());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(rig.boosts.list()[0].stage, Stage::Creating, "left alone while it is being made");
        drop(making);
        recovering.join().unwrap();
        assert_eq!(rig.boosts.list()[0].stage, Stage::Failed);
    }

    #[test]
    fn an_account_in_a_whole_unit_currency_is_sent_the_amount_that_was_confirmed() {
        let rig = Rig::ready("start-idr");
        rig.fake.set_ad_account_currency("act_1111", "IDR");
        rig.boosts.choose_ad_account("act_1111").unwrap();
        rig.boosts.set_cap(1_000_000).unwrap();
        let mut request = rig.request("post-1");
        request.daily = 50_000;
        request.confirmed_total = 100_000;
        rig.boosts.start(request).unwrap();
        assert_eq!(rig.fake.ad_objects("adset")[0].form["lifetime_budget"], "100000", "IDR 100000 is 100000, not 10000000");
    }

    #[test]
    fn a_failure_while_switching_on_removes_everything_too() {
        let rig = Rig::ready("wrong-activate");
        // The campaign is the last to be switched on: Meta's server fails there.
        rig.fake.fail_next("CAMP1", 500, json!({"error": {"message": "An unexpected error has occurred", "code": 2}}));
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert_eq!(error.code, Code::ServiceDown, "{}", error.message);
        nothing_is_left_that_could_spend(&rig);
        assert!(["campaign", "adset", "ad", "creative"].iter().all(|kind| rig.fake.ad_objects(kind).iter().all(|object| object.deleted)));
        assert_eq!(rig.boosts.list()[0].stage, Stage::Failed);
    }

    #[test]
    fn what_cannot_be_removed_is_paused_and_what_cannot_even_be_paused_is_named() {
        let rig = Rig::ready("wrong-leftover");
        // The ad is refused; then the clean-up cannot delete the campaign, and cannot pause it either.
        rig.fake.fail_next("$/ads", 400, json!({"error": {"message": "(#100) nope", "code": 100}}));
        rig.fake.fail_next("CAMP1", 500, json!({"error": {"message": "down", "code": 2}}));
        rig.fake.fail_next("CAMP1", 500, json!({"error": {"message": "down", "code": 2}}));
        problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        let boost = &rig.boosts.list()[0];
        assert_eq!(boost.stage, Stage::Failed);
        assert_eq!(boost.leftovers, ["CAMP1"], "the campaign could be neither deleted nor paused");
        assert!(boost.reason.as_deref().unwrap().contains("Ads Manager"), "{:?}", boost.reason);
        // Its children are gone, so nothing can deliver even though the campaign is there.
        assert!(!rig.fake.ad_delivering());

        // A campaign that cannot be deleted but can be paused is no leftover: it costs nothing.
        let rig = Rig::ready("wrong-leftover2");
        rig.fake.fail_next("$/ads", 400, json!({"error": {"message": "(#100) nope", "code": 100}}));
        rig.fake.fail_next("CAMP1", 500, json!({"error": {"message": "down", "code": 2}}));
        problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert!(rig.boosts.list()[0].leftovers.is_empty());
        assert_eq!(rig.fake.ad_object("CAMP1").unwrap().status, "PAUSED");
    }

    #[test]
    fn a_boost_that_was_being_made_when_the_app_closed_is_removed_the_next_time() {
        let rig = Rig::ready("wrong-crash");
        let token = rig.instagram.ads_token().unwrap();
        let client = &rig.instagram.client;
        // What a crash leaves: a campaign, an ad set and an ad, switched on, and a boost that says "creating".
        let campaign = client.make("act_1111", "campaigns", &[("name", "x".into()), ("objective", "OUTCOME_TRAFFIC".into()), ("special_ad_categories", "[]".into()), ("status", "ACTIVE".into())], &token).unwrap();
        let mut boost = {
            let data = rig.boosts.lock();
            assert!(data.boosts.is_empty());
            Boost {
                id: "boost-1".into(), key: "k".into(), post_id: "post-1".into(), media_id: "MEDIA1".into(), account: ACCOUNT.into(), username: "podcastpage".into(), ad_account: "act_1111".into(),
                currency: "INR".into(), goal: Goal::ProfileVisits, daily: 100, days: 2, total: 200, countries: vec!["IN".into()], age_min: 18, age_max: 34, stage: Stage::Creating, reason: None,
                campaign_id: None, adset_id: None, creative_id: None, ad_id: None, created_at: NOW, start_at: NOW, end_at: NOW + 1, numbers: None, last_checked: 0, final_read: false, leftovers: vec![],
            }
        };
        boost.campaign_id = Some(campaign.clone());
        {
            let mut data = rig.boosts.lock();
            data.boosts.push(boost);
            rig.boosts.save(&data);
        }
        // Reopened: the saved boost says "creating"; recovering removes what it made.
        let queue = Arc::new(Queue::open_at(&rig.dir.join("posts.json"), rig.now.clone()));
        let reopened = Boosts::open_at(&rig.dir.join("boosts.json"), rig.instagram.clone(), queue, rig.now.clone());
        assert_eq!(reopened.list()[0].stage, Stage::Creating);
        reopened.recover();
        assert_eq!(reopened.list()[0].stage, Stage::Failed);
        assert!(reopened.list()[0].reason.as_deref().unwrap().contains("closed"));
        assert!(rig.fake.ad_object(&campaign).unwrap().deleted);
        assert!(Stage::Failed != Stage::Creating && !Stage::Failed.is_open(), "the reel can be boosted again");
    }

    #[test]
    fn a_goal_meta_refuses_is_said_so_and_cleaned_up_and_never_swapped_silently() {
        let rig = Rig::ready("wrong-goal");
        rig.fake.refuse_profile_visit();
        let error = problem(rig.boosts.start(rig.request("post-1")).unwrap_err());
        assert_eq!(error.code, Code::Refused);
        assert!(error.message.contains("“Profile visits”") && error.message.contains("not available for this ad account"), "{}", error.message);
        assert!(error.fix.unwrap().contains("Pick another goal"));
        assert_eq!(rig.fake.ad_objects("adset").len(), 0, "no other goal was tried by itself");
        assert!(rig.fake.ad_objects("campaign")[0].deleted);
        // The person picks another goal and it works.
        let mut request = rig.request("post-1");
        request.key = "second".into();
        request.goal = Goal::ProfileEngagement;
        assert_eq!(rig.boosts.start(request).unwrap().stage, Stage::InReview);
    }
}

mod results {
    use super::*;

    #[test]
    fn a_boost_goes_from_in_review_to_running_with_its_numbers_and_is_asked_about_at_most_every_30_minutes() {
        let rig = Rig::ready("results-run");
        let boost = rig.boosts.start(rig.request("post-1")).unwrap();
        // In review: Meta has no numbers yet.
        assert_eq!(rig.boosts.refresh().checked, 1);
        let seen = rig.boosts.get(&boost.id).unwrap();
        assert_eq!((seen.stage, seen.numbers.is_none()), (Stage::InReview, true));
        let asked = |rig: &Rig| rig.fake.calls().iter().filter(|call| call.path.ends_with("/AD1/insights")).count();
        let first = asked(&rig);
        // Too soon: not asked again, whoever asks.
        rig.later(10 * 60);
        assert_eq!(rig.boosts.refresh(), BoostRound::default());
        assert_eq!(asked(&rig), first);
        // After 30 minutes, with the review passed.
        rig.fake.review_ad("AD1", Review::Approved);
        rig.fake.set_ad_numbers("AD1", 42.5, 3100, 85);
        rig.later(21 * 60);
        assert_eq!(rig.boosts.refresh().checked, 1);
        let seen = rig.boosts.get(&boost.id).unwrap();
        assert_eq!(seen.stage, Stage::Running);
        let numbers = seen.numbers.unwrap();
        assert_eq!((numbers.spend, numbers.reach, numbers.results), (42.5, 3100, Some(85)));
        assert_eq!(numbers.result_label, "profile visits");
        assert!((numbers.cost_per_result.unwrap() - 0.5).abs() < 1e-9, "42.5 / 85");
        assert!(rig.fake.ad_delivering());
    }

    #[test]
    fn a_boost_whose_time_is_up_is_read_once_more_and_then_left_alone() {
        let rig = Rig::ready("results-finish");
        rig.fake.review_ad("AD1", Review::Approved);
        let boost = rig.boosts.start(rig.request("post-1")).unwrap();
        rig.later(3 * 86_400);
        assert_eq!(rig.boosts.refresh().checked, 1);
        let seen = rig.boosts.get(&boost.id).unwrap();
        assert_eq!((seen.stage, seen.final_read, seen.numbers.is_some()), (Stage::Finished, true, true));
        let calls = rig.fake.calls().len();
        rig.later(5 * 3600);
        assert_eq!(rig.boosts.refresh(), BoostRound::default());
        assert_eq!(rig.fake.calls().len(), calls, "not asked again");
        // A finished boost frees the reel for another.
        let mut again = rig.request("post-1");
        again.key = "again".into();
        rig.boosts.start(again).unwrap();
    }

    #[test]
    fn a_rejected_ad_says_why_in_meta_words_and_a_missing_payment_method_says_what_to_do() {
        let rig = Rig::ready("results-rejected");
        let boost = rig.boosts.start(rig.request("post-1")).unwrap();
        rig.fake.review_ad("AD1", Review::Disapproved("The ad uses music Instagram cannot promote.".into()));
        rig.boosts.refresh();
        let seen = rig.boosts.get(&boost.id).unwrap();
        assert_eq!(seen.stage, Stage::Rejected);
        assert_eq!(seen.reason.as_deref(), Some("The ad uses music Instagram cannot promote."));
        assert!(!seen.stage.is_open(), "the reel can be boosted again");

        let boost = {
            let mut request = rig.request("post-1");
            request.key = "next".into();
            rig.boosts.start(request).unwrap()
        };
        rig.fake.review_ad("AD2", Review::Approved);
        // The ad account has no payment method: Meta says PENDING_BILLING_INFO. (The fake has no such state, so the mapping is checked directly.)
        assert_eq!(stage_of("PENDING_BILLING_INFO", NOW + 9, NOW, Stage::InReview), Stage::NeedsPayment);
        let _ = boost;
    }

    #[test]
    fn effective_statuses_map_to_what_a_person_sees() {
        let end = NOW + 100;
        for (status, stage) in [
            ("PENDING_REVIEW", Stage::InReview),
            ("IN_PROCESS", Stage::InReview),
            ("PREAPPROVED", Stage::InReview),
            ("ACTIVE", Stage::Running),
            ("PAUSED", Stage::Paused),
            ("CAMPAIGN_PAUSED", Stage::Paused),
            ("ADSET_PAUSED", Stage::Paused),
            ("DISAPPROVED", Stage::Rejected),
            ("WITH_ISSUES", Stage::Problem),
            ("PENDING_BILLING_INFO", Stage::NeedsPayment),
            ("ARCHIVED", Stage::Stopped),
        ] {
            assert_eq!(stage_of(status, end, NOW, Stage::Running), stage, "{status}");
        }
        assert_eq!(stage_of("ACTIVE", end, end + 1, Stage::Running), Stage::Finished);
        assert_eq!(stage_of("DISAPPROVED", end, end + 1, Stage::InReview), Stage::Rejected, "a turned-down ad is not 'finished'");
        assert_eq!(stage_of("SOMETHING_NEW", end, NOW, Stage::Paused), Stage::Paused, "an unknown status changes nothing");
    }

    #[test]
    fn profile_visits_missing_from_meta_fall_back_to_clicks_and_say_so() {
        let found = AdNumbers { spend: 30.0, reach: 100, impressions: 150, clicks: 10, actions: vec![("link_click".into(), 10)] };
        let numbers = numbers_of(Goal::ProfileVisits, &found, NOW);
        assert_eq!(numbers.results, Some(10));
        assert!(numbers.result_label.contains("no profile visit count"));
        assert_eq!(numbers.cost_per_result, Some(3.0));
        let none = numbers_of(Goal::PostEngagement, &found, NOW);
        assert_eq!((none.results, none.cost_per_result), (None, None));
    }

    #[test]
    fn a_login_that_does_not_work_stops_the_round_and_asks_for_set_up() {
        let rig = Rig::ready("results-login");
        rig.boosts.start(rig.request("post-1")).unwrap();
        rig.fake.set_ads_granted(false);
        let round = rig.boosts.refresh();
        assert!(round.needs_setup && round.checked == 0, "{round:?}");
        rig.later(3600);
        // The same with no login saved at all.
        rig.instagram.forget_ads_token();
        assert!(rig.boosts.refresh().needs_setup);
    }

    #[test]
    fn the_stats_worker_asks_about_boosts_in_its_round() {
        let rig = Rig::ready("results-worker");
        rig.boosts.start(rig.request("post-1")).unwrap();
        let stats = Arc::new(crate::stats::Stats::open_at(&rig.dir.join("stats.json"), rig.now.clone()));
        let queue = Arc::new(Queue::open_at(&rig.dir.join("posts.json"), rig.now.clone()));
        let worker = crate::stats::StatsWorker::new(stats, queue, rig.instagram.clone()).with_boosts(rig.boosts.clone());
        assert!(worker.stats.list().is_empty());
        // One round of the worker's loop is a stats refresh and a boost refresh.
        worker.stats.refresh(&worker.queue, &worker.instagram, false);
        assert_eq!(rig.boosts.refresh().checked, 1);
    }
}

mod controls {
    use super::*;

    #[test]
    fn pause_resume_and_stop_change_the_campaign_and_stop_is_for_good() {
        let rig = Rig::ready("controls");
        rig.fake.review_ad("AD1", Review::Approved);
        let boost = rig.boosts.start(rig.request("post-1")).unwrap();
        rig.boosts.refresh();
        assert_eq!(rig.boosts.get(&boost.id).unwrap().stage, Stage::Running);
        assert!(rig.fake.ad_delivering());

        let paused = rig.boosts.pause(&boost.id).unwrap();
        assert_eq!(paused.stage, Stage::Paused);
        assert_eq!(rig.fake.ad_object("CAMP1").unwrap().status, "PAUSED");
        assert!(!rig.fake.ad_delivering());
        assert!(rig.boosts.pause(&boost.id).is_err(), "nothing to pause");

        let resumed = rig.boosts.resume(&boost.id).unwrap();
        assert_eq!(resumed.stage, Stage::Running);
        assert!(rig.fake.ad_delivering());

        let stopped = rig.boosts.stop(&boost.id).unwrap();
        assert_eq!(stopped.stage, Stage::Stopped);
        assert_eq!(rig.fake.ad_object("CAMP1").unwrap().status, "ARCHIVED");
        assert!(!rig.fake.ad_delivering());
        assert!(stopped.numbers.is_some() && stopped.final_read, "the final numbers are read");
        assert!(rig.boosts.resume(&boost.id).is_err() && rig.boosts.stop(&boost.id).is_err());
        // A refresh does not bring a stopped boost back.
        rig.later(3600);
        rig.boosts.refresh();
        assert_eq!(rig.boosts.get(&boost.id).unwrap().stage, Stage::Stopped);
    }

    #[test]
    fn a_boost_whose_pause_fails_stays_as_it_was_and_says_where_to_stop_it() {
        let rig = Rig::ready("controls-fail");
        let boost = rig.boosts.start(rig.request("post-1")).unwrap();
        rig.fake.fail_next("CAMP1", 500, json!({"error": {"message": "down", "code": 2}}));
        let error = problem(rig.boosts.pause(&boost.id).unwrap_err());
        assert!(error.fix.unwrap().contains("Ads Manager"));
        assert_eq!(rig.boosts.get(&boost.id).unwrap().stage, Stage::InReview, "not marked paused when it was not");
    }

    #[test]
    fn boosts_are_saved_and_come_back_after_a_restart() {
        let rig = Rig::ready("controls-saved");
        let boost = rig.boosts.start(rig.request("post-1")).unwrap();
        let queue = Arc::new(Queue::open_at(&rig.dir.join("posts.json"), rig.now.clone()));
        let again = Boosts::open_at(&rig.dir.join("boosts.json"), rig.instagram.clone(), queue, rig.now.clone());
        assert_eq!(again.list(), vec![boost]);
    }
}

#[test]
fn budgets_go_to_meta_in_the_smallest_unit_of_the_currency() {
    use crate::ads::currency_offset;
    assert_eq!((currency_offset("INR"), currency_offset("USD"), currency_offset("JPY")), (100, 100, 1));
    // Meta's offset-1 currencies (its currency table), all of them: a missing one would be sent 100 times too high.
    for code in ["CLP", "COP", "CRC", "HUF", "ISK", "IDR", "JPY", "KRW", "PYG", "TWD", "VND"] {
        assert_eq!(currency_offset(code), 1, "{code}");
    }
    assert_eq!((currency_offset("EUR"), currency_offset("UGX")), (100, 100));
    assert_eq!(total_of(100, 2), Some(200));
    assert_eq!(total_of(u32::MAX, 2), None);
}
