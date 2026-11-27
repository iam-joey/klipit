//! The conversation: who may talk to the bot, what a link starts, what the buttons under each clip do.
//!
//! Everything said is plain text (no formatting marks), so that nothing a title or a caption contains can break a message. What a button
//! does is in its `callback_data`, a short code and a number: see [`callback`].

use anyhow::{anyhow, Result};

use crate::app::Ctx;
use crate::engine::FindRequest;
use crate::intent;
use crate::store::{Account, Batch, Clip, PostState};
use crate::telegram::{button, Buttons, Callback, Message, Update};
use crate::when;

const PENDING: &str = "pending";
const PAIRING: &str = "pairing";
const PAIRING_LIFE: i64 = 30 * 60;
const PAIRING_TRIES: i64 = 5;
/// The name of the page that only pretends, used until a real one is connected.
pub const PRACTICE: &str = "Practice";

/// What the next message from the founder is for.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Pending {
    /// The next message is a clip's new caption.
    Caption { clip: i64 },
    /// The next message is the time to post a clip.
    Time { clip: i64 },
}

// ---- starting up and listening

/// Makes sure there is always a page to post to: the practice page when no real page is connected, and not when one is.
pub fn startup(ctx: &Ctx) -> Result<()> {
    let accounts = ctx.store.all_accounts()?;
    let has_live = accounts.iter().any(|account| account.live && account.enabled);
    match accounts.iter().find(|account| !account.live) {
        Some(practice) => ctx.store.set_enabled(&practice.name, !has_live)?,
        None if !has_live => ctx.store.add_account(&Account {
            name: PRACTICE.into(),
            kind: "podcast".into(),
            live: false,
            ig_user_id: None,
            page_id: None,
            token_expires_at: None,
            enabled: true,
        })?,
        None => {}
    }
    if ctx.owner().is_none() {
        tracing::info!("no owner yet: send /start to the bot from the Telegram account that will use it");
    }
    Ok(())
}

/// Waits up to `wait` seconds for what is new in Telegram and deals with all of it.
pub fn poll_once(ctx: &Ctx, wait: u64) -> Result<()> {
    let after = ctx.store.get("update_offset").and_then(|text| text.parse().ok()).unwrap_or(0);
    let updates = ctx.tg.updates(after, wait).map_err(|error| anyhow!("{error}"))?;
    for update in updates {
        let id = update.update_id;
        // Written down first: an update that makes this program fail is not handled again and again.
        ctx.store.set("update_offset", &(id + 1).to_string())?;
        if let Err(error) = handle(ctx, &update) {
            tracing::warn!("could not handle an update: {}", crate::log::clean(format!("{error:#}")));
        }
    }
    Ok(())
}

fn random_code() -> String {
    use std::io::Read;
    const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
    let mut bytes = [0u8; 8];
    if std::fs::File::open("/dev/urandom").and_then(|mut file| file.read_exact(&mut bytes)).is_err() {
        // Never a code that can be guessed: without randomness there is no pairing.
        return String::new();
    }
    bytes.iter().map(|byte| LETTERS[*byte as usize % LETTERS.len()] as char).collect()
}

/// Nobody owns the bot yet: `/start` makes a code, shown only on the Mac mini; typing it in the chat makes that person the owner.
fn pairing(ctx: &Ctx, update: &Update, sender: i64) -> Result<()> {
    let Some(message) = &update.message else { return Ok(()) };
    let Some(text) = message.text.as_deref().map(str::trim) else { return Ok(()) };
    let chat = message.chat.id;
    let now = ctx.now();
    if text.starts_with("/start") {
        let code = random_code();
        if code.is_empty() {
            return Err(anyhow!("no randomness for a pairing code"));
        }
        ctx.store.set(PAIRING, &format!("{code}|{}", now + PAIRING_LIFE))?;
        // On the Mac mini only: in the terminal and in the log, never in the chat.
        println!("Pairing code: {code}   (type it in the Telegram chat within 30 minutes)");
        tracing::warn!("pairing code: {code}");
        let _ = ctx.tg.send(chat, "Hello! To be sure this is you, type the pairing code that is shown on the Mac mini (in its terminal, or run: clipkit-autopilot pair).", None);
        return Ok(());
    }
    let Some(saved) = ctx.store.get(PAIRING) else { return Ok(()) };
    let Some((code, until)) = saved.split_once('|') else { return Ok(()) };
    if until.parse::<i64>().unwrap_or(0) < now {
        ctx.store.remove(PAIRING)?;
        return Ok(());
    }
    let tries_key = format!("pairing_tries:{sender}");
    let tries: i64 = ctx.store.get(&tries_key).and_then(|text| text.parse().ok()).unwrap_or(0);
    if tries >= PAIRING_TRIES {
        return Ok(());
    }
    if text.eq_ignore_ascii_case(code) {
        ctx.store.set("owner", &sender.to_string())?;
        ctx.store.remove(PAIRING)?;
        ctx.store.remove(&tries_key)?;
        tracing::info!("paired with the owner");
        let _ = ctx.tg.send(chat, &format!("Paired. I will only ever listen to you.\n\n{HELP}"), None);
    } else {
        ctx.store.set(&tries_key, &(tries + 1).to_string())?;
        let _ = ctx.tg.send(chat, "That is not the code.", None);
    }
    Ok(())
}

/// Deals with one thing sent to the bot. Anyone but the owner is ignored without a word.
pub fn handle(ctx: &Ctx, update: &Update) -> Result<()> {
    let Some(sender) = update.sender() else { return Ok(()) };
    match ctx.owner() {
        Some(owner) if owner == sender => {}
        Some(_) => return Ok(()),
        None => return pairing(ctx, update, sender),
    }
    if let Some(message) = &update.message {
        // Only in the private chat with the owner, never in a group the bot was added to.
        if message.chat.id != sender {
            return Ok(());
        }
        return on_message(ctx, message);
    }
    if let Some(callback) = &update.callback_query {
        if callback.message.as_ref().is_some_and(|message| message.chat.id != sender) {
            return Ok(());
        }
        let outcome = on_callback(ctx, callback);
        if let Err(error) = &outcome {
            ctx.tg.answer(&callback.id, "Something went wrong. Try again.");
            tracing::warn!("a button failed: {}", crate::log::clean(format!("{error:#}")));
        }
        return outcome;
    }
    Ok(())
}

// ---- messages

const HELP: &str = "Send me a video link (YouTube or Twitch), and I will make clips of it. You can add words: gaming, podcast, hindi, shorts only, long, 5 clips.\n\n\
When the clips are ready I send them here. Under each one: Post now, Schedule (pick a time or type it, like \"tomorrow 7:30pm\"), or Skip.\n\n\
/queue — what is waiting to be posted\n/accounts — the Instagram pages\n/status — what I am doing\n/approved — clips you approved without a time\n/cancel — forget what I just asked you for\n/help — this";

fn on_message(ctx: &Ctx, message: &Message) -> Result<()> {
    let chat = message.chat.id;
    let Some(text) = message.text.as_deref().map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(());
    };
    let say = |text: &str| {
        let _ = ctx.tg.send(chat, text, None);
    };
    if let Some(command) = text.strip_prefix('/') {
        let word = command.split([' ', '@']).next().unwrap_or("").to_lowercase();
        match word.as_str() {
            "start" | "help" => say(HELP),
            "queue" => show_queue(ctx, chat),
            "accounts" => say(&accounts_text(ctx)?),
            "status" => say(&status_text(ctx)?),
            "approved" => show_approved(ctx, chat)?,
            "cancel" => {
                ctx.store.remove(PENDING)?;
                say("Okay, forgotten.");
            }
            "pair" => say("Already paired with you."),
            _ => say("I do not know that one. /help shows what I can do."),
        }
        return Ok(());
    }
    // A spacing request works whatever else is going on: "post all approved every 3 hours".
    if let Some((hours, start)) = when::parse_spread(text) {
        let lower = text.to_lowercase();
        if intent::word_in(&lower, &["approved", "all", "everything"]) {
            return spread(ctx, chat, hours, start.as_deref());
        }
    }
    if let Some(pending) = ctx.store.get(PENDING).and_then(|json| serde_json::from_str::<Pending>(&json).ok()) {
        // A bare link starts a new video even in the middle of a question.
        let bare_link = intent::find_link(text).is_some_and(|link| link == text);
        if !bare_link {
            return answer_pending(ctx, chat, pending, text);
        }
        ctx.store.remove(PENDING)?;
    }
    let pages: Vec<String> = ctx.store.accounts()?.into_iter().map(|account| account.name).collect();
    match intent::read(text, &pages) {
        Some(intent) => new_link(ctx, chat, &intent),
        None => {
            say("Send me a video link and I will make clips of it. /help shows everything I can do.");
            Ok(())
        }
    }
}

fn answer_pending(ctx: &Ctx, chat: i64, pending: Pending, text: &str) -> Result<()> {
    match pending {
        Pending::Caption { clip } => {
            let count = text.chars().count();
            if count > crate::ig::CAPTION_LIMIT {
                let _ = ctx.tg.send(chat, &format!("That caption is {count} characters; Instagram takes at most {}. Send a shorter one, or /cancel.", crate::ig::CAPTION_LIMIT), None);
                return Ok(());
            }
            ctx.store.update_clip(clip, "caption", text)?;
            ctx.store.remove(PENDING)?;
            let _ = ctx.tg.send(chat, "Caption changed. It is on the clip above now.", None);
            refresh_card(ctx, clip);
        }
        Pending::Time { clip } => match when::parse(text, ctx.now_local()) {
            Ok(at) => {
                ctx.store.remove(PENDING)?;
                schedule_clip(ctx, clip, at.timestamp(), false)?;
            }
            Err(error) => {
                let _ = ctx.tg.send(chat, &format!("{error}\n(Or /cancel.)"), None);
            }
        },
    }
    Ok(())
}

// ---- a new link

fn default_page(accounts: &[Account], kind: &str) -> Option<String> {
    accounts.iter().find(|account| account.kind == kind).or(accounts.first()).map(|account| account.name.clone())
}

fn new_link(ctx: &Ctx, chat: i64, intent: &intent::Intent) -> Result<()> {
    let accounts = ctx.store.accounts()?;
    let kind = intent.kind.clone().unwrap_or_else(|| "podcast".into());
    let page = intent.page.clone().or_else(|| default_page(&accounts, &kind));
    let id = ctx.store.add_batch(chat, &intent.url, &kind, page.as_deref())?;
    if let Some(lengths) = &intent.lengths {
        ctx.store.update_batch(id, "lengths", lengths)?;
    }
    ctx.store.update_batch(id, "count", intent.count)?;
    ctx.store.update_batch(id, "language", intent.language.as_deref())?;
    ctx.store.update_batch(id, "account_explicit", intent.page.is_some())?;
    let batch = ctx.store.batch(id)?.ok_or_else(|| anyhow!("the batch just made is gone"))?;
    let message = ctx.tg.send(chat, &confirm_text(&batch), Some(&confirm_buttons(ctx, &batch)?)).map_err(|error| anyhow!("{error}"))?;
    ctx.store.update_batch(id, "confirm_msg_id", message)?;
    Ok(())
}

/// A link as it is shown: the site and the start of the path, never the whole address.
pub fn short_link(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    clipkit_engine::logging::shorten(rest.trim_start_matches("www."), 60)
}

fn confirm_text(batch: &Batch) -> String {
    let lengths = match batch.lengths.as_str() {
        "short" => "short ones (15–25 seconds)",
        "long" => "long ones (35–60 seconds)",
        _ => "short and long",
    };
    let how_many = batch.count.map_or_else(|| "as many good ones as I find".to_string(), |count| format!("{count} clips"));
    let language = match batch.language.as_deref() {
        Some("hi") => "Hindi / Hinglish",
        Some("en") => "English",
        _ => "I will listen and find out",
    };
    format!(
        "Got it! Here is what I understood:\n\n🔗 {}\n🎙 Kind: {}\n✂️ Clips: {lengths}, {how_many}\n🗣 Language: {language}\n📍 Post to: {}\n\nChange anything with the buttons, then press Start.",
        short_link(&batch.url),
        if batch.kind == "gaming" { "Gaming" } else { "Podcast" },
        batch.account.as_deref().unwrap_or("(no page)"),
    )
}

fn tick(chosen: bool, text: &str) -> String {
    if chosen {
        format!("✓ {text}")
    } else {
        text.to_string()
    }
}

fn confirm_buttons(ctx: &Ctx, batch: &Batch) -> Result<Buttons> {
    let id = batch.id;
    let mut rows: Buttons = vec![
        vec![button(tick(batch.kind == "podcast", "Podcast"), format!("k:{id}:podcast")), button(tick(batch.kind == "gaming", "Gaming"), format!("k:{id}:gaming"))],
        vec![
            button(tick(batch.lengths == "short", "Short"), format!("l:{id}:short")),
            button(tick(batch.lengths == "long", "Long"), format!("l:{id}:long")),
            button(tick(batch.lengths == "both", "Both"), format!("l:{id}:both")),
        ],
    ];
    let accounts = ctx.store.accounts()?;
    if accounts.len() > 1 {
        rows.push(
            accounts
                .iter()
                .enumerate()
                .map(|(index, account)| button(tick(batch.account.as_deref() == Some(account.name.as_str()), &account.name), format!("p:{id}:{index}")))
                .collect(),
        );
    }
    rows.push(vec![button("▶ Start", format!("go:{id}")), button("✖ Cancel", format!("x:{id}"))]);
    Ok(rows)
}

// ---- buttons

fn on_callback(ctx: &Ctx, callback: &Callback) -> Result<()> {
    let Some(data) = callback.data.as_deref() else { return Ok(()) };
    let Some(message) = &callback.message else {
        return Ok(());
    };
    let (chat, message_id) = (message.chat.id, message.message_id);
    let mut parts = data.split(':');
    let (code, first, second) = (parts.next().unwrap_or(""), parts.next(), parts.next());
    let number = |text: Option<&str>| text.and_then(|text| text.parse::<i64>().ok()).ok_or_else(|| anyhow!("a button without a number"));
    let answer = |text: &str| ctx.tg.answer(&callback.id, text);
    match code {
        "k" | "l" | "p" | "go" | "x" => {
            let id = number(first)?;
            let Some(batch) = ctx.store.batch(id)? else {
                answer("That one is gone.");
                return Ok(());
            };
            if batch.state != "asking" && code != "x" {
                answer("Already started.");
                return Ok(());
            }
            match code {
                "k" => {
                    let kind = if second == Some("gaming") { "gaming" } else { "podcast" };
                    ctx.store.update_batch(id, "kind", kind)?;
                    if !batch.account_explicit {
                        let page = default_page(&ctx.store.accounts()?, kind);
                        ctx.store.update_batch(id, "account", page)?;
                    }
                    redraw_confirm(ctx, chat, message_id, id)?;
                    answer("");
                }
                "l" => {
                    ctx.store.update_batch(id, "lengths", second.filter(|text| ["short", "long", "both"].contains(text)).unwrap_or("both"))?;
                    redraw_confirm(ctx, chat, message_id, id)?;
                    answer("");
                }
                "p" => {
                    let accounts = ctx.store.accounts()?;
                    let Some(account) = second.and_then(|text| text.parse::<usize>().ok()).and_then(|index| accounts.get(index)) else {
                        answer("That page is not there any more.");
                        return Ok(());
                    };
                    ctx.store.update_batch(id, "account", account.name.as_str())?;
                    ctx.store.update_batch(id, "account_explicit", true)?;
                    redraw_confirm(ctx, chat, message_id, id)?;
                    answer("");
                }
                "go" => start(ctx, chat, message_id, &batch, &callback.id)?,
                _ => cancel_batch(ctx, chat, message_id, &batch, &callback.id)?,
            }
        }
        "n" | "s" | "ty" | "a" | "sk" | "pg" | "cp" | "ec" | "b" | "t" | "uc" => {
            let id = number(first)?;
            let Some(clip) = ctx.store.clip(id)? else {
                answer("That clip is gone.");
                return Ok(());
            };
            clip_button(ctx, chat, message_id, &clip, code, second, &callback.id)?;
        }
        "qc" | "pn" | "ps" | "pm" | "pt" => {
            let id = number(first)?;
            post_button(ctx, chat, message_id, id, code, &callback.id)?;
        }
        "sp" => {
            let hours: f64 = first.and_then(|text| text.parse().ok()).ok_or_else(|| anyhow!("a button without hours"))?;
            answer("");
            spread(ctx, chat, hours, None)?;
        }
        _ => answer("That button is old."),
    }
    Ok(())
}

fn redraw_confirm(ctx: &Ctx, chat: i64, message_id: i64, id: i64) -> Result<()> {
    let batch = ctx.store.batch(id)?.ok_or_else(|| anyhow!("the batch is gone"))?;
    ctx.tg.edit(chat, message_id, &confirm_text(&batch), Some(&confirm_buttons(ctx, &batch)?)).map_err(|error| anyhow!("{error}"))
}

pub(crate) fn start(ctx: &Ctx, chat: i64, message_id: i64, batch: &Batch, callback: &str) -> Result<()> {
    let request = FindRequest {
        url: batch.url.clone(),
        kind: batch.kind.clone(),
        lengths: batch.lengths.clone(),
        count: batch.count,
        language: batch.language.clone(),
    };
    match ctx.engine.find(&request) {
        Ok(job) => {
            ctx.store.update_batch(batch.id, "engine_job_id", job)?;
            ctx.store.update_batch(batch.id, "state", "running")?;
            ctx.store.update_batch(batch.id, "progress_msg_id", message_id)?;
            let text = format!("⏳ {}\nWaiting to start…", short_link(&batch.url));
            ctx.store.update_batch(batch.id, "progress_text", text.as_str())?;
            let stop: Buttons = vec![vec![button("Stop", format!("x:{}", batch.id))]];
            let _ = ctx.tg.edit(chat, message_id, &text, Some(&stop));
            ctx.tg.answer(callback, "Started");
        }
        Err(error) => {
            let problem = clipkit_engine::problem::Problem::of(&error);
            ctx.tg.answer(callback, "I could not start that.");
            let _ = ctx.tg.send(chat, &format!("I could not start that one: {}", crate::log::clean(problem)), None);
        }
    }
    Ok(())
}

fn cancel_batch(ctx: &Ctx, chat: i64, message_id: i64, batch: &Batch, callback: &str) -> Result<()> {
    if matches!(batch.state.as_str(), "running" | "exporting") {
        if let Some(job) = if batch.state == "running" { batch.engine_job_id } else { batch.export_job_id } {
            ctx.engine.cancel(job);
        }
    }
    if matches!(batch.state.as_str(), "asking" | "running" | "exporting") {
        ctx.store.update_batch(batch.id, "state", "cancelled")?;
        let _ = ctx.tg.edit(chat, message_id, &format!("✖ Stopped: {}", short_link(&batch.url)), None);
        ctx.tg.answer(callback, "Stopped");
    } else {
        ctx.tg.answer(callback, "Nothing to stop.");
    }
    Ok(())
}

// ---- the clip cards

pub fn minutes_text(seconds: f64) -> String {
    let total = seconds.round() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

/// What a clip's card says, and the buttons under it, for the clip as it is now.
pub fn card(ctx: &Ctx, clip: &Clip) -> Result<(String, Buttons)> {
    let account = clip.account.clone().unwrap_or_default();
    let post = ctx.store.post_for(clip.id, &account)?;
    let when = |at: i64| when::describe(ctx.local(at), ctx.now_local());
    let id = clip.id;
    let accounts = ctx.store.accounts()?;
    let mut status = String::new();
    let mut rows: Buttons = Vec::new();
    let undecided = |rows: &mut Buttons| {
        rows.push(vec![button("Post now", format!("n:{id}")), button("Schedule", format!("s:{id}")), button("Skip", format!("sk:{id}"))]);
        let mut more = Vec::new();
        if accounts.len() > 1 {
            more.push(button("Change page", format!("pg:{id}")));
        }
        more.push(button("Edit caption", format!("ec:{id}")));
        rows.push(more);
    };
    let live_post = post.as_ref().filter(|post| post.state != PostState::Cancelled);
    if clip.state == "skipped" {
        status = "⏭ Skipped.".into();
        rows.push(vec![button("Undo skip", format!("uc:{id}"))]);
    } else if let Some(post) = live_post {
        match post.state {
            PostState::Scheduled => {
                status = if post.attempts > 0 { format!("⏰ Waiting to try again ({}).", post.error.as_deref().unwrap_or("Instagram did not take it")) } else { format!("⏰ Will be posted {}.", when(post.scheduled_at)) };
                rows.push(vec![button("Change time", format!("s:{id}")), button("Cancel post", format!("qc:{}", post.id))]);
            }
            PostState::Publishing => status = "⏳ Posting now…".into(),
            PostState::Posted => {
                status = match &post.permalink {
                    Some(link) => format!("✅ Posted to {account}: {link}"),
                    None if post.media_id.as_deref().is_some_and(|id| id.starts_with(crate::ig::PRACTICE_PREFIX)) => format!("🧪 Practice run for {account} (nothing was really posted)."),
                    None => format!("✅ Posted to {account}."),
                }
            }
            PostState::Failed => {
                status = format!("❌ Not posted: {}", post.error.as_deref().unwrap_or("it failed"));
                rows.push(vec![button("Try again", format!("pt:{}", post.id)), button("Skip", format!("sk:{id}"))]);
            }
            PostState::NeedsDecision => status = "❓ Waiting for your answer in the message below.".into(),
            PostState::Cancelled => {}
        }
    } else {
        if clip.state == "approved" {
            status = "👍 Approved — no time set yet.".into();
        }
        undecided(&mut rows);
    }
    let mut text = format!("🎬 {}\n⭐ {:.1} · {} · {}\n📍 Page: {}\n\nCaption:\n{}", clip.title, clip.score, clip.label, minutes_text(clip.seconds), if account.is_empty() { "(none)" } else { &account }, clip.caption);
    if !status.is_empty() {
        text.push_str(&format!("\n\n{status}"));
    }
    Ok((text, rows))
}

/// Draws a clip's card again, so that it shows what is true now. A card that cannot be changed (it is the same, or too old) is left.
pub fn refresh_card(ctx: &Ctx, clip_id: i64) {
    let result = (|| -> Result<()> {
        let (Some(clip), Some(chat)) = (ctx.store.clip(clip_id)?, ctx.owner()) else { return Ok(()) };
        let Some(message) = clip.msg_id else { return Ok(()) };
        let (text, buttons) = card(ctx, &clip)?;
        ctx.tg.edit(chat, message, &text, Some(&buttons)).map_err(|error| anyhow!("{error}"))
    })();
    if let Err(error) = result {
        tracing::debug!("a card was not redrawn: {}", crate::log::clean(format!("{error:#}")));
    }
}

fn clip_button(ctx: &Ctx, chat: i64, message_id: i64, clip: &Clip, code: &str, second: Option<&str>, callback: &str) -> Result<()> {
    let id = clip.id;
    let answer = |text: &str| ctx.tg.answer(callback, text);
    let draw = |buttons: Buttons| {
        let (text, _) = card(ctx, clip).unwrap_or_default();
        let _ = ctx.tg.edit(chat, message_id, &text, Some(&buttons));
    };
    match code {
        "n" => {
            answer("Posting now");
            schedule_clip(ctx, id, ctx.now(), true)?;
        }
        "s" => {
            // The times to choose from replace the buttons; "Back" brings them again.
            let mut rows: Buttons = when::quick_choices(ctx.now_local()).chunks(2).map(|row| row.iter().map(|(label, at)| button(*label, format!("t:{id}:{}", at.timestamp()))).collect()).collect();
            rows.push(vec![button("Type a time", format!("ty:{id}")), button("Approve, time later", format!("a:{id}"))]);
            rows.push(vec![button("◀ Back", format!("b:{id}"))]);
            draw(rows);
            answer("");
        }
        "t" => {
            let at: i64 = second.and_then(|text| text.parse().ok()).ok_or_else(|| anyhow!("a time button without a time"))?;
            answer("Scheduled");
            schedule_clip(ctx, id, at.max(ctx.now()), false)?;
        }
        "ty" => {
            ctx.store.set(PENDING, &serde_json::to_string(&Pending::Time { clip: id })?)?;
            answer("");
            let _ = ctx.tg.send(chat, "Type the time, for example: tomorrow 7:30pm, today 9 pm, 27 Nov 18:00, in 3 hours. (Times are in Indian time unless you changed it.)", None);
        }
        "a" => {
            ctx.store.update_clip(id, "state", "approved")?;
            answer("Approved");
            refresh_card(ctx, id);
        }
        "sk" => {
            if let Some(post) = ctx.store.post_for(id, clip.account.as_deref().unwrap_or(""))? {
                ctx.store.cancel_post(post.id)?;
            }
            ctx.store.update_clip(id, "state", "skipped")?;
            answer("Skipped");
            refresh_card(ctx, id);
        }
        "uc" | "b" => {
            if code == "uc" {
                ctx.store.update_clip(id, "state", "new")?;
            }
            answer("");
            refresh_card(ctx, id);
        }
        "pg" => {
            let rows: Buttons = vec![
                ctx.store.accounts()?.iter().enumerate().map(|(index, account)| button(tick(clip.account.as_deref() == Some(account.name.as_str()), &account.name), format!("cp:{id}:{index}"))).collect(),
                vec![button("◀ Back", format!("b:{id}"))],
            ];
            draw(rows);
            answer("");
        }
        "cp" => {
            let accounts = ctx.store.accounts()?;
            let Some(account) = second.and_then(|text| text.parse::<usize>().ok()).and_then(|index| accounts.get(index)) else {
                answer("That page is not there any more.");
                return Ok(());
            };
            ctx.store.update_clip(id, "account", account.name.as_str())?;
            answer(&format!("Page: {}", account.name));
            refresh_card(ctx, id);
        }
        "ec" => {
            ctx.store.set(PENDING, &serde_json::to_string(&Pending::Caption { clip: id })?)?;
            answer("");
            let _ = ctx.tg.send(chat, "Send me the new caption as your next message. (Or /cancel.)", None);
        }
        _ => {}
    }
    Ok(())
}

/// Queues a clip for its page at `at` and says exactly when. `now` is for "Post now".
fn schedule_clip(ctx: &Ctx, clip_id: i64, at: i64, now: bool) -> Result<()> {
    let Some(clip) = ctx.store.clip(clip_id)? else { return Ok(()) };
    let Some(account) = clip.account.clone() else {
        ctx.say("This clip has no page to post to. Use Change page.", None);
        return Ok(());
    };
    match ctx.store.schedule(clip_id, &account, at)? {
        Some(_) => {
            ctx.store.update_clip(clip_id, "state", "scheduled")?;
            let echo = if now {
                format!("⏰ \"{}\" will be posted to {account} right now.", clip.title)
            } else {
                format!("⏰ \"{}\" will be posted to {account} {}.", clip.title, when::describe(ctx.local(at), ctx.now_local()))
            };
            ctx.say(&echo, None);
        }
        None => ctx.say(&format!("\"{}\" has already been posted to {account} (or is being posted now), so I will not post it twice.", clip.title), None),
    }
    refresh_card(ctx, clip_id);
    Ok(())
}

fn post_button(ctx: &Ctx, chat: i64, message_id: i64, post_id: i64, code: &str, callback: &str) -> Result<()> {
    let Some(post) = ctx.store.post(post_id)? else {
        ctx.tg.answer(callback, "That one is gone.");
        return Ok(());
    };
    let title = ctx.store.clip(post.clip_row)?.map(|clip| clip.title).unwrap_or_default();
    let (answer, edited) = match code {
        "qc" => {
            if ctx.store.cancel_post(post_id)? {
                ctx.store.update_clip(post.clip_row, "state", "approved")?;
                ("Cancelled", format!("✖ Cancelled: \"{title}\" for {}.", post.account))
            } else {
                ("Too late to cancel", format!("\"{title}\" can no longer be cancelled ({}).", post.state.name()))
            }
        }
        "pn" | "pt" => {
            if ctx.store.reschedule(post_id, ctx.now())? {
                ("Posting now", format!("⏰ \"{title}\" will be posted to {} right now.", post.account))
            } else {
                ("Already done", format!("\"{title}\" is already {}.", post.state.name()))
            }
        }
        "ps" => {
            ctx.store.cancel_post(post_id)?;
            ctx.store.update_clip(post.clip_row, "state", "skipped")?;
            ("Skipped", format!("⏭ Skipped: \"{title}\"."))
        }
        "pm" => {
            // "It is posted": the founder saw it on the page.
            ctx.store.finish_post(post_id, PostState::Posted, None, None, None)?;
            ctx.store.update_clip(post.clip_row, "state", "posted")?;
            ("Noted", format!("✅ Noted: \"{title}\" is on {}.", post.account))
        }
        _ => ("That button is old.", String::new()),
    };
    ctx.tg.answer(callback, answer);
    if edited.is_empty() {
        return Ok(());
    }
    // The message the button was on loses its buttons, so that it cannot be pressed twice.
    let _ = ctx.tg.edit(chat, message_id, &edited, None);
    refresh_card(ctx, post.clip_row);
    Ok(())
}

// ---- spacing out the approved clips

fn show_approved(ctx: &Ctx, chat: i64) -> Result<()> {
    let clips = ctx.store.clips_in_state("approved")?;
    if clips.is_empty() {
        let _ = ctx.tg.send(chat, "No clips are approved without a time. (Press Schedule under a clip, then \"Approve, time later\".)", None);
        return Ok(());
    }
    let list: Vec<String> = clips.iter().map(|clip| format!("• {} → {}", clip.title, clip.account.as_deref().unwrap_or("?"))).collect();
    let buttons: Buttons = vec![
        vec![button("Every 2 hours", "sp:2"), button("Every 3 hours", "sp:3")],
        vec![button("Every 6 hours", "sp:6"), button("Every 24 hours", "sp:24")],
    ];
    let _ = ctx.tg.send(
        chat,
        &format!("{} approved clips, waiting for a time:\n\n{}\n\nPost them one after another — the first right now — or type for example: post all approved every 3 hours starting tomorrow 9am", clips.len(), list.join("\n")),
        Some(&buttons),
    );
    Ok(())
}

fn spread(ctx: &Ctx, chat: i64, hours: f64, start: Option<&str>) -> Result<()> {
    let clips = ctx.store.clips_in_state("approved")?;
    if clips.is_empty() {
        let _ = ctx.tg.send(chat, "No clips are approved without a time yet, so there is nothing to post. Press Schedule under a clip, then \"Approve, time later\".", None);
        return Ok(());
    }
    let first = match start {
        Some(text) => match when::parse(text, ctx.now_local()) {
            Ok(at) => at.timestamp(),
            Err(error) => {
                let _ = ctx.tg.send(chat, &error, None);
                return Ok(());
            }
        },
        None => ctx.now(),
    };
    let gap = (hours * 3600.0) as i64;
    let mut lines = Vec::new();
    for (index, clip) in clips.iter().enumerate() {
        let at = first + gap * index as i64;
        let Some(account) = clip.account.clone() else { continue };
        if ctx.store.schedule(clip.id, &account, at)?.is_some() {
            ctx.store.update_clip(clip.id, "state", "scheduled")?;
            lines.push(format!("• {} → {account}: {}", clip.title, when::describe(ctx.local(at), ctx.now_local())));
            refresh_card(ctx, clip.id);
        }
    }
    let _ = ctx.tg.send(chat, &format!("⏰ {} clips queued, one every {} hours:\n\n{}", lines.len(), hours, lines.join("\n")), None);
    Ok(())
}

// ---- commands

fn show_queue(ctx: &Ctx, chat: i64) {
    let result = (|| -> Result<()> {
        let queue = ctx.store.queue()?;
        if queue.is_empty() {
            let _ = ctx.tg.send(chat, "Nothing is waiting to be posted.", None);
            return Ok(());
        }
        let mut lines = Vec::new();
        let mut buttons: Buttons = Vec::new();
        for (number, (post, clip)) in queue.iter().take(20).enumerate() {
            let state = match post.state {
                PostState::Publishing => "posting now".to_string(),
                PostState::NeedsDecision => "waiting for your answer".to_string(),
                _ => when::describe(ctx.local(post.scheduled_at.max(post.next_attempt_at)), ctx.now_local()),
            };
            lines.push(format!("{}. {} → {} — {state}", number + 1, clip.title, post.account));
            if post.state != PostState::Publishing {
                buttons.push(vec![button(format!("✖ Cancel {}", number + 1), format!("qc:{}", post.id))]);
            }
        }
        let _ = ctx.tg.send(chat, &format!("Waiting to be posted:\n\n{}", lines.join("\n")), Some(&buttons));
        Ok(())
    })();
    if let Err(error) = result {
        tracing::warn!("/queue failed: {}", crate::log::clean(format!("{error:#}")));
    }
}

fn accounts_text(ctx: &Ctx) -> Result<String> {
    let accounts = ctx.store.accounts()?;
    let lines: Vec<String> = accounts
        .iter()
        .map(|account| {
            let how = if account.live { "connected to Instagram".to_string() } else { "practice only: nothing is really posted".to_string() };
            format!("• {} ({}) — {how}", account.name, account.kind)
        })
        .collect();
    let note = if accounts.iter().all(|account| !account.live) { "\n\nNo Instagram page is connected yet. On the Mac mini run: clipkit-autopilot accounts add" } else { "" };
    Ok(format!("Pages I can post to:\n\n{}{note}", lines.join("\n")))
}

fn status_text(ctx: &Ctx) -> Result<String> {
    let working: Vec<String> = ctx
        .store
        .batches_in(&["running", "exporting", "sending"])?
        .iter()
        .map(|batch| format!("• {} — {}", batch.title.clone().unwrap_or_else(|| short_link(&batch.url)), batch.progress_text.as_deref().and_then(|text| text.lines().nth(1)).unwrap_or("working")))
        .collect();
    let queue = ctx.store.queue()?;
    let next = queue.iter().filter(|(post, _)| post.state == PostState::Scheduled).map(|(post, _)| post.scheduled_at).min();
    let mut text = String::from("I am running.\n\n");
    if working.is_empty() {
        text.push_str("Making clips: nothing right now.\n");
    } else {
        text.push_str(&format!("Making clips:\n{}\n", working.join("\n")));
    }
    text.push_str(&format!("Waiting to be posted: {}", queue.len()));
    if let Some(next) = next {
        text.push_str(&format!(" (next: {})", when::describe(ctx.local(next), ctx.now_local())));
    }
    text.push_str(&format!("\nTime now: {}", when::describe(ctx.now_local(), ctx.now_local())));
    Ok(text)
}
