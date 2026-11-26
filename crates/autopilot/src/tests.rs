//! The behaviours that matter, run against a fake Telegram and a fake Graph API (real HTTP on local ports), a fake engine and a controllable
//! clock in Kolkata time: the owner lock, a link becoming clips, approving and scheduling, posting (practice mode), restarts, double posts,
//! retries and failures.

use std::sync::Arc;

use serde_json::json;

use crate::engine::Phase;
use crate::ig::{DryRun, Failure};
use crate::queue;
use crate::store::{Phase as PostPhase, PostState, Store};
use crate::telegram::Telegram;
use crate::testkit::*;

const LINK: &str = "https://www.youtube.com/watch?v=abc123";

/// Sends a link, presses Start and lets the engine finish, so that the clips are in the chat.
fn clips_in_chat(h: &Harness) {
    h.say(&format!("podcast {LINK}"));
    h.press("go:1");
    h.engine.progress_script(vec![running("downloading the video (20%)"), done()]);
    for _ in 0..3 {
        h.jobs();
    }
}

fn texts_with(h: &Harness, needle: &str) -> usize {
    h.tg.texts().iter().filter(|text| text.contains(needle)).count()
}

// ---- the owner lock

#[test]
fn only_the_one_who_types_the_code_can_use_the_bot_and_everyone_else_is_ignored() {
    let h = Harness::with("lock", Box::new(DryRun), false);
    let stranger = 999;
    // Nobody has paired yet: a stranger's words get no answer, and no code is made.
    h.tg.text_from(stranger, "hello");
    h.tg.text_from(stranger, LINK);
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    assert_eq!(h.tg.count(), 0);
    assert_eq!(h.ctx.store.get("pairing"), None);
    // /start makes a code, which is stored for the Mac mini (and printed there), never sent to the chat.
    h.tg.text_from(OWNER, "/start");
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    let saved = h.ctx.store.get("pairing").expect("a pairing code");
    let code = saved.split('|').next().unwrap().to_string();
    assert_eq!(code.len(), 8);
    assert!(h.tg.texts().iter().all(|text| !text.contains(&code)), "the code must not go to the chat");
    // A wrong code does not pair; the right one does.
    h.tg.text_from(OWNER, "ABCDEFGH");
    h.tg.text_from(OWNER, &code.to_lowercase());
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    assert_eq!(h.ctx.store.get("owner").as_deref(), Some("4242"));
    assert_eq!(h.ctx.store.get("pairing"), None, "the code is used once");
    assert!(h.last_text("not the code").is_some());
    assert!(h.last_text("Paired").is_some());
    // From now on a stranger gets nothing, whatever they send or press.
    let before = h.tg.count();
    h.tg.text_from(stranger, "/start");
    h.tg.text_from(stranger, LINK);
    h.tg.text_from(stranger, "/queue");
    h.tg.press_from(stranger, 100, "go:1");
    // The owner in a group chat is not the private chat either.
    h.tg.text_in_group(OWNER, -5000, LINK);
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    assert_eq!(h.tg.count(), before, "strangers and groups are ignored without a word");
    assert!(h.ctx.store.batches_in(&["asking"]).unwrap().is_empty());
    // The owner is heard.
    h.say(LINK);
    assert!(h.last_text("Here is what I understood").is_some());
}

#[test]
fn a_code_cannot_be_guessed_by_trying_again_and_again() {
    let h = Harness::with("guess", Box::new(DryRun), false);
    h.tg.text_from(OWNER, "/start");
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    let code = h.ctx.store.get("pairing").unwrap().split('|').next().unwrap().to_string();
    for _ in 0..5 {
        h.tg.text_from(777, "WRONGONE");
    }
    h.tg.text_from(777, &code);
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    assert_eq!(h.ctx.store.get("owner"), None, "five wrong tries lock that person out, even with the right code");
    // Someone else who knows the code (the real owner) still can.
    h.tg.text_from(OWNER, &code);
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    assert_eq!(h.ctx.store.get("owner").as_deref(), Some("4242"));
}

#[test]
fn an_owner_given_in_the_settings_needs_no_pairing_and_nobody_else_can_start_one() {
    let h = Harness::with("configured", Box::new(DryRun), true);
    h.tg.text_from(5, "/start");
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    assert_eq!(h.tg.count(), 0);
    assert_eq!(h.ctx.store.get("pairing"), None);
}

// ---- link to clips

#[test]
fn a_link_becomes_clips_in_telegram_with_buttons_and_nothing_floods() {
    let h = Harness::new("flow");
    h.say(&format!("gaming {LINK} shorts only 5 clips hindi"));
    let confirm = h.tg.log().pop().unwrap();
    assert!(confirm.text.contains("Kind: Gaming") && confirm.text.contains("short ones") && confirm.text.contains("5 clips") && confirm.text.contains("Hindi"), "{}", confirm.text);
    assert!(confirm.text.contains("youtube.com/watch?v=abc123"));
    let data: Vec<_> = confirm.buttons.iter().map(|(_, data)| data.as_str()).collect();
    assert_eq!(data, ["k:1:podcast", "k:1:gaming", "l:1:short", "l:1:long", "l:1:both", "go:1", "x:1"], "one page: no page buttons");
    // Change the length, then start.
    h.press("l:1:both");
    assert!(h.tg.current(confirm.message_id).unwrap().0.contains("short and long"));
    h.press("go:1");
    let find = h.engine.finds.lock().unwrap().pop().unwrap();
    assert_eq!((find.kind.as_str(), find.lengths.as_str(), find.count, find.language.as_deref()), ("gaming", "both", Some(5), Some("hi")));
    // The progress is one message, edited as stages pass.
    h.engine.progress_script(vec![running("downloading the video (20%)"), running("writing down what is said"), running("making clip 1 of 2"), done()]);
    for _ in 0..5 {
        h.jobs();
    }
    let edits = h.tg.log().iter().filter(|sent| sent.method == "editMessageText" && sent.message_id == confirm.message_id).count();
    assert!(edits <= 4, "the progress is not a flood of edits: {edits}");
    // Two clips came, best first: each is a video and then a card replying to it.
    let log = h.tg.log();
    let videos: Vec<_> = log.iter().filter(|sent| sent.method == "sendVideo").collect();
    assert_eq!(videos.len(), 2);
    assert_eq!(videos[0].video_bytes, 2048);
    assert!(videos[0].text.contains("Why sleep matters") && videos[0].text.contains("8.7") && videos[0].text.contains("Banger") && videos[0].text.contains("0:31"), "{}", videos[0].text);
    let card = log.iter().find(|sent| sent.method == "sendMessage" && sent.text.contains("Caption for Why sleep matters")).unwrap();
    assert_eq!(card.reply_to, Some(videos[0].message_id));
    assert!(card.text.contains("Caption for Why sleep matters #fun #clip") && card.text.contains("Page: Practice"));
    let data: Vec<_> = card.buttons.iter().map(|(_, data)| data.as_str()).collect();
    assert_eq!(data, ["n:1", "s:1", "sk:1", "ec:1"], "post now, schedule, skip, edit caption; no page button with one page");
    assert!(h.tg.current(confirm.message_id).unwrap().0.contains("2 clips ready"));
    assert_eq!(h.engine.exports.lock().unwrap().len(), 1, "the finished videos are made once");
    assert!(h.tg.log().iter().all(|sent| sent.chat == OWNER), "everything goes to the owner and nobody else");
}

#[test]
fn several_links_queue_each_with_its_own_confirmation() {
    let h = Harness::new("several");
    h.say(LINK);
    h.say("https://youtu.be/second");
    assert_eq!(h.ctx.store.batches_in(&["asking"]).unwrap().len(), 2);
    h.press("go:2");
    assert_eq!(h.ctx.store.batch(1).unwrap().unwrap().state, "asking");
    assert_eq!(h.ctx.store.batch(2).unwrap().unwrap().state, "running");
    h.press("go:1");
    assert_eq!(h.engine.finds.lock().unwrap().len(), 2);
}

#[test]
fn a_link_the_engine_refuses_says_why_in_plain_words_and_nothing_starts() {
    let h = Harness::new("refuse");
    *h.engine.refuse.lock().unwrap() = Some("That video is already being worked on.".into());
    h.say(LINK);
    h.press("go:1");
    assert!(h.last_text("could not start").unwrap().contains("already being worked on"));
    assert_eq!(h.ctx.store.batch(1).unwrap().unwrap().state, "asking");
}

#[test]
fn a_failed_job_is_reported_not_swallowed() {
    let h = Harness::new("jobfail");
    h.say(LINK);
    h.press("go:1");
    h.engine.progress_script(vec![Progress { phase: Phase::Failed("The video is private.".into()), text: String::new(), title: None, video_key: None }]);
    h.jobs();
    let message = h.tg.current(100).unwrap().0;
    assert!(message.contains("could not make clips") && message.contains("The video is private."), "{message}");
    assert_eq!(h.ctx.store.batch(1).unwrap().unwrap().state, "failed");
}

use crate::engine::Progress;

// ---- approve, schedule, post

#[test]
fn approve_schedule_in_kolkata_time_and_post_at_that_time_in_practice_mode() {
    let h = Harness::new("schedule");
    clips_in_chat(&h);
    // Schedule: the quick times, today 6 pm among them.
    h.press("s:1");
    let (_, buttons) = h.tg.current(h.tg.message_with_button("ty:1").unwrap()).unwrap();
    let labels: Vec<_> = buttons.iter().map(|(label, _)| label.as_str()).collect();
    assert_eq!(&labels[..4], ["In 1 hour", "Today 6 pm", "Today 9 pm", "Tomorrow 9 am"]);
    let nine = START + 6 * 3600;
    h.press(&format!("t:1:{nine}"));
    let echo = h.last_text("will be posted").unwrap();
    assert!(echo.contains("today, Fri 27 Nov, 9:00 PM IST"), "{echo}");
    let post = h.ctx.store.post_for(1, "Practice").unwrap().unwrap();
    assert_eq!((post.state, post.scheduled_at), (PostState::Scheduled, nine));
    // Not yet.
    h.advance(3600);
    h.post_round();
    assert_eq!(h.ctx.store.post(post.id).unwrap().unwrap().state, PostState::Scheduled);
    // At 9 pm it is posted, and the founder is told (it was only a practice).
    h.advance(5 * 3600);
    h.post_round();
    assert_eq!(h.ctx.store.post(post.id).unwrap().unwrap().state, PostState::Posted);
    assert!(h.last_text("Practice run").unwrap().contains("Why sleep matters"));
    assert!(h.tg.current(h.ctx.store.clip(1).unwrap().unwrap().msg_id.unwrap()).unwrap().0.contains("Practice run"));
    // The other clip: a time typed in words, echoed back exactly.
    h.press("s:2");
    h.press("ty:2");
    h.say("tomorrow 7:30pm");
    let echo = h.last_text("The hot take").unwrap();
    assert!(echo.contains("tomorrow, Sat 28 Nov, 7:30 PM IST"), "{echo}");
    // A time that cannot be read is said so, and the question stays open.
    h.press("s:2");
    h.press("ty:2");
    h.say("whenever you like");
    assert!(h.last_text("could not read").is_some());
    h.say("in 3 hours");
    assert!(h.last_text("will be posted").unwrap().contains("tomorrow, Sat 28 Nov, 12:00 AM IST"), "three hours after 9 pm: {:?}", h.last_text("will be posted"));
}

#[test]
fn post_now_posts_on_the_next_round_and_a_second_press_never_posts_twice() {
    let script = ScriptedPublisher::new(vec![]);
    let h = Harness::with("postnow", Box::new(SharedPublisher(script.clone())), true);
    clips_in_chat(&h);
    h.press("n:1");
    // A second tap on the same button (it was on the screen already) lands after the first.
    let card = h.ctx.store.clip(1).unwrap().unwrap().msg_id.unwrap();
    h.tg.press_from(OWNER, card, "n:1");
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    h.post_round();
    h.post_round();
    assert_eq!(script.calls(), 1);
    let message = h.last_text("Posted to Practice").unwrap();
    assert!(message.contains("https://www.instagram.com/reel/SCRIPTED/"), "{message}");
    // A button on an old message, pressed again after it went out.
    h.tg.press_from(OWNER, card, "n:1");
    h.tg.press_from(OWNER, card, "s:1");
    crate::bot::poll_once(&h.ctx, 0).unwrap();
    h.post_round();
    assert_eq!(script.calls(), 1, "never posted twice");
    assert!(h.last_text("will not post it twice").is_some());
}

#[test]
fn two_rounds_at_the_same_moment_post_once() {
    let script = Arc::new(ScriptedPublisher { pause: std::time::Duration::from_millis(300), ..Arc::try_unwrap(ScriptedPublisher::new(vec![])).ok().unwrap() });
    let h = Harness::with("race", Box::new(SharedPublisher(script.clone())), true);
    clips_in_chat(&h);
    h.press("n:1");
    let (a, b) = (h.ctx.clone(), h.ctx.clone());
    let first = std::thread::spawn(move || queue::tick(&a).unwrap());
    let second = std::thread::spawn(move || queue::tick(&b).unwrap());
    first.join().unwrap();
    second.join().unwrap();
    assert_eq!(script.calls(), 1);
}

#[test]
fn skip_undo_and_cancel_work_and_the_queue_shows_what_waits() {
    let h = Harness::new("queue");
    clips_in_chat(&h);
    h.press("sk:2");
    assert_eq!(h.ctx.store.clip(2).unwrap().unwrap().state, "skipped");
    assert!(h.tg.current(h.ctx.store.clip(2).unwrap().unwrap().msg_id.unwrap()).unwrap().0.contains("Skipped"));
    h.press("uc:2");
    assert_eq!(h.ctx.store.clip(2).unwrap().unwrap().state, "new");
    h.press("s:1");
    h.press("ty:1");
    h.say("tomorrow 9am");
    h.say("/queue");
    let queue = h.last_text("Waiting to be posted").unwrap();
    assert!(queue.contains("Why sleep matters → Practice") && queue.contains("tomorrow, Sat 28 Nov, 9:00 AM IST"), "{queue}");
    h.press("qc:1");
    assert!(h.tg.current(h.tg.log().iter().rev().find(|s| s.text.contains("Cancelled")).unwrap().message_id).unwrap().0.contains("Cancelled"));
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::Cancelled);
    h.advance(24 * 3600);
    h.post_round();
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::Cancelled, "a cancelled post is never posted");
    h.say("/queue");
    assert!(h.last_text("Nothing is waiting").is_some());
}

#[test]
fn approved_clips_can_be_spaced_out_every_few_hours() {
    let h = Harness::new("spread");
    clips_in_chat(&h);
    for id in [1, 2] {
        h.press(&format!("s:{id}"));
        h.press(&format!("a:{id}"));
        assert_eq!(h.ctx.store.clip(id).unwrap().unwrap().state, "approved");
    }
    h.say("/approved");
    assert!(h.last_text("2 approved clips").is_some());
    h.say("post all approved every 3 hours starting tomorrow 9am");
    let echo = h.last_text("2 clips queued").unwrap();
    assert!(echo.contains("Sat 28 Nov, 9:00 AM IST") && echo.contains("Sat 28 Nov, 12:00 PM IST"), "{echo}");
    let first = h.ctx.store.post_for(1, "Practice").unwrap().unwrap().scheduled_at;
    let second = h.ctx.store.post_for(2, "Practice").unwrap().unwrap().scheduled_at;
    assert_eq!(second - first, 3 * 3600);
    // And with the button: the first goes right now.
    let h = Harness::new("spread-button");
    clips_in_chat(&h);
    for id in [1, 2] {
        h.press(&format!("s:{id}"));
        h.press(&format!("a:{id}"));
    }
    h.say("/approved");
    h.press("sp:2");
    let first = h.ctx.store.post_for(1, "Practice").unwrap().unwrap().scheduled_at;
    assert_eq!(first, START);
    assert_eq!(h.ctx.store.post_for(2, "Practice").unwrap().unwrap().scheduled_at, START + 2 * 3600);
}

#[test]
fn a_caption_can_be_replaced_with_the_next_message() {
    let h = Harness::new("caption");
    clips_in_chat(&h);
    h.press("ec:1");
    h.say("My own caption #podcast");
    assert_eq!(h.ctx.store.clip(1).unwrap().unwrap().caption, "My own caption #podcast");
    assert!(h.tg.current(h.ctx.store.clip(1).unwrap().unwrap().msg_id.unwrap()).unwrap().0.contains("My own caption #podcast"));
    // Too long for Instagram: refused, and the question stays open.
    h.press("ec:1");
    h.say(&"x".repeat(2300));
    assert!(h.last_text("2300 characters").is_some());
    assert_eq!(h.ctx.store.clip(1).unwrap().unwrap().caption, "My own caption #podcast");
    h.say("/cancel");
    h.say("a new idea https://youtu.be/zzz");
    assert!(h.last_text("Here is what I understood").is_some(), "after /cancel a link is a link again");
}

#[test]
fn with_several_pages_the_kind_picks_the_page_and_a_clip_can_change_page() {
    let secrets = crate::secrets::Secrets::in_memory();
    let h = Harness::with("pages", Box::new(DryRun), true);
    crate::accounts::save(&h.ctx.store, &secrets, "Podcast Page", "podcast", "17841400000001", None, "TOKENPODCAST123", None).unwrap();
    crate::accounts::save(&h.ctx.store, &secrets, "Gamer", "gaming", "17841400000002", None, "TOKENGAMER12345", None).unwrap();
    crate::bot::startup(&h.ctx).unwrap();
    let names: Vec<_> = h.ctx.store.accounts().unwrap().into_iter().map(|account| account.name).collect();
    assert_eq!(names, ["Podcast Page", "Gamer"], "the practice page is put away once a real page exists");
    h.say(&format!("gaming {LINK}"));
    assert!(h.tg.current(100).unwrap().0.contains("Post to: Gamer"));
    h.press("k:1:podcast");
    assert!(h.tg.current(100).unwrap().0.contains("Post to: Podcast Page"), "the kind picks the page again");
    h.press("p:1:1");
    h.press("k:1:podcast");
    assert!(h.tg.current(100).unwrap().0.contains("Post to: Gamer"), "a page that was chosen stays");
    h.press("go:1");
    h.engine.progress_script(vec![done()]);
    for _ in 0..3 {
        h.jobs();
    }
    let card = h.ctx.store.clip(1).unwrap().unwrap();
    assert_eq!(card.account.as_deref(), Some("Gamer"));
    h.press("pg:1");
    h.press("cp:1:0");
    assert_eq!(h.ctx.store.clip(1).unwrap().unwrap().account.as_deref(), Some("Podcast Page"));
    assert!(h.tg.current(card.msg_id.unwrap()).unwrap().1.iter().any(|(_, data)| data == "pg:1"), "Change page is offered when there is more than one page");
}

// ---- retries and failures

fn temporary(why: &str) -> Step {
    Step::Fail(Failure::Temporary { message: why.into(), retry_after: None })
}

fn failing_harness(name: &str, steps: Vec<Step>) -> (Harness, Arc<ScriptedPublisher>) {
    let script = ScriptedPublisher::new(steps);
    let h = Harness::with(name, Box::new(SharedPublisher(script.clone())), true);
    clips_in_chat(&h);
    h.press("n:1");
    (h, script)
}

#[test]
fn temporary_trouble_is_retried_with_growing_waits_and_the_upload_is_carried_on() {
    let (h, script) = failing_harness("retry", vec![temporary("Instagram had a problem on its side."), temporary("Instagram had a problem on its side."), Step::Ok]);
    h.post_round();
    let post = h.ctx.store.post(1).unwrap().unwrap();
    assert_eq!((post.state, post.attempts, post.next_attempt_at), (PostState::Scheduled, 1, START + 60));
    assert!(h.last_text("did not go out").unwrap().contains("try again in a minute"));
    h.advance(30);
    h.post_round();
    assert_eq!(script.calls(), 1, "not before the wait is over");
    h.advance(31);
    h.post_round();
    let post = h.ctx.store.post(1).unwrap().unwrap();
    assert_eq!((post.attempts, post.next_attempt_at), (2, START + 61 + 300));
    assert_eq!(texts_with(&h, "did not go out"), 1, "the trouble is said once, not at every try");
    h.advance(301);
    h.post_round();
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
    assert!(h.last_text("Posted to Practice").is_some());
    let calls = script.calls.lock().unwrap().clone();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[1].1.as_deref(), Some("CONTAINER-S"), "the upload that was made is carried on with");
    assert_eq!(queue::backoff(1), 60);
    assert_eq!(queue::backoff(5), 7200);
    assert_eq!(queue::backoff(50), 7200);
}

#[test]
fn after_six_failed_tries_it_gives_up_says_so_and_offers_try_again() {
    let (h, script) = failing_harness("giveup", (0..6).map(|_| temporary("Instagram had a problem on its side.")).collect());
    for _ in 0..8 {
        h.post_round();
        h.advance(3 * 3600);
    }
    assert_eq!(script.calls(), 6);
    let post = h.ctx.store.post(1).unwrap().unwrap();
    assert_eq!(post.state, PostState::Failed);
    let message = h.last_text("could not be posted").unwrap();
    assert!(message.contains("I tried 6 times"), "{message}");
    // Try again works (the script is out of failures now).
    h.press("pt:1");
    h.post_round();
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
}

#[test]
fn a_failure_that_will_not_pass_is_explained_in_plain_words_and_not_retried() {
    let (h, script) = failing_harness("permanent", vec![Step::Fail(Failure::Permanent("Instagram does not accept this video's format.".into()))]);
    h.post_round();
    h.advance(10 * 3600);
    h.post_round();
    assert_eq!(script.calls(), 1);
    let sent = h.tg.log().into_iter().rev().find(|sent| sent.text.contains("could not be posted")).unwrap();
    assert!(sent.text.contains("does not accept this video's format") && sent.text.contains("Practice"), "{}", sent.text);
    assert!(sent.buttons.iter().any(|(_, data)| data == "pt:1") && sent.buttons.iter().any(|(_, data)| data == "ps:1"));
    h.press("ps:1");
    assert_eq!(h.ctx.store.clip(1).unwrap().unwrap().state, "skipped");
}

#[test]
fn a_login_that_stopped_working_says_how_to_connect_it_again() {
    let (h, _) = failing_harness("login", vec![Step::Fail(Failure::Login("Instagram says this page's login is no longer valid.".into()))]);
    h.post_round();
    let message = h.last_text("could not be posted").unwrap();
    assert!(message.contains("no longer valid") && message.contains("accounts add"), "{message}");
}

#[test]
fn when_it_cannot_be_known_whether_it_went_out_nothing_is_posted_again_without_asking() {
    let (h, script) = failing_harness("unsure", vec![Step::Fail(Failure::Unsure("The answer to \"publish\" was lost, so I cannot tell whether it went out.".into()))]);
    h.post_round();
    h.advance(24 * 3600);
    h.post_round();
    assert_eq!(script.calls(), 1, "no blind retry");
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::NeedsDecision);
    let sent = h.tg.log().into_iter().rev().find(|sent| sent.text.contains("cannot tell")).unwrap();
    let data: Vec<_> = sent.buttons.iter().map(|(_, data)| data.as_str()).collect();
    assert_eq!(data, ["pm:1", "pt:1", "ps:1"]);
    h.press("pm:1");
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
    assert_eq!(script.calls(), 1);
}

#[test]
fn a_post_that_is_a_little_late_goes_out_but_one_that_is_very_late_is_asked_about() {
    let h = Harness::new("late");
    clips_in_chat(&h);
    // 6 pm today; the Mac wakes at 7 pm: one hour late is fine.
    let six = START + 3 * 3600;
    h.press("s:1");
    h.press(&format!("t:1:{six}"));
    h.advance(4 * 3600);
    h.post_round();
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
    // 9 pm tomorrow morning...: the Mac wakes three hours late: ask.
    let h = Harness::with("late2", Box::new(SharedPublisher(ScriptedPublisher::new(vec![]))), true);
    clips_in_chat(&h);
    h.press("s:1");
    h.press(&format!("t:1:{six}"));
    h.advance(6 * 3600);
    h.post_round();
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::NeedsDecision);
    let sent = h.tg.log().into_iter().rev().find(|sent| sent.text.contains("was meant to go out")).unwrap();
    assert!(sent.text.contains("6:00 PM IST") && sent.text.contains("3 hours ago"), "{}", sent.text);
    h.post_round();
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::NeedsDecision, "it waits for the answer");
    h.press("pn:1");
    h.post_round();
    assert_eq!(h.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
}

#[test]
fn a_message_that_cannot_be_sent_now_is_kept_and_sent_when_telegram_is_back() {
    let h = Harness::new("outbox");
    h.tg.fail_next(502, json!({"ok": false, "error_code": 502, "description": "Bad Gateway"}));
    h.ctx.say("Something to tell you", None);
    assert_eq!(h.ctx.store.unsent(None).unwrap().len(), 1);
    h.ctx.send_unsent(None);
    assert!(h.ctx.store.unsent(None).unwrap().is_empty());
    assert_eq!(texts_with(&h, "Something to tell you"), 1);
}

// ---- restarts

/// The same memory, Telegram and files, in a new process.
fn restart(h: &Harness, publisher: Box<dyn crate::ig::Publisher>) -> Harness {
    let store = Store::open(&h.dir.join("autopilot.db")).unwrap();
    let config = crate::config::Config { owner_user_id: Some(OWNER), ..Default::default() };
    let mut ctx = crate::app::Ctx::new(store, Telegram::new(&h.tg.base, TOKEN), Box::new(SharedEngine(h.engine.clone())), publisher, config).unwrap();
    let clock = h.clock.clone();
    ctx.clock = Box::new(move || clock.load(std::sync::atomic::Ordering::SeqCst));
    Harness { ctx: Arc::new(ctx), tg: h.tg.clone(), clock: h.clock.clone(), engine: h.engine.clone(), dir: h.dir.clone() }
}

#[test]
fn what_was_scheduled_is_still_posted_after_a_restart() {
    let h = Harness::new("restart");
    clips_in_chat(&h);
    h.press("s:1");
    h.press(&format!("t:1:{}", START + 3600));
    let script = ScriptedPublisher::new(vec![]);
    let again = restart(&h, Box::new(SharedPublisher(script.clone())));
    crate::bot::startup(&again.ctx).unwrap();
    queue::recover(&again.ctx).unwrap();
    again.post_round();
    assert_eq!(script.calls(), 0, "not due yet");
    again.advance(3601);
    again.post_round();
    assert_eq!(script.calls(), 1);
    assert_eq!(again.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
    // And buttons keep working after a restart.
    again.press("s:2");
}

#[test]
fn a_post_cut_short_before_publish_is_tried_again_with_its_upload() {
    let h = Harness::new("cut-early");
    clips_in_chat(&h);
    h.press("n:1");
    assert!(h.ctx.store.claim(1).unwrap());
    h.ctx.store.set_phase(1, PostPhase::Container, Some("CONTAINER-OLD")).unwrap();
    let script = ScriptedPublisher::new(vec![]);
    let again = restart(&h, Box::new(SharedPublisher(script.clone())));
    queue::recover(&again.ctx).unwrap();
    again.post_round();
    assert_eq!(script.calls.lock().unwrap().clone(), vec![("Practice".to_string(), Some("CONTAINER-OLD".to_string()))]);
    assert_eq!(again.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
}

#[test]
fn a_post_cut_short_during_publish_is_not_posted_again_unless_instagram_says_it_did_not_go_out() {
    // Instagram says it is published: noted, not posted again.
    let h = Harness::new("cut-late");
    clips_in_chat(&h);
    h.press("n:1");
    h.ctx.store.claim(1).unwrap();
    h.ctx.store.set_phase(1, PostPhase::Container, Some("C1")).unwrap();
    h.ctx.store.set_phase(1, PostPhase::Publish, None).unwrap();
    let script = ScriptedPublisher::new(vec![]);
    script.checks.lock().unwrap().push_back(Ok(Some(crate::ig::Published { media_id: "C1".into(), permalink: None, pretend: false })));
    let again = restart(&h, Box::new(SharedPublisher(script.clone())));
    queue::recover(&again.ctx).unwrap();
    again.post_round();
    assert_eq!(script.calls(), 0);
    assert_eq!(again.ctx.store.post(1).unwrap().unwrap().state, PostState::Posted);
    // Instagram cannot say: the founder is asked.
    let h = Harness::new("cut-late2");
    clips_in_chat(&h);
    h.press("n:1");
    h.ctx.store.claim(1).unwrap();
    h.ctx.store.set_phase(1, PostPhase::Container, Some("C1")).unwrap();
    h.ctx.store.set_phase(1, PostPhase::Publish, None).unwrap();
    let script = ScriptedPublisher::new(vec![]);
    script.checks.lock().unwrap().push_back(Err(Failure::Temporary { message: "no answer".into(), retry_after: None }));
    let again = restart(&h, Box::new(SharedPublisher(script.clone())));
    queue::recover(&again.ctx).unwrap();
    again.post_round();
    assert_eq!(script.calls(), 0);
    assert_eq!(again.ctx.store.post(1).unwrap().unwrap().state, PostState::NeedsDecision);
    assert!(again.last_text("restarted while").is_some());
}

#[test]
fn a_link_being_worked_on_carries_on_after_a_restart_and_a_half_sent_batch_does_not_send_twice() {
    let h = Harness::new("restart-jobs");
    h.say(LINK);
    h.press("go:1");
    h.engine.progress_script(vec![running("making clip 1 of 2")]);
    h.jobs();
    let again = restart(&h, Box::new(DryRun));
    again.engine.progress_script(vec![done()]);
    for _ in 0..3 {
        again.jobs();
    }
    assert_eq!(h.tg.log().iter().filter(|sent| sent.method == "sendVideo").count(), 2);
    // A restart in the middle of sending: the first clip is there, the second is not.
    let h = Harness::new("restart-sending");
    h.say(LINK);
    h.press("go:1");
    h.engine.progress_script(vec![done()]);
    h.jobs();
    h.jobs();
    assert_eq!(h.ctx.store.batch(1).unwrap().unwrap().state, "done");
    let videos = |h: &Harness| h.tg.log().iter().filter(|sent| sent.method == "sendVideo").count();
    assert_eq!(videos(&h), 2);
    h.ctx.store.update_clip(2, "msg_id", None::<i64>).unwrap();
    h.ctx.store.update_clip(2, "video_msg_id", None::<i64>).unwrap();
    h.ctx.store.update_batch(1, "state", "sending").unwrap();
    h.jobs();
    assert_eq!(videos(&h), 3, "only the clip that had not been sent is sent");
}

// ---- commands

#[test]
fn the_commands_answer_in_plain_words() {
    let h = Harness::new("commands");
    h.say("/help");
    assert!(h.last_text("video link").is_some());
    h.say("/accounts");
    let text = h.last_text("Pages I can post to").unwrap();
    assert!(text.contains("Practice") && text.contains("No Instagram page is connected yet"), "{text}");
    h.say("/status");
    let text = h.last_text("I am running").unwrap();
    assert!(text.contains("Making clips: nothing right now") && text.contains("Waiting to be posted: 0") && text.contains("IST"), "{text}");
    h.say("hello?");
    assert!(h.last_text("Send me a video link").is_some());
    h.say("/whatever");
    assert!(h.last_text("do not know that one").is_some());
}

// ---- the Telegram client

#[test]
fn telegram_errors_never_carry_the_token() {
    let h = Harness::new("tgerrors");
    let slow_down = json!({"ok": false, "error_code": 429, "description": "Too Many Requests: retry after 0", "parameters": {"retry_after": 0}});
    // One "slow down" is waited out and the message goes.
    h.tg.fail_next(429, slow_down.clone());
    assert!(h.ctx.tg.send(OWNER, "goes after a wait", None).is_ok());
    // Telegram that keeps saying it is an error, with what Telegram said.
    for _ in 0..4 {
        h.tg.fail_next(429, slow_down.clone());
    }
    let error = h.ctx.tg.send(OWNER, "x", None).unwrap_err();
    assert_eq!((error.code, error.retry_after), (Some(429), Some(0)));
    let nowhere = Telegram::new("http://127.0.0.1:1", TOKEN).me().unwrap_err();
    assert!(!nowhere.message.contains("AAFakeToken") && !nowhere.message.contains("123456789"), "{}", nowhere.message);
    assert!(nowhere.message.contains("could not reach Telegram"));
    let wrong = Telegram::new(&h.tg.base, "1:wrong").me().unwrap_err();
    assert_eq!(wrong.code, Some(401));
    assert!(h.tg.refused() >= 1);
}

#[test]
fn a_video_that_is_too_big_for_telegram_is_refused_before_uploading() {
    let h = Harness::new("toobig");
    let file = h.dir.join("big.mp4");
    std::fs::File::create(&file).unwrap().set_len(crate::telegram::UPLOAD_LIMIT + 1).unwrap();
    let error = h.ctx.tg.send_video(OWNER, &file, "x", None, None).unwrap_err();
    assert!(error.to_string().contains("more than Telegram takes"), "{error}");
}

// ---- Instagram, against a fake Graph API

mod graph {
    use super::*;
    use crate::ig::{Graph, GraphSettings, PostJob, Publisher};
    use crate::secrets::Secrets;
    use crate::store::Account;

    const SECRET_TOKEN: &str = "PAGETOKEN-secret-1234567890";

    fn account() -> Account {
        Account { name: "Podcast Page".into(), kind: "podcast".into(), live: true, ig_user_id: Some("17841400000001".into()), page_id: Some("PAGE1".into()), token_expires_at: None, enabled: true }
    }

    fn publisher(fake: &FakeGraph) -> Graph {
        let secrets = Arc::new(Secrets::in_memory());
        secrets.set("ig-Podcast Page", SECRET_TOKEN).unwrap();
        let mut settings = GraphSettings::new("v27.0");
        settings.graph_base = fake.base.clone();
        settings.upload_base = fake.base.clone();
        settings.poll_every = std::time::Duration::from_millis(5);
        settings.poll_for = std::time::Duration::from_millis(300);
        Graph::new(settings, secrets)
    }

    fn post(graph: &Graph, container: Option<&str>, file: &std::path::Path) -> (Result<crate::ig::Published, Failure>, Vec<(PostPhase, Option<String>)>) {
        let seen = std::sync::Mutex::new(Vec::new());
        let progress = |phase: PostPhase, container: Option<&str>| seen.lock().unwrap().push((phase, container.map(str::to_string)));
        let account = account();
        let result = graph.publish(&PostJob { account: &account, file, caption: "A caption #tag", container: container.map(str::to_string), progress: &progress });
        (result, seen.into_inner().unwrap())
    }

    fn video(name: &str) -> std::path::PathBuf {
        let file = scratch(name).join("clip.mp4");
        std::fs::write(&file, vec![1u8; 5000]).unwrap();
        file
    }

    #[test]
    fn the_reels_flow_is_followed_step_by_step_and_the_token_never_goes_in_an_address() {
        let fake = FakeGraph::start();
        fake.statuses(&["IN_PROGRESS", "IN_PROGRESS", "FINISHED"]);
        let graph = publisher(&fake);
        let (result, phases) = post(&graph, None, &video("graph-ok"));
        let published = result.unwrap();
        assert_eq!(published.media_id, "MEDIA1");
        assert_eq!(published.permalink.as_deref(), Some("https://www.instagram.com/reel/TEST123/"));
        assert!(!published.pretend);
        assert_eq!(phases, vec![(PostPhase::Container, Some("CONTAINER1".to_string())), (PostPhase::Publish, None)]);
        let calls = fake.calls();
        let create = &calls[0];
        assert_eq!((create.method.as_str(), create.url.as_str()), ("POST", "/v27.0/17841400000001/media"));
        assert_eq!(create.form["media_type"], "REELS");
        assert_eq!(create.form["upload_type"], "resumable");
        assert_eq!(create.form["caption"], "A caption #tag");
        assert_eq!(create.form["share_to_feed"], "true");
        assert_eq!(create.headers["authorization"], format!("Bearer {SECRET_TOKEN}"));
        let upload = &calls[1];
        assert_eq!(upload.url, "/ig-api-upload/v27.0/CONTAINER1");
        assert_eq!((upload.headers["offset"].as_str(), upload.headers["file_size"].as_str()), ("0", "5000"));
        assert_eq!(upload.body_len, 5000);
        assert_eq!(upload.headers["authorization"], format!("OAuth {SECRET_TOKEN}"));
        assert_eq!(calls.iter().filter(|call| call.url.starts_with("/v27.0/CONTAINER1?fields=status_code")).count(), 3, "it waits until Instagram has processed the video");
        let publish = calls.iter().find(|call| call.url.ends_with("/media_publish")).unwrap();
        assert_eq!(publish.form["creation_id"], "CONTAINER1");
        assert!(calls.iter().all(|call| !call.url.contains(SECRET_TOKEN)), "the token is in headers only");
        assert!(calls.iter().all(|call| call.form.values().all(|value| value != SECRET_TOKEN)));
    }

    #[test]
    fn what_instagram_says_is_sorted_into_what_to_do() {
        let file = video("graph-errors");
        let fake = FakeGraph::start();
        let graph = publisher(&fake);
        fake.create_reply(400, json!({"error": {"message": "Error validating access token", "code": 190, "error_subcode": 463}}));
        assert!(matches!(post(&graph, None, &file).0, Err(Failure::Login(_))));
        fake.create_reply(400, json!({"error": {"message": "x", "code": 352, "error_subcode": 2207026}}));
        assert!(matches!(post(&graph, None, &file).0, Err(Failure::Permanent(message)) if message.contains("format")));
        fake.create_reply(500, json!({"error": {"message": "boom", "code": 2}}));
        assert!(matches!(post(&graph, None, &file).0, Err(Failure::Temporary { .. })));
        fake.create_reply(400, json!({"error": {"message": "x", "code": 4, "error_subcode": 2207051}}));
        assert!(matches!(post(&graph, None, &file).0, Err(Failure::Permanent(message)) if message.contains("restricted")));
        // A daily limit waits for hours.
        fake.publish_reply(400, json!({"error": {"message": "limit", "code": 9, "error_subcode": 2207042}}));
        let result = post(&graph, None, &file).0;
        assert!(matches!(result, Err(Failure::Temporary { retry_after: Some(10800), .. })), "{result:?}");
        // The video cannot be processed.
        fake.statuses(&["ERROR"]);
        assert!(matches!(post(&graph, None, &file).0, Err(Failure::Permanent(_))));
        // Instagram takes too long.
        fake.statuses(&["IN_PROGRESS"]);
        assert!(matches!(post(&graph, None, &file).0, Err(Failure::Temporary { .. })));
        // The token never shows in what the founder is told.
        assert!(!format!("{:?}", post(&graph, None, &file)).contains(SECRET_TOKEN));
    }

    #[test]
    fn a_lost_answer_to_publish_is_never_retried_blindly() {
        let file = video("graph-unsure");
        let fake = FakeGraph::start();
        fake.statuses(&["FINISHED"]);
        let graph = publisher(&fake);
        fake.publish_reply(500, json!({"error": {"message": "An unknown error occurred", "code": 1}}));
        let (result, phases) = post(&graph, None, &file);
        assert!(matches!(result, Err(Failure::Unsure(_))), "{result:?}");
        assert_eq!(phases.last().unwrap().0, PostPhase::Publish);
        assert_eq!(fake.publishes(), 1);
        // The next try carries on with the same container, and finds it was published: no second post.
        fake.statuses(&["PUBLISHED"]);
        let (again, _) = post(&graph, Some("CONTAINER1"), &file);
        assert_eq!(again.unwrap().media_id, "CONTAINER1");
        assert_eq!(fake.publishes(), 1, "publish was not asked for again");
        assert_eq!(fake.calls().iter().filter(|call| call.url.ends_with("/media")).count(), 1, "and no new container was made");
        // `check` (after a restart) says the same.
        assert!(graph.check(&account(), "CONTAINER1").unwrap().is_some());
        fake.statuses(&["FINISHED"]);
        assert!(graph.check(&account(), "CONTAINER1").unwrap().is_none());
    }

    #[test]
    fn a_container_that_expired_is_made_again_and_the_login_is_checked_by_name() {
        let file = video("graph-expired");
        let fake = FakeGraph::start();
        fake.statuses(&["EXPIRED", "FINISHED"]);
        let graph = publisher(&fake);
        let (result, _) = post(&graph, Some("CONTAINER-OLD"), &file);
        assert!(result.is_ok());
        assert_eq!(fake.calls().iter().filter(|call| call.url.ends_with("/media")).count(), 1, "a new container replaced the old one");
        assert_eq!(graph.who(&account()).unwrap(), "podcastpage");
    }

    #[test]
    fn a_caption_that_is_too_long_never_reaches_instagram() {
        let fake = FakeGraph::start();
        let graph = publisher(&fake);
        let account = account();
        let long = "x".repeat(2300);
        let result = graph.publish(&PostJob { account: &account, file: &video("graph-long"), caption: &long, container: None, progress: &|_, _| {} });
        assert!(matches!(result, Err(Failure::Permanent(message)) if message.contains("2300")));
        assert!(fake.calls().is_empty());
    }

    // ---- connecting a page

    fn conversation(lines: &[&str], fake: &FakeGraph, store: &Store, secrets: &Arc<Secrets>, config: &mut crate::config::Config, home: &std::path::Path) -> (anyhow::Result<()>, String) {
        let mut settings = GraphSettings::new("v27.0");
        settings.graph_base = fake.base.clone();
        let graph = Graph::new(settings, secrets.clone());
        let mut out = Vec::new();
        let mut prompt = crate::accounts::Prompter { input: std::io::Cursor::new(lines.join("\n") + "\n"), out: &mut out, hide_secrets: false };
        let result = crate::accounts::add(&mut prompt, store, secrets, config, home, &graph);
        (result, String::from_utf8(out).unwrap())
    }

    #[test]
    fn a_page_is_connected_from_a_pasted_login_without_showing_any_secret() {
        let fake = FakeGraph::start();
        let home = scratch("accounts-add");
        let store = Store::in_memory().unwrap();
        store.add_account(&Account { name: "Practice".into(), kind: "podcast".into(), live: false, ig_user_id: None, page_id: None, token_expires_at: None, enabled: true }).unwrap();
        let secrets = Arc::new(Secrets::in_memory());
        let mut config = crate::config::Config::default();
        let (result, shown) = conversation(&["1", "APP123", "APPSECRET-abcdefgh", "SHORTUSERTOKEN-abcdefgh", "9", "2", "Gamer", "gaming", "n"], &fake, &store, &secrets, &mut config, &home);
        result.unwrap();
        let account = store.account("Gamer").unwrap().unwrap();
        assert_eq!((account.kind.as_str(), account.ig_user_id.as_deref(), account.page_id.as_deref(), account.live), ("gaming", Some("17841400000002"), Some("PAGE2"), true));
        assert_eq!(secrets.get("ig-Gamer").as_deref(), Some("PAGETOKEN2xxxxxxxxxxxxxxxx"), "the page's own token (which does not expire) is kept");
        assert_eq!(secrets.get(crate::secrets::META_APP_SECRET_ACCOUNT).as_deref(), Some("APPSECRET-abcdefgh"));
        assert_eq!(config.meta_app_id.as_deref(), Some("APP123"));
        assert_eq!(crate::config::Config::load(&home).meta_app_id.as_deref(), Some("APP123"));
        assert!(shown.contains("Podcast FB Page") && shown.contains("@gamingpage") && shown.contains("Connected: \"Gamer\" is Instagram @gamingpage"), "{shown}");
        assert!(shown.contains("That is not one of the numbers"));
        assert!(!shown.contains("PAGETOKEN") && !shown.contains("APPSECRET") && !shown.contains("SHORTUSER"), "no secret is printed");
        assert!(!store.account("Practice").unwrap().unwrap().enabled, "the practice page is put away");
        // The long login came from exchanging the pasted one with the app's id and secret.
        let exchange = fake.calls().into_iter().find(|call| call.url.contains("oauth/access_token")).unwrap();
        assert!(exchange.url.contains("grant_type=fb_exchange_token") && exchange.url.contains("client_id=APP123"));
    }

    #[test]
    fn a_page_can_also_be_connected_from_its_own_token() {
        let fake = FakeGraph::start();
        let home = scratch("accounts-add2");
        let store = Store::in_memory().unwrap();
        let secrets = Arc::new(Secrets::in_memory());
        let mut config = crate::config::Config::default();
        let (result, shown) = conversation(&["2", "Podcast Page", "podcast", "17841400000001", "", "OWNPAGETOKEN-abcdefghij"], &fake, &store, &secrets, &mut config, &home);
        result.unwrap();
        assert_eq!(secrets.get("ig-Podcast Page").as_deref(), Some("OWNPAGETOKEN-abcdefghij"));
        assert!(shown.contains("@podcastpage") && !shown.contains("OWNPAGETOKEN"));
        // A name with a colon is refused (it would break a button).
        let (result, _) = conversation(&["2", "Bad:Name"], &fake, &store, &secrets, &mut config, &home);
        assert!(result.is_err());
    }
}

// ---- settings

#[test]
fn settings_are_saved_checked_and_read_back() {
    let home = scratch("config");
    let mut config = crate::config::Config::load(&home);
    assert_eq!((config.timezone.as_str(), config.late_hours), ("Asia/Kolkata", 2.0));
    config.set("timezone", "Europe/London").unwrap();
    config.set("late_hours", "1.5").unwrap();
    config.save(&home).unwrap();
    let again = crate::config::Config::load(&home);
    assert_eq!((again.timezone.as_str(), again.late_seconds()), ("Europe/London", 5400));
    assert!(config.set("timezone", "Mars/Olympus").is_err());
    assert!(config.set("nonsense", "1").is_err());
}

// ---- the real engine (run by hand: `AUTOPILOT_E2E_VIDEO=/path/video.mp4 cargo test -p clipkit-autopilot real_engine -- --ignored --nocapture`)

/// Makes real clips of a real video with the real engine (Deepgram or a local model, Claude Code, ffmpeg), sends them to the fake Telegram,
/// approves one and posts it with the practice publisher. Takes minutes and uses the person's own keys, so it only runs when asked for.
#[test]
#[ignore]
fn real_engine_makes_real_clips_that_arrive_in_telegram_and_post_in_practice_mode() {
    let video = std::env::var("AUTOPILOT_E2E_VIDEO").expect("set AUTOPILOT_E2E_VIDEO to a short video file");
    let home = std::env::var("AUTOPILOT_E2E_HOME").map(std::path::PathBuf::from).unwrap_or_else(|_| scratch("e2e-home"));
    std::env::set_var("CLIPKIT_HOME", &home);
    clipkit_engine::paths::private_dir(&home).unwrap();
    let config = crate::config::Config { owner_user_id: Some(OWNER), music_folder: std::env::var("AUTOPILOT_E2E_MUSIC").ok().map(Into::into), ..Default::default() };
    crate::prepare_engine(&config).unwrap();
    let tg = FakeTelegram::start();
    let store = Store::open(&home.join("autopilot.db")).unwrap();
    let engine = crate::engine::RunnerEngine::start().unwrap();
    let ctx = crate::app::Ctx::new(store, Telegram::new(&tg.base, TOKEN), Box::new(engine), Box::new(DryRun), config).unwrap();
    crate::bot::startup(&ctx).unwrap();
    let batch = ctx.store.add_batch(OWNER, &video, "podcast", Some("Practice")).unwrap();
    ctx.store.update_batch(batch, "count", 3).unwrap();
    let message = ctx.tg.send(OWNER, "starting", None).unwrap();
    crate::bot::start(&ctx, OWNER, message, &ctx.store.batch(batch).unwrap().unwrap(), "cb").unwrap();
    let began = std::time::Instant::now();
    loop {
        crate::jobs::tick(&ctx).unwrap();
        let state = ctx.store.batch(batch).unwrap().unwrap();
        println!("[{:>4}s] {}: {}", began.elapsed().as_secs(), state.state, state.progress_text.unwrap_or_default().replace('\n', " | "));
        if state.state == "done" {
            break;
        }
        assert!(!matches!(state.state.as_str(), "failed" | "cancelled"), "the batch ended badly: {:?}", state.error);
        assert!(began.elapsed() < std::time::Duration::from_secs(40 * 60), "took too long");
        std::thread::sleep(std::time::Duration::from_secs(5));
    }
    let clips = ctx.store.clips_of(batch).unwrap();
    println!("{} clips:", clips.len());
    for clip in &clips {
        let size = std::fs::metadata(&clip.file).unwrap().len();
        println!("  {} — {:.1} {} — {:.0}s — {} KB — {}\n    caption: {}", clip.title, clip.score, clip.label, clip.seconds, size / 1024, clip.file, clip.caption.replace('\n', " / "));
    }
    assert!(!clips.is_empty());
    let sent = tg.log();
    let videos: Vec<_> = sent.iter().filter(|sent| sent.method == "sendVideo").collect();
    assert_eq!(videos.len(), clips.len());
    assert!(videos.iter().all(|sent| sent.video_bytes > 50_000), "real videos reached Telegram");
    // Approve the best one and post it now.
    let first = &clips[0];
    let card = first.msg_id.unwrap();
    tg.press_from(OWNER, card, &format!("n:{}", first.id));
    crate::bot::poll_once(&ctx, 0).unwrap();
    crate::queue::tick(&ctx).unwrap();
    let post = ctx.store.post_for(first.id, "Practice").unwrap().unwrap();
    assert_eq!(post.state, PostState::Posted);
    assert!(tg.texts().iter().any(|text| text.contains("Practice run")));
    println!("posted (practice): {}", first.title);
}

// ---- the video files

#[test]
fn a_video_over_telegrams_limit_is_made_smaller_and_a_small_one_is_sent_as_it_is() {
    let Some(ffmpeg) = clipkit_engine::tools::find("ffmpeg") else { return };
    let dir = scratch("media");
    let big = dir.join("big.mp4");
    let made = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=1080x1920:rate=30", "-t", "15", "-c:v", "mjpeg", "-q:v", "1", "-pix_fmt", "yuvj420p"])
        .arg(&big)
        .status()
        .unwrap();
    assert!(made.success());
    assert!(std::fs::metadata(&big).unwrap().len() > crate::telegram::UPLOAD_LIMIT, "the test video is big");
    let sendable = crate::media::for_telegram(&big, 15.0).unwrap();
    assert_ne!(sendable, big);
    assert!(std::fs::metadata(&sendable).unwrap().len() < crate::telegram::UPLOAD_LIMIT);
    let facts = crate::media::probe(&sendable).unwrap();
    assert_eq!((facts.width, facts.height), (1080, 1920));
    assert!((facts.seconds - 15.0).abs() < 0.5);
    // A small file is the file itself.
    let small = dir.join("small.mp4");
    std::fs::write(&small, [1u8; 100]).unwrap();
    assert_eq!(crate::media::for_telegram(&small, 9.0).unwrap(), small);
}
