//! Following each link from the engine's first step to the clips arriving in Telegram: one message that is edited as the stages pass, then
//! the finished videos, one card each. Everything a batch needs to carry on is in the database, so a restart picks it up where it was (the
//! engine itself carries on its own jobs, with the same numbers).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};

use crate::app::Ctx;
use crate::engine::{Phase, Progress};
use crate::media;
use crate::store::{Batch, Clip};
use crate::telegram::{button, Buttons};
use crate::bot;

/// The progress message is changed at most this often (Telegram limits how fast a chat can be edited).
const EDIT_EVERY: Duration = Duration::from_secs(5);
/// A short rest between one clip and the next in the chat.
const SPACING: Duration = Duration::from_millis(500);

fn last_edits() -> &'static Mutex<HashMap<i64, Instant>> {
    static EDITS: std::sync::OnceLock<Mutex<HashMap<i64, Instant>>> = std::sync::OnceLock::new();
    EDITS.get_or_init(Default::default)
}

/// Looks at every batch that is being worked on and moves it one step on. Called every few seconds.
pub fn tick(ctx: &Ctx) -> Result<()> {
    for batch in ctx.store.batches_in(&["running", "exporting", "sending"])? {
        if let Err(error) = step(ctx, &batch) {
            tracing::warn!(batch = batch.id, "a batch could not be moved on: {}", crate::log::clean(format!("{error:#}")));
        }
    }
    Ok(())
}

fn step(ctx: &Ctx, batch: &Batch) -> Result<()> {
    match batch.state.as_str() {
        "running" => {
            let job = batch.engine_job_id.ok_or_else(|| anyhow!("a running batch without a job"))?;
            let progress = ctx.engine.progress(job);
            match &progress.phase {
                Phase::Waiting | Phase::Running => show_progress(ctx, batch, &progress),
                Phase::Done => begin_export(ctx, batch, &progress)?,
                Phase::Failed(why) => fail(ctx, batch, why),
                Phase::Cancelled => cancelled(ctx, batch),
            }
        }
        "exporting" => {
            let job = batch.export_job_id.ok_or_else(|| anyhow!("an exporting batch without a job"))?;
            let progress = ctx.engine.progress(job);
            match &progress.phase {
                Phase::Waiting | Phase::Running => {
                    let named = Progress { text: "making the finished videos".into(), ..progress.clone() };
                    show_progress(ctx, batch, &named)
                }
                Phase::Done => {
                    collect(ctx, batch)?;
                    send_all(ctx, batch)?;
                }
                Phase::Failed(why) => fail(ctx, batch, why),
                Phase::Cancelled => cancelled(ctx, batch),
            }
        }
        "sending" => send_all(ctx, batch)?,
        _ => {}
    }
    Ok(())
}

/// The video's title once the engine knows it (until then its "title" is the link).
fn real_title(progress: &Progress) -> Option<&str> {
    progress.title.as_deref().filter(|title| !title.starts_with("http"))
}

fn title_of(batch: &Batch, progress: &Progress) -> String {
    real_title(progress)
        .map(str::to_string)
        .or_else(|| batch.title.clone())
        .unwrap_or_else(|| bot::short_link(&batch.url))
}

fn show_progress(ctx: &Ctx, batch: &Batch, progress: &Progress) {
    let title = title_of(batch, progress);
    let text = format!("⏳ {title}\n{}", progress.text);
    if batch.progress_text.as_deref() == Some(text.as_str()) {
        return;
    }
    let Some(message) = batch.progress_msg_id else { return };
    {
        let mut edits = last_edits().lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if edits.get(&batch.id).is_some_and(|at| at.elapsed() < EDIT_EVERY) {
            return;
        }
        edits.insert(batch.id, Instant::now());
    }
    let Some(chat) = ctx.owner() else { return };
    let stop: Buttons = vec![vec![button("Stop", format!("x:{}", batch.id))]];
    if ctx.tg.edit(chat, message, &text, Some(&stop)).is_ok() {
        let _ = ctx.store.update_batch(batch.id, "progress_text", text.as_str());
        if let Some(title) = real_title(progress) {
            let _ = ctx.store.update_batch(batch.id, "title", title);
        }
    }
}

fn finish_message(ctx: &Ctx, batch: &Batch, text: &str) {
    if let (Some(chat), Some(message)) = (ctx.owner(), batch.progress_msg_id) {
        if ctx.tg.edit(chat, message, text, None).is_ok() {
            return;
        }
    }
    ctx.say(text, None);
}

fn fail(ctx: &Ctx, batch: &Batch, why: &str) {
    let _ = ctx.store.update_batch(batch.id, "state", "failed");
    let _ = ctx.store.update_batch(batch.id, "error", why);
    tracing::warn!(batch = batch.id, "making clips failed: {}", crate::log::redact(why));
    finish_message(ctx, batch, &format!("❌ I could not make clips of {}.\n{}", bot::short_link(&batch.url), crate::log::redact(why)));
}

fn cancelled(ctx: &Ctx, batch: &Batch) {
    let _ = ctx.store.update_batch(batch.id, "state", "cancelled");
    finish_message(ctx, batch, &format!("✖ Stopped: {}", bot::short_link(&batch.url)));
}

/// The clips are chosen and previewed: make the finished videos (1080p, with the song in) of all of them.
fn begin_export(ctx: &Ctx, batch: &Batch, progress: &Progress) -> Result<()> {
    let Some(key) = progress.video_key.clone() else {
        fail(ctx, batch, "The engine finished but did not say which video it made.");
        return Ok(());
    };
    let clips = ctx.engine.clips(&key)?;
    if clips.is_empty() {
        fail(ctx, batch, "I found no moment in this video that is good enough to make a clip of.");
        return Ok(());
    }
    let title = title_of(batch, progress);
    ctx.store.update_batch(batch.id, "title", title.as_str())?;
    ctx.store.update_batch(batch.id, "video_key", key.as_str())?;
    let ids: Vec<String> = clips.iter().map(|clip| clip.clip_id.clone()).collect();
    match ctx.engine.export(&key, &ids) {
        Ok(job) => {
            ctx.store.update_batch(batch.id, "export_job_id", job)?;
            ctx.store.update_batch(batch.id, "state", "exporting")?;
        }
        Err(error) => fail(ctx, batch, &clipkit_engine::problem::Problem::of(&error).to_string()),
    }
    Ok(())
}

/// Writes down the finished clips in the database.
fn collect(ctx: &Ctx, batch: &Batch) -> Result<()> {
    let key = batch.video_key.clone().ok_or_else(|| anyhow!("a batch without a video"))?;
    for clip in ctx.engine.clips(&key)? {
        let Some(file) = clip.file.as_ref().filter(|file| file.is_file()) else {
            tracing::warn!(batch = batch.id, "a clip has no finished video and is left out");
            continue;
        };
        ctx.store.add_clip(&Clip {
            id: 0,
            batch_id: batch.id,
            video_key: key.clone(),
            clip_id: clip.clip_id.clone(),
            title: clip.title.clone(),
            score: clip.score,
            label: clip.label.clone(),
            seconds: clip.seconds,
            caption: if clip.caption.trim().is_empty() { clip.title.clone() } else { clip.caption.clone() },
            file: file.display().to_string(),
            cover: clip.cover.as_ref().map(|cover| cover.display().to_string()),
            video_msg_id: None,
            msg_id: None,
            state: "new".into(),
            account: batch.account.clone(),
        })?;
    }
    ctx.store.update_batch(batch.id, "state", "sending")?;
    Ok(())
}

/// Sends each clip that has not been sent: the video, then the card with the buttons. Carries on where it stopped after a restart.
fn send_all(ctx: &Ctx, batch: &Batch) -> Result<()> {
    let chat = ctx.owner().ok_or_else(|| anyhow!("no owner to send to"))?;
    let clips = ctx.store.clips_of(batch.id)?;
    if clips.is_empty() {
        fail(ctx, batch, "None of the clips came out as a finished video.");
        return Ok(());
    }
    let title = batch.title.clone().unwrap_or_else(|| bot::short_link(&batch.url));
    if clips.iter().any(|clip| clip.msg_id.is_none()) {
        finish_message(ctx, batch, &format!("✅ {title}\n{} clips ready — sending them now.", clips.len()));
    }
    for clip in clips.iter().filter(|clip| clip.msg_id.is_none()) {
        // A video that went up before a failure is not uploaded again.
        let video_msg = match clip.video_msg_id {
            Some(message) => Some(message),
            None => match send_video(ctx, chat, clip) {
                Ok(message) => {
                    ctx.store.update_clip(clip.id, "video_msg_id", message)?;
                    Some(message)
                }
                Err(error) => {
                    tracing::warn!(batch = batch.id, "a clip video could not be sent: {}", crate::log::clean(format!("{error:#}")));
                    None
                }
            },
        };
        let (text, buttons) = bot::card(ctx, clip)?;
        let text = if video_msg.is_none() { format!("(The video could not be sent here; it is on the Mac mini: {})\n\n{text}", clip.file) } else { text };
        let message = ctx.tg.send_reply(chat, &text, Some(&buttons), video_msg).map_err(|error| anyhow!("{error}"))?;
        ctx.store.update_clip(clip.id, "msg_id", message)?;
        // Telegram lets a chat take about a message a second.
        std::thread::sleep(SPACING);
    }
    ctx.store.update_batch(batch.id, "state", "done")?;
    let approved = format!("That is all {} clips from \"{title}\". Press Post now, Schedule or Skip under each one.", clips.len());
    ctx.say(&approved, None);
    last_edits().lock().unwrap_or_else(|poisoned| poisoned.into_inner()).remove(&batch.id);
    Ok(())
}

fn send_video(ctx: &Ctx, chat: i64, clip: &Clip) -> Result<i64> {
    let file = std::path::Path::new(&clip.file);
    let sendable = media::for_telegram(file, clip.seconds)?;
    let facts = media::probe(&sendable).ok();
    let caption = format!("🎬 {}\n⭐ {:.1} · {} · {}", clip.title, clip.score, clip.label, bot::minutes_text(clip.seconds));
    ctx.tg.send_video(chat, &sendable, &caption, facts.map(|facts| (facts.width, facts.height)), facts.map(|facts| facts.seconds.round() as u32))
}
