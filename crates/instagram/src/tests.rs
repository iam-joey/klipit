//! The behaviours that matter, run against the fake Meta (real HTTP on a local port): the login swap, listing the accounts, the cover upload, the
//! container, the upload, the status polling and publish, and the queue (post now, post at a time, the app closed and opened again, retry).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clipkit_engine::export::Cancel;
use serde_json::json;

use crate::fake::{page_token, FakeMeta, Trouble, LONG_TOKEN, SHORT_TOKEN};
use crate::graph::{Client, Cover, Failure, GraphSettings, Moved, Reel, Stage};
use crate::queue::{ExportIssue, Exported, Exporter, NewPost, Queue, State, Worker};
use crate::secrets::{Memory, APP_ID, APP_SECRET};
use crate::service::Instagram;

const APP: &str = "1234567890123456";
const SECRET: &str = "0123456789abcdef0123456789abcdef";

fn scratch(name: &str) -> PathBuf {
    let dir = clipkit_engine::testdir::removed(std::env::temp_dir().join(format!("clipkit-instagram-test-{}-{name}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn settings(fake: &FakeMeta) -> GraphSettings {
    let mut settings = GraphSettings::at("v23.0", &fake.base);
    settings.poll_every = Duration::from_millis(5);
    settings.poll_for = Duration::from_secs(3);
    settings.upload_retry_wait = Duration::from_millis(10);
    settings
}

fn client(fake: &FakeMeta) -> Client {
    Client::new(settings(fake))
}

fn video(dir: &Path) -> PathBuf {
    let file = dir.join("clip.mp4");
    std::fs::write(&file, vec![1u8; 5000]).unwrap();
    file
}

/// What the browser does: open the dialog, follow Facebook's redirect back to the localhost address.
fn browser(url: &str) -> anyhow::Result<()> {
    let url = url.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        let _ = ureq::get(&url).call();
    });
    Ok(())
}

fn instagram(fake: &FakeMeta, name: &str) -> Arc<Instagram> {
    Arc::new(Instagram::with(client(fake), Arc::new(Memory::default()), scratch(name).join("instagram.json"), false).on_port(free_port()))
}

fn connected(fake: &FakeMeta, name: &str) -> Arc<Instagram> {
    let instagram = instagram(fake, name);
    instagram.save_app(APP, SECRET).unwrap();
    instagram.connect(&Cancel::default(), &browser).unwrap();
    instagram
}

mod login {
    use super::*;

    #[test]
    fn the_login_dialog_asks_for_the_right_things_and_the_code_is_swapped_for_a_long_lived_login() {
        let fake = FakeMeta::start();
        let client = client(&fake);
        let url = client.login_url(APP, "http://localhost:47813/instagram/callback", "abc123", &crate::SCOPES);
        assert!(url.starts_with(&format!("{}/v23.0/dialog/oauth?", fake.base)), "{url}");
        assert!(url.contains("client_id=1234567890123456"));
        assert!(url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A47813%2Finstagram%2Fcallback"), "{url}");
        assert!(url.contains("state=abc123") && url.contains("response_type=code"));
        for scope in ["instagram_basic", "instagram_content_publish", "pages_show_list", "pages_read_engagement", "pages_manage_posts"] {
            assert!(url.contains(scope), "{scope} is asked for: {url}");
        }
        assert!(!url.contains(SECRET));
        let short = client.user_token_for_code(APP, SECRET, "http://localhost:47813/instagram/callback", "FAKECODE").unwrap();
        assert_eq!(short, SHORT_TOKEN);
        let long = client.long_lived_user_token(APP, SECRET, &short).unwrap();
        assert_eq!(long, LONG_TOKEN);
        let swap = &fake.calls_to("GET", "/oauth/access_token")[0];
        assert_eq!(swap.query["code"], "FAKECODE");
        assert_eq!(swap.query["redirect_uri"], "http://localhost:47813/instagram/callback");
        // A code that was used already is refused in plain words.
        assert!(client.user_token_for_code(APP, SECRET, "http://localhost:47813/instagram/callback", "OLD").is_err());
    }

    #[test]
    fn the_pages_with_an_instagram_account_are_listed_with_their_tokens_and_a_page_without_one_is_left_out() {
        let fake = FakeMeta::start();
        let pages = client(&fake).pages(LONG_TOKEN).unwrap();
        assert_eq!(pages.iter().map(|page| page.ig_username.as_str()).collect::<Vec<_>>(), ["podcastpage", "gamingpage"]);
        assert_eq!(pages[0].page_id, "PAGE1");
        assert_eq!(pages[0].page_token, page_token(1));
        assert!(pages[0].ig_picture.is_some() && pages[1].ig_picture.is_none());
        let call = &fake.calls_to("GET", "/me/accounts")[0];
        assert!(call.query["fields"].contains("instagram_business_account"));
        assert_eq!(call.headers["authorization"], format!("Bearer {LONG_TOKEN}"), "the token is in a header");
        assert!(!call.query.values().any(|value| value.contains(LONG_TOKEN)), "and never in the address");
    }

    #[test]
    fn connecting_walks_the_whole_login_and_keeps_the_tokens_in_the_secret_store_and_never_in_the_file() {
        let fake = FakeMeta::start();
        let instagram = instagram(&fake, "connect");
        // Nothing can be connected before the keys are saved.
        let error = instagram.connect(&Cancel::default(), &browser).unwrap_err();
        assert!(format!("{error:#}").contains("not saved yet"), "{error:#}");
        instagram.save_app(APP, SECRET).unwrap();
        let accounts = instagram.connect(&Cancel::default(), &browser).unwrap();
        assert_eq!(accounts.iter().map(|account| account.username.as_str()).collect::<Vec<_>>(), ["podcastpage", "gamingpage"]);
        let status = instagram.status();
        assert!(status.has_secret && status.app_id.as_deref() == Some(APP) && status.accounts.len() == 2);
        assert!(!serde_json::to_string(&status).unwrap().contains(SECRET), "the secret never goes to the window");
        assert_eq!(instagram.token("17841400000001").unwrap(), page_token(1));
        assert_eq!(instagram.token("17841400000002").unwrap(), page_token(2));
        let file = std::fs::read_to_string(scratch("connect").join("instagram.json")).unwrap_or_default();
        assert!(!file.contains("EAA") && !file.contains(SECRET), "no token or secret in a file: {file}");
        // Connecting again refreshes, never doubles.
        instagram.connect(&Cancel::default(), &browser).unwrap();
        assert_eq!(instagram.accounts().len(), 2);
        // Remove forgets the account and its token.
        assert!(instagram.remove_account("17841400000002").unwrap());
        assert_eq!(instagram.accounts().len(), 1);
        assert!(instagram.token("17841400000002").is_none());
    }

    #[test]
    fn the_keys_are_checked_before_they_are_saved_and_an_empty_secret_keeps_the_saved_one() {
        let fake = FakeMeta::start();
        let instagram = instagram(&fake, "keys");
        assert!(instagram.save_app("not a number", SECRET).is_err());
        assert!(instagram.save_app(APP, "").is_err(), "a first save needs a secret");
        assert!(instagram.save_app(APP, "short").is_err());
        instagram.save_app(APP, SECRET).unwrap();
        instagram.save_app("9999999999999999", "").unwrap();
        assert_eq!(instagram.secrets.get(APP_ID).unwrap(), "9999999999999999");
        assert_eq!(instagram.secrets.get(APP_SECRET).unwrap(), SECRET);
    }

    #[test]
    fn a_login_that_comes_back_with_the_wrong_state_is_ignored_and_a_refusal_is_said_in_plain_words() {
        let fake = FakeMeta::start();
        let instagram = instagram(&fake, "state");
        instagram.save_app(APP, SECRET).unwrap();
        let port = instagram.redirect_url();
        let stranger = move |_: &str| -> anyhow::Result<()> {
            let url = port.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                // Another page of the browser knocking with a code of its own, then Facebook saying no.
                let _ = ureq::get(&format!("{url}?code=EVIL&state=wrong")).call();
                let _ = ureq::get(&format!("{url}?error=access_denied&error_description=The+user+denied+the+request")).call();
            });
            Ok(())
        };
        let error = instagram.connect(&Cancel::default(), &stranger).unwrap_err();
        let problem = clipkit_engine::problem::Problem::of(&error);
        assert!(problem.message.contains("did not let Clipkit in"), "{problem:?}");
        assert!(fake.calls_to("GET", "/oauth/access_token").is_empty(), "the stranger's code was never used");
    }

    #[test]
    fn a_login_that_is_stopped_ends_at_once() {
        let fake = FakeMeta::start();
        let instagram = instagram(&fake, "stop");
        instagram.save_app(APP, SECRET).unwrap();
        let cancel = Cancel::default();
        let stopper = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            stopper.cancel();
        });
        let began = std::time::Instant::now();
        let error = instagram.connect(&cancel, &|_| Ok(())).unwrap_err();
        assert_eq!(clipkit_engine::problem::Problem::of(&error).code, clipkit_engine::problem::Code::Cancelled);
        assert!(began.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_login_that_no_longer_works_marks_the_account_for_reconnecting_and_a_good_one_clears_it() {
        let fake = FakeMeta::start();
        let instagram = connected(&fake, "check");
        fake.fail_next("/17841400000001", 400, json!({"error": {"message": "Error validating access token", "code": 190, "error_subcode": 460}}));
        let accounts = instagram.check_accounts();
        assert!(accounts.iter().find(|account| account.username == "podcastpage").unwrap().needs_reconnect);
        assert!(!accounts.iter().find(|account| account.username == "gamingpage").unwrap().needs_reconnect);
        let accounts = instagram.check_accounts();
        assert!(accounts.iter().all(|account| !account.needs_reconnect), "it works again");
    }
}

mod graph {
    use super::*;

    fn post(client: &Client, file: &Path, cover: Cover, container: Option<&str>, uploaded: bool) -> (Result<crate::graph::Published, Failure>, Vec<(Stage, Option<String>)>) {
        let seen = Mutex::new(Vec::new());
        let progress = |stage: Stage, container: Option<&str>| seen.lock().unwrap().push((stage, container.map(str::to_string)));
        let result = client.post_reel("17841400000001", &page_token(1), &Reel { file, caption: "A caption #tag", share_to_feed: true, cover, container: container.map(str::to_string), uploaded, progress: &progress, moved: &|_| {} });
        (result, seen.into_inner().unwrap())
    }

    #[test]
    fn the_reels_flow_is_followed_step_by_step_with_the_cover_url_and_the_token_only_in_headers() {
        let fake = FakeMeta::start();
        let dir = scratch("flow");
        let (result, seen) = post(&client(&fake), &video(&dir), Cover::Url(format!("{}/fake-cover.jpg", fake.base)), None, false);
        let published = result.unwrap();
        assert_eq!(published.media_id, "MEDIA1");
        assert_eq!(published.permalink.as_deref(), Some("https://www.instagram.com/reel/MEDIA1/"));
        assert_eq!(seen, vec![(Stage::Container, Some("CONTAINER1".into())), (Stage::Processing, Some("CONTAINER1".into())), (Stage::Publish, None)]);
        let make = &fake.calls_to("POST", "/17841400000001/media")[0];
        assert_eq!(make.form["media_type"], "REELS");
        assert_eq!(make.form["upload_type"], "resumable");
        assert_eq!(make.form["caption"], "A caption #tag");
        assert_eq!(make.form["share_to_feed"], "true");
        assert_eq!(make.form["cover_url"], format!("{}/fake-cover.jpg", fake.base));
        assert!(!make.form.contains_key("thumb_offset"));
        let upload = &fake.calls_to("POST", "/ig-api-upload/v23.0/CONTAINER1")[0];
        assert_eq!(upload.headers["authorization"], format!("OAuth {}", page_token(1)));
        assert_eq!((upload.headers["offset"].as_str(), upload.headers["file_size"].as_str(), upload.body_len), ("0", "5000", 5000));
        assert!(fake.calls_to("GET", "/CONTAINER1").len() >= 3, "it asked until Instagram had finished");
        assert_eq!(fake.calls_to("POST", "/17841400000001/media_publish")[0].form["creation_id"], "CONTAINER1");
        for call in fake.calls() {
            assert!(!call.path.contains("EAA") && !call.query.values().any(|value| value.contains("EAA")) && !call.form.values().any(|value| value.contains("EAA")), "a token is in a request body or address: {call:?}");
        }
    }


    #[test]
    fn a_retry_whose_old_container_no_longer_takes_the_video_makes_a_fresh_one() {
        let fake = FakeMeta::start();
        let dir = scratch("retry-fresh");
        let client = client(&fake);
        fake.fail_next("/ig-api-upload/", 400, json!({"debug_info": {"type": "ProcessingFailedError", "message": "{\"success\":false,\"error\":{\"message\":\"The ig container is not in the status to upload a video\"}}"}}));
        let (result, seen) = post(&client, &video(&dir), Cover::Instagram, Some("CONTAINER9"), false);
        assert_eq!(result.unwrap().media_id, "MEDIA1");
        assert_eq!(seen[0], (Stage::Container, Some("CONTAINER1".into())));
        assert_eq!(fake.calls_to("POST", "/17841400000001/media_publish")[0].form["creation_id"], "CONTAINER1");
    }

    #[test]
    fn an_upload_the_upload_server_fails_is_sent_again_on_a_fresh_container() {
        let fake = FakeMeta::start();
        let dir = scratch("upload-again");
        fake.fail_next("/ig-api-upload/", 500, json!({"debug_info": {"type": "ProcessingFailedError", "message": "Request processing failed"}}));
        let (result, seen) = post(&client(&fake), &video(&dir), Cover::Instagram, None, false);
        assert_eq!(result.unwrap().media_id, "MEDIA1");
        assert_eq!(seen[..2], [(Stage::Container, Some("CONTAINER1".into())), (Stage::Container, Some("CONTAINER2".into()))]);
        assert_eq!(fake.uploaded("CONTAINER2"), (5000, true));
        assert_eq!(fake.calls_to("POST", "/17841400000001/media_publish")[0].form["creation_id"], "CONTAINER2");
    }

    #[test]
    fn an_upload_that_fails_three_times_is_shown_with_what_the_server_said() {
        let fake = FakeMeta::start();
        let dir = scratch("upload-fails");
        for _ in 0..3 {
            fake.fail_next("/ig-api-upload/", 400, json!({"debug_info": {"type": "ProcessingFailedError", "message": "Request processing failed"}}));
        }
        let (result, _) = post(&client(&fake), &video(&dir), Cover::Instagram, None, false);
        assert!(result.unwrap_err().message().contains("ProcessingFailedError"));
        assert_eq!(fake.calls_to("POST", "/17841400000001/media").len(), 3);
        assert!(fake.calls_to("POST", "/17841400000001/media_publish").is_empty());
    }


    #[test]
    fn the_upload_is_counted_in_bytes_and_the_wait_for_instagram_is_counted_in_checks() {
        let fake = FakeMeta::start();
        let dir = scratch("moved");
        let file = dir.join("big.mp4");
        std::fs::write(&file, vec![7u8; 600_000]).unwrap();
        let heard = Mutex::new(Vec::new());
        let moved = |moved: Moved| heard.lock().unwrap().push(moved);
        let result = client(&fake).post_reel("17841400000001", &page_token(1), &Reel { file: &file, caption: "x", share_to_feed: true, cover: Cover::Instagram, container: None, uploaded: false, progress: &|_, _| {}, moved: &moved });
        result.unwrap();
        let heard = heard.into_inner().unwrap();
        let sent: Vec<u64> = heard.iter().filter_map(|moved| if let Moved::Uploaded { sent, total } = moved { assert_eq!(*total, 600_000); Some(*sent) } else { None }).collect();
        assert!(sent.len() > 10, "it is told along the way, not only at the end: {sent:?}");
        assert!(sent.windows(2).all(|pair| pair[0] < pair[1]), "bytes only go up: {sent:?}");
        assert_eq!(sent.last(), Some(&600_000), "the last report is the whole file");
        assert_eq!(sent.iter().filter(|bytes| **bytes == 600_000).count(), 1, "the whole file is told once, when Instagram has answered");
        // The fake got every byte, in the one request Meta documents.
        assert_eq!(fake.uploaded("CONTAINER1"), (600_000, true));
        assert_eq!(fake.calls_to("POST", "/ig-api-upload/v23.0/CONTAINER1").len(), 1);
        // Two polls said "in progress" before "finished": two reports, counted from 1, with time going on.
        let waits: Vec<(u32, Duration)> = heard.iter().filter_map(|moved| if let Moved::Waiting { checks, waited } = moved { Some((*checks, *waited)) } else { None }).collect();
        assert_eq!(waits.iter().map(|(checks, _)| *checks).collect::<Vec<_>>(), [1, 2]);
        assert!(waits[0].1 <= waits[1].1);
        // Nothing is reported after the upload before the wait begins, and the uploads come first.
        let first_wait = heard.iter().position(|moved| matches!(moved, Moved::Waiting { .. })).unwrap();
        assert!(heard[..first_wait].iter().all(|moved| matches!(moved, Moved::Uploaded { .. })));
    }

    #[test]
    fn the_practice_mode_is_slowed_enough_to_watch_the_upload_the_processing_and_the_publishing() {
        let fake = FakeMeta::start();
        fake.slow_processing(4);
        fake.slow_publish(Duration::from_millis(300));
        let dir = scratch("practice-pace");
        let file = dir.join("big.mp4");
        std::fs::write(&file, vec![7u8; 400_000]).unwrap();
        let mut settings = settings(&fake);
        settings.upload_takes = Some(Duration::from_millis(500));
        let heard = Mutex::new(Vec::new());
        let began = std::time::Instant::now();
        let moved = |moved: Moved| heard.lock().unwrap().push((moved, began.elapsed()));
        Client::new(settings).post_reel("17841400000001", &page_token(1), &Reel { file: &file, caption: "x", share_to_feed: true, cover: Cover::Instagram, container: None, uploaded: false, progress: &|_, _| {}, moved: &moved }).unwrap();
        let heard = heard.into_inner().unwrap();
        let uploads: Vec<Duration> = heard.iter().filter(|(moved, _)| matches!(moved, Moved::Uploaded { .. })).map(|(_, at)| *at).collect();
        // The upload's reports are spread over its half second, not all at the end.
        assert!(uploads.last().unwrap().saturating_sub(uploads[0]) >= Duration::from_millis(250), "{uploads:?}");
        // Four polls said "in progress" before the fifth said "finished".
        assert_eq!(heard.iter().filter(|(moved, _)| matches!(moved, Moved::Waiting { .. })).count(), 4);
        assert!(began.elapsed() >= Duration::from_millis(500 + 300));
    }

    #[test]
    fn the_fake_takes_a_video_in_chunks_at_their_offsets_and_refuses_a_chunk_in_the_wrong_place() {
        let fake = FakeMeta::start();
        let send = |offset: u64, bytes: usize| {
            ureq::post(&format!("{}/ig-api-upload/v23.0/CONTAINERC", fake.base))
                .set("Authorization", "OAuth x")
                .set("offset", &offset.to_string())
                .set("file_size", "3000")
                .send_bytes(&vec![1u8; bytes])
        };
        let first: serde_json::Value = send(0, 1000).unwrap().into_json().unwrap();
        assert_eq!(first["message"], "Chunk received.");
        assert_eq!(fake.uploaded("CONTAINERC"), (1000, false));
        // A chunk that does not start where the last one ended is refused, and nothing is counted for it.
        assert!(matches!(send(500, 1000), Err(ureq::Error::Status(400, _))));
        assert_eq!(fake.uploaded("CONTAINERC"), (1000, false));
        send(1000, 1000).unwrap();
        let last: serde_json::Value = send(2000, 1000).unwrap().into_json().unwrap();
        assert_eq!(last["message"], "Upload successful.");
        assert_eq!(fake.uploaded("CONTAINERC"), (3000, true));
        // More than the announced size is refused.
        assert!(matches!(send(3000, 1), Err(ureq::Error::Status(400, _))));
    }

    #[test]
    fn a_frame_of_the_video_is_asked_for_by_its_second_and_share_to_feed_can_be_off() {
        let fake = FakeMeta::start();
        let dir = scratch("frame");
        let seen = Mutex::new(Vec::new());
        let progress = |stage: Stage, _: Option<&str>| seen.lock().unwrap().push(stage);
        let reel = Reel { file: &video(&dir), caption: "x", share_to_feed: false, cover: Cover::Frame(4200), container: None, uploaded: false, progress: &progress, moved: &|_| {} };
        client(&fake).post_reel("17841400000001", &page_token(1), &reel).unwrap();
        let make = &fake.calls_to("POST", "/17841400000001/media")[0];
        assert_eq!(make.form["thumb_offset"], "4200");
        assert_eq!(make.form["share_to_feed"], "false");
        assert!(!make.form.contains_key("cover_url"));
    }

    #[test]
    fn a_cover_picture_goes_to_the_page_as_a_photo_nobody_sees_and_is_read_back_and_deleted() {
        let fake = FakeMeta::start();
        let dir = scratch("cover");
        let picture = dir.join("cover.jpg");
        std::fs::write(&picture, vec![0xFFu8, 0xD8, 0xFF, 0xD9]).unwrap();
        let client = client(&fake);
        let photo = client.page_photo("PAGE1", &page_token(1), &picture).unwrap();
        assert_eq!(photo.id, "PHOTO1");
        assert_eq!(photo.url, format!("{}/fake-cover.jpg", fake.base));
        let upload = &fake.calls_to("POST", "/PAGE1/photos")[0];
        assert!(upload.headers["content-type"].starts_with("multipart/form-data; boundary="));
        assert!(upload.body_len > 4);
        assert_eq!(fake.calls_to("GET", "/PHOTO1")[0].query["fields"], "images");
        client.delete(&photo.id, &page_token(1)).unwrap();
        assert_eq!(fake.calls_to("DELETE", "/PHOTO1").len(), 1);
    }

    #[test]
    fn a_container_that_is_already_published_is_never_published_again_and_a_lost_answer_is_not_a_retry() {
        let fake = FakeMeta::start();
        let dir = scratch("twice");
        let file = video(&dir);
        let client = client(&fake);
        fake.statuses(&["PUBLISHED"]);
        let (result, _) = post(&client, &file, Cover::Instagram, Some("CONTAINER9"), true);
        assert_eq!(result.unwrap().media_id, "CONTAINER9");
        assert!(fake.calls_to("POST", "/media_publish").is_empty() && fake.calls_to("POST", "/media").is_empty());
        // Publish is asked for, and the answer is a server error: it cannot be told from a post that went out.
        let fake = FakeMeta::start();
        fake.fail_next("/media_publish", 500, json!({}));
        let (result, seen) = post(&self::client(&fake), &file, Cover::Instagram, None, false);
        assert!(matches!(result, Err(Failure::Unsure(_))), "{result:?}");
        assert_eq!(seen.last().unwrap().0, Stage::Publish);
        assert_eq!(fake.calls_to("POST", "/media_publish").len(), 1);
    }

    #[test]
    fn a_container_made_before_a_restart_gets_its_video_when_it_never_had_one() {
        let fake = FakeMeta::start();
        let dir = scratch("resume");
        let (result, _) = post(&client(&fake), &video(&dir), Cover::Instagram, Some("CONTAINER7"), false);
        result.unwrap();
        assert!(fake.calls_to("POST", "/media").is_empty(), "no second container");
        assert_eq!(fake.calls_to("POST", "/ig-api-upload/v23.0/CONTAINER7").len(), 1);
    }

    #[test]
    fn a_video_over_instagrams_limit_is_refused_before_anything_is_sent() {
        let fake = FakeMeta::start();
        let file = scratch("big").join("big.mp4");
        std::fs::File::create(&file).unwrap().set_len(301 * 1024 * 1024).unwrap();
        let (result, _) = post(&client(&fake), &file, Cover::Instagram, None, false);
        let Err(Failure::Permanent(said)) = result else { panic!("too big") };
        assert!(said.contains("301 MB") && said.contains("300 MB"), "{said}");
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn what_instagram_says_is_sorted_into_what_to_do() {
        let say = |status: u16, code: i64, sub: i64| crate::graph::explain(status, &json!({"error": {"message": "m", "code": code, "error_subcode": sub}}));
        assert!(matches!(say(400, 190, 460), Failure::Login(_)));
        assert!(matches!(say(400, 100, 2207042), Failure::Temporary { retry_after: Some(10800), .. }));
        assert!(matches!(say(400, 100, 2207026), Failure::Permanent(_)));
        assert!(matches!(say(400, 100, 2207008), Failure::ContainerGone(_)));
        assert!(matches!(say(500, 0, 0), Failure::Temporary { retry_after: None, .. }));
        assert!(matches!(say(429, 0, 0), Failure::Temporary { retry_after: Some(900), .. }));
        let Failure::Permanent(permission) = say(403, 200, 0) else { panic!("a missing permission is permanent") };
        assert!(permission.contains("permission"), "{permission}");
    }
}

// ---- the queue

struct FakeExporter {
    dir: PathBuf,
    calls: Mutex<Vec<(String, String)>>,
    fail: Mutex<Option<ExportIssue>>,
    cover: bool,
    /// What the clip is like, for the post to write down; none for a clip that cannot be read.
    recipe: Mutex<Option<crate::queue::ClipFacts>>,
}

impl FakeExporter {
    fn new(name: &str) -> Arc<Self> {
        Arc::new(Self { dir: scratch(name), calls: Mutex::new(Vec::new()), fail: Mutex::new(None), cover: true, recipe: Mutex::new(None) })
    }
}

impl Exporter for FakeExporter {
    fn export(&self, video_key: &str, clip_id: &str, progress: &dyn Fn(f64)) -> Result<Exported, ExportIssue> {
        self.calls.lock().unwrap().push((video_key.into(), clip_id.into()));
        progress(0.25);
        progress(0.75);
        if let Some(issue) = self.fail.lock().unwrap().clone() {
            return Err(issue);
        }
        let cover = self.dir.join("cover.jpg");
        std::fs::write(&cover, [0xFFu8, 0xD8, 0xFF, 0xD9]).unwrap();
        Ok(Exported { file: video(&self.dir), cover: self.cover.then_some(cover), cover_frame_ms: 2500 })
    }

    fn recipe(&self, _video_key: &str, _clip_id: &str) -> Option<crate::queue::ClipFacts> {
        self.recipe.lock().unwrap().clone()
    }
}

/// A clock the tests move.
fn clock(start: i64) -> (Arc<AtomicI64>, Arc<dyn Fn() -> i64 + Send + Sync>) {
    let now = Arc::new(AtomicI64::new(start));
    let reader = now.clone();
    (now, Arc::new(move || reader.load(Ordering::Relaxed)))
}

struct Rig {
    fake: FakeMeta,
    instagram: Arc<Instagram>,
    exporter: Arc<FakeExporter>,
    worker: Worker,
    now: Arc<AtomicI64>,
    posts_file: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let fake = FakeMeta::start();
        Self::over(fake, name)
    }

    fn over(fake: FakeMeta, name: &str) -> Self {
        let instagram = connected(&fake, name);
        let exporter = FakeExporter::new(&format!("{name}-export"));
        let (now, read) = clock(1_700_000_000);
        let posts_file = scratch(&format!("{name}-posts")).join("posts.json");
        let queue = Arc::new(Queue::open_at(&posts_file, read));
        let worker = Worker::new(queue, instagram.clone(), exporter.clone());
        Self { fake, instagram, exporter, worker, now, posts_file }
    }

    fn ask(&self, accounts: &[&str], at: Option<i64>) -> anyhow::Result<Vec<crate::queue::Post>> {
        self.worker.queue.add(
            NewPost { video_key: "yt-abc".into(), clip_id: "clip-1".into(), title: "Kai waited".into(), accounts: accounts.iter().map(|id| id.to_string()).collect(), caption: "Kai waited. #podcast".into(), cover: None, share_to_feed: true, post_at: at },
            &self.instagram.accounts(),
            false,
        )
    }

    fn only(&self) -> crate::queue::Post {
        self.worker.queue.list(None).remove(0)
    }

    /// The queue as a fresh start of the app sees it, `later` seconds on.
    fn reopened(&self, later: i64) -> Worker {
        let (_, read) = clock(self.now.load(Ordering::Relaxed) + later);
        Worker::new(Arc::new(Queue::open_at(&self.posts_file, read)), self.instagram.clone(), self.exporter.clone())
    }
}

const PODCAST: &str = "17841400000001";
const GAMING: &str = "17841400000002";

mod queue {
    use super::*;

    #[test]
    fn what_the_clip_was_like_is_written_down_with_the_post_and_an_older_post_can_be_filled_in_once() {
        use crate::queue::ClipFacts;
        let rig = Rig::new("recipe");
        *rig.exporter.recipe.lock().unwrap() = Some(ClipFacts { title: "Kai waited".into(), seconds: 41.0, hook_on: true, music_on: false, kind: Some("podcast".into()), caption_look: "podcast_punch".into(), ..ClipFacts::default() });
        rig.ask(&[PODCAST], None).unwrap();
        assert!(rig.only().recipe.is_none(), "nothing is known before the clip is exported");
        rig.worker.tick();
        let post = rig.only();
        assert_eq!(post.recipe.as_ref().map(|recipe| (recipe.seconds, recipe.hook_on)), Some((41.0, true)));
        // It is in the saved file, so that it outlives the clip.
        let reopened = Queue::open_at(&rig.posts_file, clock(0).1);
        assert_eq!(reopened.list(None)[0].recipe, post.recipe);
        // A post with none gets one from `keep_recipe`, once, and without a change of its time.
        let rig = Rig::new("recipe-old");
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        let old = rig.only();
        assert!(old.recipe.is_none(), "an exporter that cannot tell leaves it empty");
        let facts = ClipFacts { seconds: 20.0, ..ClipFacts::default() };
        assert!(rig.worker.queue.keep_recipe(&old.id, facts.clone()));
        assert!(!rig.worker.queue.keep_recipe(&old.id, ClipFacts { seconds: 99.0, ..ClipFacts::default() }), "the first one is kept");
        let kept = rig.only();
        assert_eq!((kept.recipe, kept.updated_at), (Some(facts), old.updated_at));
    }

    #[test]
    fn post_now_exports_sends_the_cover_uploads_publishes_and_tidies_up() {
        let rig = Rig::new("now");
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        rig.worker.queue.on_change(move |post| sink.lock().unwrap().push(post.state));
        rig.ask(&[PODCAST], None).unwrap();
        assert!(rig.worker.tick());
        assert!(!rig.worker.tick(), "nothing else is waiting");
        let post = rig.only();
        assert_eq!(post.state, State::Posted, "{post:?}");
        assert_eq!(post.permalink.as_deref(), Some("https://www.instagram.com/reel/MEDIA1/"));
        assert!(post.cover_note.is_none() && post.late_secs.is_none() && post.cover_photo.is_none());
        assert_eq!(*rig.exporter.calls.lock().unwrap(), [("yt-abc".to_string(), "clip-1".to_string())]);
        // The window heard each step in order.
        let heard = heard.lock().unwrap().clone();
        let mut order: Vec<State> = Vec::new();
        for state in heard {
            if order.last() != Some(&state) {
                order.push(state);
            }
        }
        assert_eq!(order, [State::Queued, State::Exporting, State::Uploading, State::Processing, State::Publishing, State::Posted]);
        // The cover picture was put on the Page unpublished, its address was the cover, and the photo was deleted afterwards.
        assert_eq!(rig.fake.calls_to("POST", "/PAGE1/photos").len(), 1);
        let make = &rig.fake.calls_to("POST", "/17841400000001/media")[0];
        assert_eq!(make.form["cover_url"], format!("{}/fake-cover.jpg", rig.fake.base));
        assert!(!make.form.contains_key("thumb_offset"));
        assert_eq!(rig.fake.calls_to("DELETE", "/PHOTO1").len(), 1);
        let after_media = rig.fake.calls().iter().position(|call| call.path.ends_with("/media")).unwrap();
        let before = rig.fake.calls().iter().position(|call| call.path.ends_with("/PAGE1/photos")).unwrap();
        assert!(before < after_media);
    }


    #[test]
    fn the_window_hears_how_far_each_step_is_and_each_step_starts_its_own_count() {
        let rig = Rig::new("progress");
        let heard = Arc::new(Mutex::new(Vec::new()));
        let sink = heard.clone();
        rig.worker.queue.on_change(move |post| sink.lock().unwrap().push((post.state, post.progress.clone())));
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        let heard = heard.lock().unwrap().clone();
        let of = |state: State| -> Vec<crate::queue::Progress> { heard.iter().filter(|(have, _)| *have == state).map(|(_, progress)| progress.clone()).collect() };
        // The export said 25% and 75% (the test's exporter), starting from 0.
        let exporting: Vec<Option<f64>> = of(State::Exporting).iter().map(|progress| progress.fraction).collect();
        assert_eq!(exporting, [Some(0.0), Some(0.25), Some(0.75)]);
        // The upload started at 0 and ended with every byte of the 5000.
        let uploading = of(State::Uploading);
        assert_eq!(uploading.first().and_then(|progress| progress.fraction), Some(0.0));
        let last = uploading.last().unwrap();
        assert_eq!((last.fraction, last.bytes_sent, last.bytes_total), (Some(1.0), 5000, 5000));
        // Instagram's processing has no percentage, and counts its time from when it began.
        let processing = of(State::Processing);
        assert!(!processing.is_empty() && processing.iter().all(|progress| progress.fraction.is_none() && progress.since == 1_700_000_000), "{processing:?}");
        assert!(of(State::Publishing).iter().all(|progress| progress.fraction.is_none()));
        let post = rig.only();
        assert_eq!((post.state, post.failed_step), (State::Posted, None));
    }

    #[test]
    fn a_post_that_fails_remembers_the_step_it_failed_at_and_retry_forgets_it() {
        // While Instagram processes the video.
        let rig = Rig::new("failstep");
        rig.fake.statuses(&["ERROR"]);
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        let post = rig.only();
        assert_eq!((post.state, post.failed_step), (State::Failed, Some(State::Processing)));
        rig.fake.statuses(&["FINISHED"]);
        let retried = rig.worker.queue.retry(&post.id).unwrap();
        assert_eq!((retried.failed_step, retried.progress.fraction), (None, None));
        // While the clip is made.
        let rig = Rig::new("failstep-export");
        *rig.exporter.fail.lock().unwrap() = Some(ExportIssue::Failed("There is not enough room on this Mac.".into()));
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        assert_eq!(rig.only().failed_step, Some(State::Exporting));
        // While the video goes up (the container is refused).
        let rig = Rig::over(FakeMeta::start_with(Trouble::Post), "failstep-upload");
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        assert_eq!(rig.only().failed_step, Some(State::Uploading));
        // While publishing, when the answer is lost.
        let rig = Rig::new("failstep-publish");
        rig.fake.fail_next("/media_publish", 500, json!({}));
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        let post = rig.only();
        assert_eq!((post.state, post.failed_step, post.unsure), (State::Failed, Some(State::Publishing), true));
    }

    #[test]
    fn a_post_saved_before_the_progress_bar_existed_is_still_read() {
        let rig = Rig::new("oldposts");
        rig.ask(&[PODCAST], None).unwrap();
        let mut saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&rig.posts_file).unwrap()).unwrap();
        for post in saved.as_array_mut().unwrap() {
            post.as_object_mut().unwrap().remove("progress");
            post.as_object_mut().unwrap().remove("failed_step");
        }
        std::fs::write(&rig.posts_file, saved.to_string()).unwrap();
        let reopened = rig.reopened(0);
        assert_eq!(reopened.queue.list(None).len(), 1);
    }

    #[test]
    fn a_cover_that_cannot_be_sent_falls_back_to_a_frame_of_the_video_and_says_so() {
        let rig = Rig::over(FakeMeta::start_with(Trouble::Cover), "coverfails");
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        let post = rig.only();
        assert_eq!(post.state, State::Posted, "{post:?}");
        let note = post.cover_note.unwrap();
        assert!(note.contains("frame of the video, second 3") || note.contains("frame of the video, second 2"), "{note}");
        assert!(note.contains("permission"), "it says why: {note}");
        let make = &rig.fake.calls_to("POST", "/17841400000001/media")[0];
        assert_eq!(make.form["thumb_offset"], "2500");
        assert!(!make.form.contains_key("cover_url"));
        assert!(rig.fake.calls_to("DELETE", "/PHOTO1").is_empty(), "there was no photo to delete");
    }

    #[test]
    fn a_picture_the_person_chose_is_the_cover_in_place_of_the_clips_own() {
        let rig = Rig::new("custom");
        let mine = scratch("custom-mine").join("mine.png");
        std::fs::write(&mine, [1u8, 2, 3, 4, 5, 6]).unwrap();
        let new = NewPost { video_key: "yt-abc".into(), clip_id: "clip-1".into(), title: "t".into(), accounts: vec![PODCAST.into()], caption: "c".into(), cover: Some(mine), share_to_feed: true, post_at: None };
        rig.worker.queue.add(new, &rig.instagram.accounts(), false).unwrap();
        rig.worker.tick();
        assert_eq!(rig.only().state, State::Posted);
        assert_eq!(rig.fake.calls_to("POST", "/PAGE1/photos")[0].body_len > 200, true, "the multipart body holds the chosen file");
        // A cover that is not a picture, or is gone, is refused before anything starts.
        let bad = NewPost { video_key: "v".into(), clip_id: "c2".into(), title: "t".into(), accounts: vec![PODCAST.into()], caption: "c".into(), cover: Some(PathBuf::from("/nope/x.gif")), share_to_feed: true, post_at: None };
        assert!(rig.worker.queue.add(bad.clone(), &rig.instagram.accounts(), false).is_err());
        assert!(rig.worker.queue.add(NewPost { cover: Some(PathBuf::from("/nope/x.jpg")), ..bad }, &rig.instagram.accounts(), false).is_err());
    }

    #[test]
    fn a_post_for_later_waits_for_its_time_and_then_goes_out() {
        let rig = Rig::new("later");
        let at = rig.now.load(Ordering::Relaxed) + 3600;
        rig.ask(&[PODCAST], Some(at)).unwrap();
        assert!(!rig.worker.tick(), "not yet");
        assert_eq!(rig.only().state, State::Queued);
        assert!(rig.exporter.calls.lock().unwrap().is_empty(), "nothing is made before its time");
        rig.now.store(at - 1, Ordering::Relaxed);
        assert!(!rig.worker.tick());
        rig.now.store(at + 5, Ordering::Relaxed);
        assert!(rig.worker.tick());
        let post = rig.only();
        assert_eq!(post.state, State::Posted);
        assert!(post.late_secs.is_none(), "on time: not marked late");
        assert_eq!(rig.fake.published(), 1);
    }

    #[test]
    fn a_post_whose_time_came_while_the_app_was_closed_goes_out_when_it_is_opened_and_says_so() {
        let rig = Rig::new("closed");
        let at = rig.now.load(Ordering::Relaxed) + 600;
        rig.ask(&[PODCAST], Some(at)).unwrap();
        // The app is closed; the Mac is opened again three hours after the planned time.
        let reopened = rig.reopened(600 + 3 * 3600);
        assert_eq!(reopened.queue.list(None).len(), 1, "the post was saved");
        reopened.recover();
        assert!(reopened.tick());
        let post = reopened.queue.list(None).remove(0);
        assert_eq!(post.state, State::Posted, "{post:?}");
        assert_eq!(post.late_secs, Some(3 * 3600));
        assert!(post.late_closed);
        let said = post.detail.unwrap();
        assert!(said.contains("3 hours after the planned time") && said.contains("Clipkit was closed"), "{said}");
    }

    #[test]
    fn a_post_that_waited_because_the_app_was_busy_says_that_instead() {
        let rig = Rig::new("busy");
        let at = rig.now.load(Ordering::Relaxed) + 60;
        rig.ask(&[PODCAST], Some(at)).unwrap();
        rig.now.store(at + 600, Ordering::Relaxed);
        rig.worker.tick();
        let post = rig.only();
        assert_eq!(post.late_secs, Some(600));
        assert!(!post.late_closed);
        assert!(post.detail.unwrap().contains("busy"), "the app was running the whole time");
    }

    #[test]
    fn a_post_that_failed_says_why_in_plain_words_and_retry_takes_it_up_again() {
        let rig = Rig::over(FakeMeta::start_with(Trouble::Post), "retry");
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        let post = rig.only();
        assert_eq!(post.state, State::Failed);
        assert_eq!(post.detail.as_deref(), Some("Instagram does not accept this video's format."));
        assert!(!post.unsure);
        // Nothing is tried again by itself.
        assert!(!rig.worker.tick());
        // The trouble goes away; Retry puts it back in the line from the start.
        rig.fake.set_trouble(Trouble::None);
        let retried = rig.worker.queue.retry(&post.id).unwrap();
        assert_eq!((retried.state, retried.detail), (State::Queued, None));
        assert!(rig.worker.tick());
        assert_eq!(rig.only().state, State::Posted);
        assert_eq!(rig.fake.published(), 1);
        assert!(rig.worker.queue.retry(&post.id).is_err(), "only a failed post can be retried");
    }

    #[test]
    fn a_passing_trouble_is_tried_again_by_itself_a_few_times_then_it_fails_with_retry() {
        let rig = Rig::new("passing");
        rig.ask(&[PODCAST], None).unwrap();
        rig.fake.fail_next("/17841400000001/media", 500, json!({}));
        rig.worker.tick();
        let post = rig.only();
        assert_eq!(post.state, State::Queued, "{post:?}");
        assert_eq!(post.attempts, 1);
        assert!(post.detail.as_deref().unwrap().contains("tries again by itself"));
        assert!(!rig.worker.tick(), "it waits first");
        rig.now.store(post.retry_at.unwrap() + 1, Ordering::Relaxed);
        rig.worker.tick();
        assert_eq!(rig.only().state, State::Posted);
        // Three in a row is enough.
        let rig = Rig::new("passing2");
        rig.ask(&[PODCAST], None).unwrap();
        for _ in 0..3 {
            rig.fake.fail_next("/17841400000001/media", 500, json!({}));
            let retry_at = rig.only().retry_at.unwrap_or(0);
            rig.now.store(rig.now.load(Ordering::Relaxed).max(retry_at + 1), Ordering::Relaxed);
            rig.worker.tick();
        }
        let post = rig.only();
        assert_eq!(post.state, State::Failed, "{post:?}");
        assert!(post.detail.unwrap().contains("problem on its side"));
        assert_eq!(rig.fake.published(), 0);
    }

    #[test]
    fn a_login_that_stopped_working_fails_the_post_and_marks_the_account_for_reconnecting() {
        let rig = Rig::new("login");
        rig.ask(&[PODCAST], None).unwrap();
        rig.fake.fail_next("/17841400000001/media", 400, json!({"error": {"message": "Error validating access token", "code": 190, "error_subcode": 460}}));
        rig.worker.tick();
        let post = rig.only();
        assert_eq!(post.state, State::Failed);
        assert!(post.detail.unwrap().contains("Reconnect"));
        assert!(rig.instagram.accounts().iter().find(|account| account.ig_user_id == PODCAST).unwrap().needs_reconnect);
        // A new post to that account is refused until it is connected again.
        let error = rig.ask(&[PODCAST], None).unwrap_err();
        assert!(format!("{error:#}").contains("no longer works"), "{error:#}");
        assert!(rig.ask(&[GAMING], None).is_ok(), "the other account is fine");
    }

    #[test]
    fn a_post_cut_short_in_the_middle_is_carried_on_and_one_being_published_is_asked_about_never_guessed() {
        let rig = Rig::new("crash");
        rig.ask(&[PODCAST, GAMING], None).unwrap();
        let [first, second] = <[crate::queue::Post; 2]>::try_from(rig.worker.queue.list(None)).unwrap();
        // The app closed while the first was uploading (its container was made) and while the second was being published.
        let mut posts = rig.worker.queue.list(None);
        posts[0].state = State::Uploading;
        posts[0].container = Some("CONTAINER5".into());
        posts[1].state = State::Publishing;
        posts[1].container = Some("CONTAINER6".into());
        std::fs::write(&rig.posts_file, serde_json::to_string(&posts).unwrap()).unwrap();
        let worker = rig.reopened(60);
        // Instagram says CONTAINER6 was not published.
        rig.fake.statuses(&["FINISHED"]);
        worker.recover();
        let after_first = worker.queue.get(&first.id).unwrap();
        assert_eq!(after_first.state, State::Queued);
        assert_eq!(after_first.container.as_deref(), Some("CONTAINER5"));
        let after_second = worker.queue.get(&second.id).unwrap();
        assert_eq!((after_second.state, after_second.unsure), (State::Failed, true));
        assert!(after_second.detail.unwrap().contains("cannot tell whether it went out"));
        assert!(rig.fake.calls_to("POST", "/media_publish").is_empty(), "nothing was published in the guessing");
        // The first carries on with its container: no second one is made, the video is sent (it was not yet), it is published once.
        assert!(worker.tick());
        assert_eq!(worker.queue.get(&first.id).unwrap().state, State::Posted);
        assert!(rig.fake.calls_to("POST", "/17841400000001/media").is_empty());
        assert_eq!(rig.fake.published(), 1);
        // Had Instagram said "published", the second would be a post and not a failure.
        let rig = Rig::new("crash2");
        rig.ask(&[PODCAST], None).unwrap();
        let mut posts = rig.worker.queue.list(None);
        posts[0].state = State::Publishing;
        posts[0].container = Some("CONTAINER8".into());
        std::fs::write(&rig.posts_file, serde_json::to_string(&posts).unwrap()).unwrap();
        rig.fake.statuses(&["PUBLISHED"]);
        let worker = rig.reopened(60);
        worker.recover();
        let settled = worker.queue.list(None).remove(0);
        assert_eq!(settled.state, State::Posted);
        assert!(settled.detail.unwrap().contains("open your Instagram"));
    }

    #[test]
    fn several_accounts_make_a_post_each_and_the_same_clip_is_not_queued_twice_for_one_account() {
        let rig = Rig::new("several");
        let added = rig.ask(&[PODCAST, GAMING], None).unwrap();
        assert_eq!(added.iter().map(|post| post.username.as_str()).collect::<Vec<_>>(), ["podcastpage", "gamingpage"]);
        assert_ne!(added[0].id, added[1].id);
        let error = rig.ask(&[PODCAST], None).unwrap_err();
        assert!(format!("{error:#}").contains("already waiting"), "{error:#}");
        assert!(rig.worker.tick() && rig.worker.tick() && !rig.worker.tick());
        assert_eq!(rig.fake.published(), 2);
        // Once posted, the clip may be posted again to the same account if the person wants.
        assert!(rig.ask(&[PODCAST], None).is_ok());
    }

    #[test]
    fn what_cannot_go_out_is_refused_at_once_in_plain_words() {
        let rig = Rig::new("refuse");
        assert!(format!("{:#}", rig.ask(&[], None).unwrap_err()).contains("at least one"));
        assert!(format!("{:#}", rig.ask(&["nobody"], None).unwrap_err()).contains("not connected"));
        let long = NewPost { video_key: "v".into(), clip_id: "c".into(), title: "t".into(), accounts: vec![PODCAST.into()], caption: "x".repeat(2201), cover: None, share_to_feed: true, post_at: None };
        assert!(format!("{:#}", rig.worker.queue.add(long, &rig.instagram.accounts(), false).unwrap_err()).contains("2201 characters"));
        let past = rig.now.load(Ordering::Relaxed) - 3600;
        assert!(format!("{:#}", rig.ask(&[PODCAST], Some(past)).unwrap_err()).contains("time has passed"));
        assert!(rig.worker.queue.list(None).is_empty());
    }

    #[test]
    fn an_export_that_fails_fails_the_post_with_its_reason_and_a_post_can_be_taken_off_the_list() {
        let rig = Rig::new("export");
        *rig.exporter.fail.lock().unwrap() = Some(ExportIssue::Failed("There is not enough room on this Mac.".into()));
        let post = rig.ask(&[PODCAST], None).unwrap().remove(0);
        rig.worker.tick();
        let failed = rig.only();
        assert_eq!((failed.state, failed.detail.as_deref()), (State::Failed, Some("There is not enough room on this Mac.")));
        assert!(rig.fake.calls_to("POST", "/media").is_empty(), "nothing went to Instagram");
        assert!(rig.worker.queue.remove(&post.id).unwrap());
        assert!(rig.worker.queue.list(None).is_empty());
        // A post that waits for its time can be cancelled the same way.
        let later = rig.ask(&[PODCAST], Some(rig.now.load(Ordering::Relaxed) + 7200)).unwrap().remove(0);
        assert!(rig.worker.queue.remove(&later.id).unwrap());
        assert!(!rig.worker.tick());
    }

    #[test]
    fn a_video_that_is_busy_makes_the_post_wait_and_ask_again_without_using_up_a_try() {
        let rig = Rig::new("busyvideo");
        *rig.exporter.fail.lock().unwrap() = Some(ExportIssue::Busy("This video is being changed; the post waits for it.".into()));
        rig.ask(&[PODCAST], None).unwrap();
        rig.worker.tick();
        let post = rig.only();
        assert_eq!((post.state, post.attempts), (State::Queued, 0));
        assert!(post.detail.as_deref().unwrap().contains("being changed"));
        assert!(!rig.worker.tick(), "it waits a little");
        *rig.exporter.fail.lock().unwrap() = None;
        rig.now.store(post.retry_at.unwrap() + 1, Ordering::Relaxed);
        rig.worker.tick();
        assert_eq!(rig.only().state, State::Posted);
    }

    #[test]
    fn the_saved_queue_keeps_each_posts_state_across_a_restart_and_ids_never_repeat() {
        let rig = Rig::new("saved");
        rig.ask(&[PODCAST], Some(rig.now.load(Ordering::Relaxed) + 7200)).unwrap();
        let worker = rig.reopened(10);
        let again = worker.queue.list(None);
        assert_eq!((again.len(), again[0].state), (1, State::Queued));
        let next = worker.queue.add(
            NewPost { video_key: "v".into(), clip_id: "other".into(), title: "t".into(), accounts: vec![GAMING.into()], caption: "c".into(), cover: None, share_to_feed: true, post_at: None },
            &rig.instagram.accounts(),
            false,
        )
        .unwrap();
        assert_ne!(next[0].id, again[0].id);
        let file = std::fs::read_to_string(&rig.posts_file).unwrap();
        assert!(!file.contains("EAA"), "no token in the saved queue");
    }
}

mod stats {
    use super::*;
    use crate::graph::{InsightsError, Numbers, INSIGHT_METRICS};
    use crate::stats::{is_due, Stats, DAILY, GIVE_UP_AFTER, HOURLY, MANUAL_GAP, MOST_SNAPSHOTS};

    /// A rig with the posts of both accounts published, and a stats file that follows the rig's clock.
    fn posted(name: &str) -> (Rig, Stats) {
        let rig = Rig::new(name);
        rig.ask(&[PODCAST, GAMING], None).unwrap();
        assert!(rig.worker.tick() && rig.worker.tick());
        assert!(rig.worker.queue.list(None).iter().all(|post| post.state == State::Posted));
        let reader = rig.now.clone();
        let stats = Stats::open_at(&scratch(&format!("{name}-stats")).join("stats.json"), Arc::new(move || reader.load(Ordering::Relaxed)));
        (rig, stats)
    }

    fn post_of(rig: &Rig, account: &str) -> crate::queue::Post {
        rig.worker.queue.list(None).into_iter().find(|post| post.account == account).unwrap()
    }

    #[test]
    fn the_reels_numbers_are_read_from_its_insights_with_the_current_metric_names() {
        let fake = FakeMeta::start();
        let found = client(&fake).media_stats("MEDIA2", &page_token(1)).unwrap();
        let n = &found.numbers;
        assert_eq!((n.views, n.reach, n.likes, n.comments, n.shares, n.saved), (Some(2000), Some(1400), Some(100), Some(10), Some(6), Some(14)));
        assert_eq!((n.total_interactions, n.avg_watch_ms, n.total_watch_ms), (Some(130), Some(6500), Some(13_000_000)));
        assert_eq!(found.thumbnail_url.as_deref(), Some(format!("{}/fake-cover.jpg", fake.base).as_str()));
        let calls = fake.calls_to("GET", "/MEDIA2/insights");
        assert_eq!(calls.len(), 1, "one call for all the metrics");
        assert_eq!(calls[0].query["metric"], INSIGHT_METRICS.join(","));
        for name in ["views", "reach", "likes", "comments", "shares", "saved", "total_interactions", "ig_reels_avg_watch_time", "ig_reels_video_view_total_time"] {
            assert!(calls[0].query["metric"].split(',').any(|metric| metric == name), "{name}");
        }
        assert!(!calls[0].query["metric"].contains("plays") && !calls[0].query["metric"].contains("impressions"));
        assert_eq!(calls[0].headers["authorization"], format!("Bearer {}", page_token(1)), "the token is in a header");
        assert!(!calls[0].query.values().any(|value| value.contains("EAA")), "and never in the address");
        assert!(calls[0].path.starts_with("/v23.0/"));
    }

    #[test]
    fn insights_that_come_back_empty_are_no_numbers_not_zeros_and_the_counts_fill_in_likes_and_comments() {
        let fake = FakeMeta::start();
        for metric in INSIGHT_METRICS {
            fake.leave_out_metric(metric);
        }
        let found = client(&fake).media_stats("MEDIA1", &page_token(1)).unwrap();
        assert_eq!(found.numbers, Numbers { likes: Some(50), comments: Some(5), ..Numbers::default() }, "only the counts on the media itself");
        assert_eq!(Numbers::from_insights(&json!({"data": []})), Numbers::default());
        assert_eq!(Numbers::from_insights(&json!({"data": [{"name": "views", "total_value": {"value": 9.0}}, {"name": "nonsense", "values": [{"value": 1}]}, {"name": "reach", "values": [{"value": -1}]}]})).views, Some(9));
    }

    #[test]
    fn one_metric_instagram_does_not_know_does_not_lose_the_rest_and_is_not_asked_for_again() {
        let fake = FakeMeta::start();
        fake.refuse_metric("ig_reels_video_view_total_time");
        let client = client(&fake);
        let found = client.media_stats("MEDIA1", &page_token(1)).unwrap();
        assert_eq!((found.numbers.views, found.numbers.avg_watch_ms, found.numbers.saved), (Some(1000), Some(6500), Some(7)));
        assert_eq!(found.numbers.total_watch_ms, None);
        assert_eq!(fake.calls_to("GET", "/MEDIA1/insights").len(), 1 + INSIGHT_METRICS.len(), "the whole set, then one by one");
        let again = client.media_stats("MEDIA1", &page_token(1)).unwrap();
        assert_eq!(again.numbers, found.numbers);
        let calls = fake.calls_to("GET", "/MEDIA1/insights");
        assert_eq!(calls.len(), 2 + INSIGHT_METRICS.len(), "one more call, without the refused metric");
        assert!(!calls.last().unwrap().query["metric"].contains("ig_reels_video_view_total_time"));
    }

    #[test]
    fn when_every_metric_is_refused_the_counts_on_the_media_still_make_a_reading_and_with_nothing_at_all_it_is_a_failure() {
        let fake = FakeMeta::start();
        for metric in INSIGHT_METRICS {
            fake.refuse_metric(metric);
        }
        let found = client(&fake).media_stats("MEDIA1", &page_token(1)).unwrap();
        assert_eq!((found.numbers.likes, found.numbers.comments, found.numbers.views), (Some(50), Some(5), None));
        // Nothing works: the whole request, each metric on its own, and the media's own fields (every call that names the media).
        let fake = FakeMeta::start();
        let client = client(&fake);
        for _ in 0..INSIGHT_METRICS.len() + 2 {
            fake.fail_next("MEDIA1", 400, json!({"error": {"message": "(#100) Unsupported get request", "code": 100}}));
        }
        assert!(matches!(client.media_stats("MEDIA1", &page_token(1)), Err(InsightsError::Failed(Failure::Permanent(_)))));
        // And that did not make the client leave the metrics out for good: a Reel that works gets all of them.
        assert_eq!(client.media_stats("MEDIA1", &page_token(1)).unwrap().numbers.views, Some(1000));
    }

    #[test]
    fn a_missing_permission_is_told_apart_from_other_trouble() {
        let fake = FakeMeta::start();
        let client = client(&fake);
        fake.fail_next("/MEDIA1/insights", 400, json!({"error": {"message": "(#10) Application does not have permission for this action", "type": "OAuthException", "code": 10}}));
        assert!(matches!(client.media_stats("MEDIA1", &page_token(1)), Err(InsightsError::NeedsPermission(_))));
        fake.fail_next("/MEDIA1/insights", 403, json!({"error": {"message": "(#200) Requires instagram_manage_insights permission to manage the object", "code": 200}}));
        assert!(matches!(client.media_stats("MEDIA1", &page_token(1)), Err(InsightsError::NeedsPermission(_))));
        fake.fail_next("/MEDIA1/insights", 400, json!({"error": {"message": "Error validating access token", "code": 190, "error_subcode": 460}}));
        assert!(matches!(client.media_stats("MEDIA1", &page_token(1)), Err(InsightsError::Failed(Failure::Login(_)))));
        fake.fail_next("/MEDIA1/insights", 400, json!({"error": {"message": "(#4) Application request limit reached", "code": 4}}));
        assert!(matches!(client.media_stats("MEDIA1", &page_token(1)), Err(InsightsError::Failed(Failure::Temporary { .. }))));
        // "Not enough viewers" is about the Reel, not about the login.
        fake.fail_next("/MEDIA1/insights", 400, json!({"error": {"message": "(#10) Not enough viewers for the media to show insights", "code": 10}}));
        assert!(!matches!(client.media_stats("MEDIA1", &page_token(1)), Err(InsightsError::NeedsPermission(_))));
    }

    #[test]
    fn the_schedule_is_hourly_for_two_days_then_daily_then_it_stops_after_thirty_days() {
        let hour = 3600;
        assert!(is_due(0, None, false), "never asked: now");
        assert!(!is_due(5 * hour, Some(HOURLY - 1), false));
        assert!(is_due(5 * hour, Some(HOURLY), false));
        assert!(!is_due(47 * hour, Some(30 * 60), false));
        assert!(!is_due(49 * hour, Some(HOURLY * 2), false), "older than two days: once a day");
        assert!(!is_due(49 * hour, Some(DAILY - 1), false));
        assert!(is_due(49 * hour, Some(DAILY), false));
        assert!(is_due(GIVE_UP_AFTER, Some(DAILY), false));
        assert!(!is_due(GIVE_UP_AFTER + 1, Some(10 * DAILY), false), "stopped");
        assert!(!is_due(GIVE_UP_AFTER + 1, None, false));
        // The Refresh button ignores the schedule but not the gap, and still reaches old posts.
        assert!(!is_due(hour, Some(MANUAL_GAP - 1), true));
        assert!(is_due(hour, Some(MANUAL_GAP), true));
        assert!(is_due(GIVE_UP_AFTER * 2, Some(DAILY), true));
        assert!(is_due(GIVE_UP_AFTER * 2, None, true));
    }

    #[test]
    fn rounds_ask_only_about_posts_that_are_due_and_keep_a_reading_each_time() {
        let (rig, stats) = posted("rounds");
        let round = stats.refresh(&rig.worker.queue, &rig.instagram, false);
        assert_eq!((round.read, round.failed), (2, 0));
        let calls = |rig: &Rig| rig.fake.calls_to("GET", "/insights").len();
        assert_eq!(calls(&rig), 2);
        // Half an hour on: nothing is due.
        rig.now.fetch_add(1800, Ordering::Relaxed);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, false).read, 0);
        assert_eq!(calls(&rig), 2);
        // An hour after the first: both again, and the history grows.
        rig.now.fetch_add(1800, Ordering::Relaxed);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, false).read, 2);
        let podcast = stats.get(&post_of(&rig, PODCAST).id).unwrap();
        assert_eq!(podcast.snapshots.len(), 2);
        assert_eq!(podcast.snapshots[1].taken_at - podcast.snapshots[0].taken_at, 3600);
        assert_eq!(podcast.snapshots[0].numbers.views, Some(1000 * podcast.media_id.trim_start_matches("MEDIA").parse::<i64>().unwrap() as u64));
        assert!(podcast.thumbnail_url.is_some() && podcast.note.is_none());
        // Past two days: a day apart.
        rig.now.fetch_add(3 * 24 * 3600, Ordering::Relaxed);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, false).read, 2);
        rig.now.fetch_add(23 * 3600, Ordering::Relaxed);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, false).read, 0);
        rig.now.fetch_add(3600, Ordering::Relaxed);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, false).read, 2);
        // After thirty days: no more, however long it waits.
        rig.now.fetch_add(31 * 24 * 3600, Ordering::Relaxed);
        let before = calls(&rig);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, false).read, 0);
        assert_eq!(calls(&rig), before);
        // But the Refresh button still asks.
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, true).read, 2);
    }

    #[test]
    fn the_refresh_button_asks_at_once_but_not_twice_in_a_few_minutes() {
        let (rig, stats) = posted("manual");
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, true).read, 2);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, true).read, 0, "just asked");
        rig.now.fetch_add(MANUAL_GAP, Ordering::Relaxed);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, true).read, 2);
    }

    #[test]
    fn readings_are_saved_next_to_the_posts_survive_a_restart_and_are_capped() {
        let (rig, stats) = posted("kept");
        let file = scratch("kept-stats").join("stats.json");
        for _ in 0..MOST_SNAPSHOTS + 5 {
            rig.now.fetch_add(MANUAL_GAP, Ordering::Relaxed);
            stats.refresh(&rig.worker.queue, &rig.instagram, true);
        }
        let id = post_of(&rig, PODCAST).id;
        let kept = stats.get(&id).unwrap();
        assert_eq!(kept.snapshots.len(), MOST_SNAPSHOTS, "the oldest go first");
        assert_eq!(kept.snapshots.last().unwrap().taken_at, rig.now.load(Ordering::Relaxed));
        let reopened = Stats::open_at(&file, Arc::new(|| 0));
        assert_eq!(reopened.get(&id), Some(kept));
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("EAA"), "no token in the stats file");
    }

    #[test]
    fn a_reel_whose_insights_are_not_there_yet_still_gives_a_reading_from_its_counts() {
        let (rig, stats) = posted("early");
        for metric in INSIGHT_METRICS {
            rig.fake.leave_out_metric(metric);
        }
        let round = stats.refresh(&rig.worker.queue, &rig.instagram, false);
        assert_eq!(round.read, 2);
        let first = stats.get(&post_of(&rig, PODCAST).id).unwrap();
        assert_eq!(first.snapshots.len(), 1);
        assert_eq!(first.snapshots[0].numbers.views, None);
        assert!(first.snapshots[0].numbers.likes.is_some());
    }

    #[test]
    fn a_login_without_the_permission_is_marked_for_stats_only_and_posting_keeps_working() {
        let (rig, stats) = posted("permission");
        let body = json!({"error": {"message": "(#10) Application does not have permission for this action", "type": "OAuthException", "code": 10}});
        let media = post_of(&rig, PODCAST).media_id.unwrap();
        rig.fake.fail_next(&format!("/{media}/insights"), 400, body);
        let round = stats.refresh(&rig.worker.queue, &rig.instagram, false);
        assert_eq!((round.read, round.failed), (1, 1), "the other account was still read");
        assert_eq!(round.needs_reconnect, [PODCAST.to_string()]);
        let accounts = rig.instagram.accounts();
        let podcast = accounts.iter().find(|account| account.ig_user_id == PODCAST).unwrap();
        assert!(podcast.needs_stats_reconnect && !podcast.needs_reconnect, "posting is not affected");
        assert!(!accounts.iter().find(|account| account.ig_user_id == GAMING).unwrap().needs_stats_reconnect);
        assert_eq!(stats.get(&post_of(&rig, PODCAST).id).unwrap().note.as_deref(), Some("Reconnect Instagram to see stats."));
        // A post to that account is still accepted.
        let other = NewPost { video_key: "yt-abc".into(), clip_id: "clip-2".into(), title: "t".into(), accounts: vec![PODCAST.into()], caption: "c".into(), cover: None, share_to_feed: true, post_at: None };
        assert!(rig.worker.queue.add(other, &rig.instagram.accounts(), false).is_ok());
        // It is left alone in later rounds (no asking that cannot work), though the Refresh button tries.
        rig.now.fetch_add(2 * 3600, Ordering::Relaxed);
        let asked = rig.fake.calls_to("GET", "/insights").len();
        stats.refresh(&rig.worker.queue, &rig.instagram, false);
        assert_eq!(rig.fake.calls_to("GET", "/insights").len(), asked + 1, "only the other account");
        // Once the permission is there the button reads it and the mark goes away.
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, true).read, 1);
        assert!(!rig.instagram.accounts().iter().any(|account| account.needs_stats_reconnect));
    }

    #[test]
    fn connecting_again_clears_the_stats_mark() {
        let (rig, stats) = posted("reconnect");
        rig.instagram.set_needs_stats_reconnect(PODCAST, true);
        assert_eq!(stats.refresh(&rig.worker.queue, &rig.instagram, false).read, 1, "only the account that can read");
        rig.instagram.connect(&Cancel::default(), &browser).unwrap();
        assert!(rig.instagram.accounts().iter().all(|account| !account.needs_stats_reconnect));
        assert!(crate::SCOPES.contains(&"instagram_manage_insights"));
    }

    #[test]
    fn one_accounts_trouble_stops_that_account_for_the_round_and_not_the_other() {
        let (rig, stats) = posted("isolated");
        // A second post to the same account, so that there is something to skip.
        rig.worker
            .queue
            .add(NewPost { video_key: "yt-abc".into(), clip_id: "clip-2".into(), title: "t".into(), accounts: vec![PODCAST.into()], caption: "c".into(), cover: None, share_to_feed: true, post_at: None }, &rig.instagram.accounts(), false)
            .unwrap();
        assert!(rig.worker.tick());
        // "Slow down" for every post of the podcast account.
        for post in rig.worker.queue.list(None).iter().filter(|post| post.account == PODCAST) {
            rig.fake.fail_next(&format!("/{}/insights", post.media_id.clone().unwrap()), 400, json!({"error": {"message": "(#4) Application request limit reached", "code": 4}}));
        }
        let asked = rig.fake.calls_to("GET", "/insights").len();
        let round = stats.refresh(&rig.worker.queue, &rig.instagram, false);
        assert_eq!((round.read, round.failed), (1, 1), "the gaming account was read");
        assert_eq!(rig.fake.calls_to("GET", "/insights").len(), asked + 2, "one call for the stopped account, one for the other");
        assert!(rig.instagram.accounts().iter().all(|account| !account.needs_reconnect && !account.needs_stats_reconnect), "slowing down is not a reason to reconnect");
        assert!(stats.get(&post_of(&rig, GAMING).id).unwrap().note.is_none());
    }

    #[test]
    fn a_bad_login_marks_the_account_for_reconnecting_and_stops_asking() {
        let (rig, stats) = posted("badlogin");
        let media = post_of(&rig, GAMING).media_id.unwrap();
        rig.fake.fail_next(&format!("/{media}/insights"), 400, json!({"error": {"message": "Error validating access token", "code": 190, "error_subcode": 460}}));
        let round = stats.refresh(&rig.worker.queue, &rig.instagram, false);
        assert_eq!((round.read, round.failed), (1, 1));
        assert!(rig.instagram.accounts().iter().find(|account| account.ig_user_id == GAMING).unwrap().needs_reconnect);
    }
}

/// The web app: Facebook's way back is the server's own route, answered in this process (no listener of our own).
mod web_login {
    use super::*;
    use crate::service::{LoginPage, WebLogin};
    use std::collections::HashMap;

    const PUBLIC: &str = "https://clipkit.example.com";

    fn web(fake: &FakeMeta, name: &str, login: WebLogin) -> Arc<Instagram> {
        let instagram = Arc::new(Instagram::with(client(fake), Arc::new(Memory::default()), scratch(name).join("instagram.json"), false).with_web(login));
        instagram.save_app(APP, SECRET).unwrap();
        instagram
    }

    fn public(fake: &FakeMeta, name: &str) -> Arc<Instagram> {
        web(fake, name, WebLogin { public_url: Some(PUBLIC.into()), trust_proxy: false, port: 47830 })
    }

    /// The pages are written by the browser's thread, a moment after `connect` returns.
    fn pages_after(pages: &Arc<Mutex<Vec<LoginPage>>>, count: usize) -> Vec<LoginPage> {
        for _ in 0..100 {
            if pages.lock().unwrap().len() >= count {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        pages.lock().unwrap().clone()
    }

    #[derive(Clone, Copy)]
    enum Answer {
        Good,
        /// A stranger's page first (wrong state), then the real answer.
        StrangerThenGood,
        Cancelled,
        /// Facebook's cancel, but with a state that is not the login's: must not end the login.
        ForgedCancelThenGood,
    }

    /// What the browser and the server's route do: read `state` from the login address, then call `complete_login` as `GET /instagram/callback` would.
    fn browser(instagram: &Arc<Instagram>, answer: Answer, pages: &Arc<Mutex<Vec<LoginPage>>>) -> impl Fn(&str) -> anyhow::Result<()> {
        let (instagram, pages) = (instagram.clone(), pages.clone());
        move |url: &str| {
            let state = url.split(['?', '&']).find_map(|pair| pair.strip_prefix("state=")).unwrap().to_string();
            let (instagram, pages) = (instagram.clone(), pages.clone());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                let query = |pairs: &[(&str, &str)]| pairs.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect::<HashMap<_, _>>();
                let call = |pairs: &[(&str, &str)]| {
                    let page = instagram.complete_login(&query(pairs));
                    pages.lock().unwrap().push(page);
                };
                match answer {
                    Answer::Good => call(&[("code", "FAKECODE"), ("state", &state)]),
                    Answer::StrangerThenGood => {
                        call(&[("code", "FAKECODE"), ("state", "not-ours")]);
                        call(&[("code", "FAKECODE"), ("state", &state)]);
                    }
                    Answer::Cancelled => call(&[("error", "access_denied"), ("error_description", "The user denied"), ("state", &state)]),
                    Answer::ForgedCancelThenGood => {
                        call(&[("error", "access_denied"), ("state", "forged")]);
                        call(&[("code", "FAKECODE"), ("state", &state)]);
                    }
                }
            });
            Ok(())
        }
    }

    #[test]
    fn a_good_answer_finishes_the_login_inside_the_server_and_the_page_says_connected() {
        let fake = FakeMeta::start();
        let instagram = public(&fake, "web-good");
        let pages = Arc::new(Mutex::new(Vec::new()));
        // No local listener is used: the fixed port could be taken and nothing would change.
        let _taken = std::net::TcpListener::bind("127.0.0.1:47813");
        let accounts = instagram.connect(&Cancel::default(), &browser(&instagram, Answer::Good, &pages)).unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(instagram.accounts().len(), 2);
        assert_eq!(instagram.token("17841400000001").unwrap(), page_token(1));
        let pages = pages_after(&pages, 1);
        assert_eq!(pages.len(), 1);
        assert!(pages[0].connected && pages[0].status == 200 && pages[0].title == "Instagram is connected", "{:?}", pages[0]);
        // The code was swapped with the address that was in the dialog, which is the one in the Meta app.
        assert_eq!(fake.calls_to("GET", "/oauth/access_token")[0].query["redirect_uri"], format!("{PUBLIC}/instagram/callback"));
        assert_eq!(fake.calls_to("GET", "/dialog/oauth").len(), 0, "the fake browser here never went to the dialog");
    }

    #[test]
    fn a_wrong_state_is_refused_and_the_login_keeps_waiting_for_the_real_answer() {
        let fake = FakeMeta::start();
        let instagram = public(&fake, "web-state");
        let pages = Arc::new(Mutex::new(Vec::new()));
        instagram.connect(&Cancel::default(), &browser(&instagram, Answer::StrangerThenGood, &pages)).unwrap();
        let pages = pages_after(&pages, 2);
        assert_eq!((pages[0].status, pages[0].connected), (400, false));
        assert!(pages[0].title.contains("did not belong"));
        assert!(pages[1].connected);
        assert_eq!(instagram.accounts().len(), 2);
    }

    #[test]
    fn the_person_cancelling_at_facebook_ends_the_login_with_a_plain_problem_and_a_page_that_says_so() {
        let fake = FakeMeta::start();
        let instagram = public(&fake, "web-cancel");
        let pages = Arc::new(Mutex::new(Vec::new()));
        let error = instagram.connect(&Cancel::default(), &browser(&instagram, Answer::Cancelled, &pages)).unwrap_err();
        assert!(format!("{error:#}").contains("did not let Clipkit in"), "{error:#}");
        assert!(instagram.accounts().is_empty());
        let pages = pages_after(&pages, 1);
        assert!(!pages[0].connected && pages[0].title == "Instagram was not connected", "{:?}", pages[0]);
        // Nothing waits any more: a second visit to the address is "no login is waiting".
        assert_eq!(instagram.complete_login(&HashMap::new()).status, 404);
    }

    #[test]
    fn a_cancel_with_the_wrong_state_cannot_end_somebody_elses_login() {
        let fake = FakeMeta::start();
        let instagram = public(&fake, "web-forged");
        let pages = Arc::new(Mutex::new(Vec::new()));
        instagram.connect(&Cancel::default(), &browser(&instagram, Answer::ForgedCancelThenGood, &pages)).unwrap();
        assert_eq!(pages_after(&pages, 2)[0].status, 400);
        assert_eq!(instagram.accounts().len(), 2);
    }

    #[test]
    fn a_page_that_fails_after_the_code_tells_the_person_why() {
        let fake = FakeMeta::start();
        let instagram = public(&fake, "web-fails");
        // The swap fails: the code is not the one the fake knows.
        let pages = Arc::new(Mutex::new(Vec::new()));
        let wrong = {
            let (instagram, pages) = (instagram.clone(), pages.clone());
            move |url: &str| {
                let state = url.split(['?', '&']).find_map(|pair| pair.strip_prefix("state=")).unwrap().to_string();
                let (instagram, pages) = (instagram.clone(), pages.clone());
                std::thread::spawn(move || {
                    let query: HashMap<String, String> = [("code".to_string(), "OLD".to_string()), ("state".to_string(), state)].into();
                    pages.lock().unwrap().push(instagram.complete_login(&query));
                });
                Ok(())
            }
        };
        assert!(instagram.connect(&Cancel::default(), &wrong).is_err());
        let page = pages_after(&pages, 1)[0].clone();
        assert!(!page.connected && page.text.contains("authorization code"), "{page:?}");
    }

    #[test]
    fn a_second_login_cannot_start_while_one_waits_and_stopping_ends_the_wait() {
        let fake = FakeMeta::start();
        let instagram = public(&fake, "web-two");
        let cancel = Cancel::default();
        let second = {
            let (instagram, cancel) = (instagram.clone(), cancel.clone());
            move |_: &str| {
                let (instagram, cancel) = (instagram.clone(), cancel.clone());
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(100));
                    let error = instagram.connect(&Cancel::default(), &|_| Ok(())).unwrap_err();
                    assert!(format!("{error:#}").contains("already waiting"), "{error:#}");
                    cancel.cancel();
                });
                Ok(())
            }
        };
        let error = instagram.connect(&cancel, &second).unwrap_err();
        assert!(format!("{error:#}").to_lowercase().contains("cancel") || format!("{error:#}").to_lowercase().contains("stopped"), "{error:#}");
    }

    #[test]
    fn nothing_is_waiting_so_the_route_says_so() {
        let fake = FakeMeta::start();
        let page = public(&fake, "web-none").complete_login(&[("code".to_string(), "FAKECODE".to_string())].into());
        assert_eq!((page.status, page.connected), (404, false));
    }

    #[test]
    fn plain_http_on_another_machine_is_refused_before_anything_opens_and_says_how_to_get_https() {
        let fake = FakeMeta::start();
        let instagram = web(&fake, "web-http", WebLogin { public_url: Some("http://macmini.tail793269.ts.net:47820/".into()), trust_proxy: false, port: 47830 });
        let opened = Arc::new(Mutex::new(false));
        let flag = opened.clone();
        let error = instagram.connect(&Cancel::default(), &move |_| { *flag.lock().unwrap() = true; Ok(()) }).unwrap_err();
        let text = format!("{error:#}");
        assert!(text.contains("only accepts https") && text.contains("--public-url") && text.contains("self-host-https"), "{text}");
        assert!(!*opened.lock().unwrap(), "no browser tab was asked for");
        let status = instagram.status();
        assert!(!status.redirect_ok && status.redirect_problem.is_some() && status.web);
        assert_eq!(status.redirect_url, "http://macmini.tail793269.ts.net:47820/instagram/callback");
        // The Boost login is the same route, so it is refused the same way.
        assert!(instagram.connect_for_ads(&Cancel::default(), &|_| Ok(())).is_err());
    }

    #[test]
    fn the_redirect_address_comes_from_public_url_or_a_trusted_proxy_or_is_localhost() {
        let fake = FakeMeta::start();
        let with = |name: &str, public_url: Option<&str>, trust_proxy: bool| web(&fake, name, WebLogin { public_url: public_url.map(str::to_string), trust_proxy, port: 47830 });
        // --public-url wins, with or without a trailing slash, over anything a request says.
        let a = with("d1", Some("https://a.example.com/"), true);
        a.note_origin("https://evil.example", true);
        assert_eq!(a.redirect_url(), "https://a.example.com/instagram/callback");
        assert!(a.redirect_check().is_ok());
        // Without it, behind a trusted proxy: the request's own https address.
        let b = with("d2", None, true);
        b.note_origin("https://host.tail1.ts.net", true);
        assert_eq!(b.redirect_url(), "https://host.tail1.ts.net/instagram/callback");
        assert!(b.redirect_check().is_ok());
        // ...and its http address is refused.
        b.note_origin("http://host.tail1.ts.net:47820", true);
        assert!(b.redirect_check().unwrap_err().message.contains("only accepts https"));
        // Not trusted: what the request says is not believed.
        let c = with("d3", None, false);
        c.note_origin("https://evil.example", false);
        assert_eq!(c.redirect_url(), "http://localhost:47830/instagram/callback");
        assert!(c.redirect_check().is_err(), "a browser on another machine would be sent to its own localhost");
        // On this machine: fine.
        c.note_origin("http://127.0.0.1:47830", false);
        assert!(c.redirect_check().is_ok());
        c.note_origin("http://localhost:47830", false);
        assert!(c.redirect_check().is_ok());
        // The desktop app keeps its own listener and address.
        let desktop = instagram(&fake, "d4");
        assert!(desktop.redirect_url().starts_with("http://localhost:") && desktop.redirect_check().is_ok() && !desktop.status().web);
    }
}
