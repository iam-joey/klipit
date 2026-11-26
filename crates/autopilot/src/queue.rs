//! The posting queue: does what is due, at the time it is due, once.
//!
//! * A post is claimed in the database before anything is sent ([`Store::claim`] succeeds for one caller only), and a post that went out or
//!   is going out is never queued again, so a clip is posted at most once to a page.
//! * Every step that reaches Instagram is written down as it happens, so that after a restart [`recover`] knows whether the post had got as
//!   far as "publish". If it had and Instagram cannot say whether it went out, the founder is asked; nothing is posted again blindly.
//! * Temporary trouble is retried with growing waits; anything else is told to the founder in plain words.

use anyhow::Result;

use crate::app::Ctx;
use crate::bot;
use crate::ig::{Failure, PostJob, Published};
use crate::store::{Account, Clip, Phase, Post, PostState};
use crate::telegram::{button, Buttons};

/// A post is tried at most this many times.
pub const MAX_TRIES: i64 = 6;
/// How long to wait after the first, second, ... failed try, in seconds.
const BACKOFF: [i64; 5] = [60, 5 * 60, 15 * 60, 60 * 60, 2 * 60 * 60];
/// Instagram's logins are looked at this often.
const LOGIN_CHECK_EVERY: i64 = 24 * 3600;

pub fn backoff(tries: i64) -> i64 {
    BACKOFF[(tries.max(1) as usize - 1).min(BACKOFF.len() - 1)]
}

fn when(ctx: &Ctx, at: i64) -> String {
    crate::when::describe(ctx.local(at), ctx.now_local())
}

/// Posts what is due; asks about what is far too late; tidies up. Called every few seconds.
pub fn tick(ctx: &Ctx) -> Result<()> {
    for post in ctx.store.due(ctx.now())? {
        let now = ctx.now();
        // Too late (the Mac was asleep or off): ask instead of posting something at the wrong time of day. A retry is never "late".
        if post.attempts == 0 && now - post.scheduled_at > ctx.config.late_seconds() {
            ask_about_late(ctx, &post)?;
            continue;
        }
        if ctx.store.claim(post.id)? {
            work_on(ctx, post.id);
        }
    }
    check_logins(ctx);
    Ok(())
}

fn ask_about_late(ctx: &Ctx, post: &Post) -> Result<()> {
    ctx.store.finish_post(post.id, PostState::NeedsDecision, None, None, None)?;
    let Some(clip) = ctx.store.clip(post.clip_row)? else { return Ok(()) };
    let hours = (ctx.now() - post.scheduled_at) / 3600;
    ctx.say(
        &format!(
            "⏰ \"{}\" for {} was meant to go out {} — {} hours ago, while this Mac was asleep or off.\n\nPost it now, or skip it?",
            clip.title,
            post.account,
            when(ctx, post.scheduled_at),
            hours.max(1)
        ),
        Some(&vec![vec![button("Post now", format!("pn:{}", post.id)), button("Skip", format!("ps:{}", post.id))]]),
    );
    bot::refresh_card(ctx, clip.id);
    Ok(())
}

/// Posts one claimed post.
fn work_on(ctx: &Ctx, post_id: i64) {
    let result = (|| -> Result<()> {
        let Some(post) = ctx.store.post(post_id)? else { return Ok(()) };
        let (Some(clip), Some(account)) = (ctx.store.clip(post.clip_row)?, ctx.store.account(&post.account)?) else {
            ctx.store.finish_post(post.id, PostState::Failed, None, None, Some("the clip or the page is gone"))?;
            return Ok(());
        };
        bot::refresh_card(ctx, clip.id);
        let progress = |phase: Phase, container: Option<&str>| {
            // Written down before the call goes on: a restart reads this.
            if let Err(error) = ctx.store.set_phase(post.id, phase, container) {
                tracing::error!("could not write down how far a post got: {}", crate::log::clean(format!("{error:#}")));
            }
        };
        let outcome = ctx.publisher.publish(&PostJob {
            account: &account,
            file: std::path::Path::new(&clip.file),
            caption: &clip.caption,
            container: post.container_id.clone(),
            progress: &progress,
        });
        match outcome {
            Ok(published) => posted(ctx, &post, &clip, &account, &published)?,
            Err(failure) => failed(ctx, &post, &clip, &account, failure)?,
        }
        Ok(())
    })();
    if let Err(error) = result {
        // Something in this program's own bookkeeping failed. The post stays "publishing" on purpose: [`recover`] treats it with care.
        tracing::error!("a post stopped on a bookkeeping error: {}", crate::log::clean(format!("{error:#}")));
    }
}

fn posted(ctx: &Ctx, post: &Post, clip: &Clip, account: &Account, published: &Published) -> Result<()> {
    ctx.store.finish_post(post.id, PostState::Posted, Some(&published.media_id), published.permalink.as_deref(), None)?;
    ctx.store.update_clip(clip.id, "state", "posted")?;
    tracing::info!(post = post.id, page = %account.name, pretend = published.pretend, "posted");
    let text = if published.pretend {
        format!("🧪 Practice run: \"{}\" would now be on {}.\nNothing was really posted — no Instagram page is connected yet.", clip.title, account.name)
    } else {
        let link = published.permalink.as_deref().map_or_else(|| "(Instagram gave no link; look on the page)".to_string(), |link| link.to_string());
        format!("✅ Posted to {}: \"{}\"\n{link}", account.name, clip.title)
    };
    ctx.say(&text, None);
    bot::refresh_card(ctx, clip.id);
    Ok(())
}

fn failed(ctx: &Ctx, post: &Post, clip: &Clip, account: &Account, failure: Failure) -> Result<()> {
    let now = ctx.now();
    // `attempts` already counts the try that just failed (it is counted when the post is claimed).
    let tries = post.attempts;
    tracing::warn!(post = post.id, page = %account.name, tries, "post failed: {}", failure.message());
    match failure {
        Failure::Temporary { message, retry_after } if tries < MAX_TRIES => {
            let wait = backoff(tries).max(retry_after.unwrap_or(0) as i64);
            ctx.store.retry_later(post.id, now + wait, &message)?;
            // Said once, on the first failure: a retry that works needs no noise.
            if tries == 1 {
                ctx.say(&format!("⚠️ \"{}\" did not go out to {} just now: {message} I will try again in {}.", clip.title, account.name, minutes(wait)), None);
            }
        }
        Failure::Temporary { message, .. } => {
            let text = format!("{message} I tried {MAX_TRIES} times.");
            give_up(ctx, post, clip, account, &text)?;
        }
        // The upload was dropped: start it again with a new one.
        Failure::ContainerGone(message) if tries < MAX_TRIES => {
            ctx.store.finish_post_forget_container(post.id)?;
            ctx.store.retry_later(post.id, now + 30, &message)?;
        }
        Failure::ContainerGone(message) | Failure::Permanent(message) => give_up(ctx, post, clip, account, &message)?,
        Failure::Login(message) => {
            let text = format!("{message}\nConnect it again with `clipkit-autopilot accounts add` on the Mac mini, then press Try again.");
            give_up(ctx, post, clip, account, &text)?;
        }
        Failure::Unsure(message) => ask_if_posted(ctx, post, &format!("❓ \"{}\" for {}: {message}\n\nPlease look at the page. Then tell me:", clip.title, account.name))?,
    }
    bot::refresh_card(ctx, clip.id);
    Ok(())
}

/// Stops a post whose outcome is not known and asks the founder whether it is on the page.
fn ask_if_posted(ctx: &Ctx, post: &Post, text: &str) -> Result<()> {
    ctx.store.finish_post(post.id, PostState::NeedsDecision, None, None, None)?;
    ctx.say(text, Some(&vec![vec![button("It is posted", format!("pm:{}", post.id)), button("Post again", format!("pt:{}", post.id))], vec![button("Skip it", format!("ps:{}", post.id))]]));
    Ok(())
}

fn minutes(seconds: i64) -> String {
    match seconds {
        s if s < 90 => "a minute".to_string(),
        s if s < 3600 => format!("{} minutes", (s + 30) / 60),
        s => format!("{} hours", ((s as f64) / 3600.0 * 10.0).round() / 10.0),
    }
}

fn give_up(ctx: &Ctx, post: &Post, clip: &Clip, account: &Account, why: &str) -> Result<()> {
    ctx.store.finish_post(post.id, PostState::Failed, None, None, Some(why))?;
    let buttons: Buttons = vec![vec![button("Try again", format!("pt:{}", post.id)), button("Skip it", format!("ps:{}", post.id))]];
    ctx.say(&format!("❌ \"{}\" could not be posted to {}.\n{why}", clip.title, account.name), Some(&buttons));
    Ok(())
}

/// After the service was stopped in the middle of posting: puts each post that was in flight where it belongs.
pub fn recover(ctx: &Ctx) -> Result<()> {
    for post in ctx.store.posts_in(PostState::Publishing)? {
        let Some(account) = ctx.store.account(&post.account)? else { continue };
        let clip = ctx.store.clip(post.clip_row)?;
        match (post.phase, post.container_id.as_deref()) {
            // Nothing was published: it is safe to do again (a container, if there is one, is carried on with).
            (Phase::Start | Phase::Container, _) | (Phase::Publish, None) => {
                tracing::info!(post = post.id, "a post that was cut short is queued again");
                ctx.store.retry_later(post.id, 0, "the service was restarted")?;
            }
            (Phase::Publish, Some(container)) => match ctx.publisher.check(&account, container) {
                Ok(Some(published)) => {
                    if let Some(clip) = &clip {
                        posted(ctx, &post, clip, &account, &published)?;
                    }
                }
                Ok(None) => ctx.store.retry_later(post.id, 0, "the service was restarted")?,
                Err(failure) => {
                    let title = clip.as_ref().map_or("a clip", |clip| clip.title.as_str());
                    ask_if_posted(ctx, &post, &format!("❓ The service was restarted while \"{title}\" was going out to {}, and Instagram cannot say if it did ({}).\n\nPlease look at the page. Then tell me:", account.name, failure.message()))?;
                }
            },
        }
    }
    Ok(())
}

/// Once a day, looks that each connected page's login still works, and says so when one does not.
fn check_logins(ctx: &Ctx) {
    let now = ctx.now();
    let last = ctx.store.get("logins_checked_at").and_then(|text| text.parse::<i64>().ok()).unwrap_or(0);
    if now - last < LOGIN_CHECK_EVERY {
        return;
    }
    let _ = ctx.store.set("logins_checked_at", &now.to_string());
    for account in ctx.store.accounts().unwrap_or_default().into_iter().filter(|account| account.live) {
        if let Err(Failure::Login(message)) = ctx.publisher.who(&account) {
            ctx.say(&format!("🔑 {} — the login for the page \"{}\" has stopped working. Connect it again with `clipkit-autopilot accounts add` on the Mac mini.", message, account.name), None);
        }
    }
}
