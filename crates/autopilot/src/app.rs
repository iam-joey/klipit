//! What every part of the running service shares: the memory, Telegram, the engine, the publisher, the clock and the timezone. And the
//! service itself: three loops (listening to Telegram, following the engine's jobs, posting what is due) that each carry on after a failure.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use chrono::{DateTime, TimeZone};
use chrono_tz::Tz;

use crate::config::Config;
use crate::engine::Engine;
use crate::ig::Publisher;
use crate::store::{self, Store};
use crate::telegram::{Buttons, Telegram};
use crate::{bot, jobs, queue};

pub struct Ctx {
    pub store: Store,
    pub tg: Telegram,
    pub engine: Box<dyn Engine>,
    pub publisher: Box<dyn Publisher>,
    pub config: Config,
    pub zone: Tz,
    /// Seconds since 1970. A function so that tests can set the time.
    pub clock: Box<dyn Fn() -> i64 + Send + Sync>,
}

impl Ctx {
    pub fn new(store: Store, tg: Telegram, engine: Box<dyn Engine>, publisher: Box<dyn Publisher>, config: Config) -> Result<Self> {
        let zone = config.zone()?;
        Ok(Self { store, tg, engine, publisher, config, zone, clock: Box::new(store::now) })
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }

    pub fn local(&self, at: i64) -> DateTime<Tz> {
        self.zone.timestamp_opt(at, 0).single().unwrap_or_else(|| self.zone.timestamp_opt(0, 0).unwrap())
    }

    pub fn now_local(&self) -> DateTime<Tz> {
        self.local(self.now())
    }

    /// The one person who may use the bot: given in the configuration, or paired with a code.
    pub fn owner(&self) -> Option<i64> {
        self.config.owner_user_id.or_else(|| self.store.get("owner").and_then(|id| id.parse().ok()))
    }

    /// Tells the owner something. It is written down first and sent after, so that it is not lost when Telegram is not reachable.
    pub fn say(&self, text: &str, buttons: Option<&Buttons>) {
        let Some(chat) = self.owner() else { return };
        let json = buttons.map(|buttons| serde_json::to_string(buttons).unwrap_or_default());
        match self.store.queue_message(chat, text, json.as_deref()) {
            Ok(id) => self.send_unsent(Some(id)),
            Err(error) => tracing::error!("could not queue a message: {}", crate::log::clean(format!("{error:#}"))),
        }
    }

    /// Sends the messages that could not be sent before (or just the one with this number).
    pub fn send_unsent(&self, only: Option<i64>) {
        let Ok(waiting) = self.store.unsent(only) else { return };
        for (id, chat, text, buttons) in waiting {
            let buttons: Option<Buttons> = buttons.and_then(|json| serde_json::from_str(&json).ok());
            match self.tg.send(chat, &text, buttons.as_ref()) {
                Ok(_) => {
                    let _ = self.store.sent(id);
                }
                // Telegram refuses it for good (the chat is gone): drop it. Anything else is tried again later.
                Err(error) if matches!(error.code, Some(400 | 403)) => {
                    tracing::warn!("a message was refused by Telegram: {}", error.message);
                    let _ = self.store.sent(id);
                }
                Err(error) => {
                    tracing::warn!("a message waits for Telegram: {}", error.message);
                    break;
                }
            }
        }
    }
}

const TICK: Duration = Duration::from_secs(3);

fn every(stop: &Arc<AtomicBool>, every: Duration, mut work: impl FnMut()) {
    while !stop.load(Ordering::Relaxed) {
        let began = std::time::Instant::now();
        // A panic in one round must not end the loop: the next round starts clean.
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut work)).is_err() {
            tracing::error!("a round of work stopped on a bug; carrying on");
        }
        let mut waited = began.elapsed();
        while waited < every && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
            waited += Duration::from_millis(200);
        }
    }
}

/// Runs the service until `stop` is set: for ever, as a service.
pub fn run(ctx: Arc<Ctx>, stop: Arc<AtomicBool>) -> Result<()> {
    bot::startup(&ctx)?;
    queue::recover(&ctx)?;
    let mut threads = Vec::new();
    {
        let (ctx, stop) = (ctx.clone(), stop.clone());
        threads.push(std::thread::Builder::new().name("telegram".into()).spawn(move || {
            let mut trouble = 0u32;
            while !stop.load(Ordering::Relaxed) {
                match bot::poll_once(&ctx, 25) {
                    Ok(()) => trouble = 0,
                    Err(error) => {
                        trouble += 1;
                        tracing::warn!("Telegram listening failed: {}", crate::log::clean(format!("{error:#}")));
                        // 2, 4, 8 ... at most 60 seconds, in slices so that a stop is heard.
                        let wait = (1u64 << trouble.min(6)).min(60);
                        for _ in 0..wait * 5 {
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(200));
                        }
                    }
                }
            }
        })?);
    }
    {
        let (ctx, stop) = (ctx.clone(), stop.clone());
        threads.push(std::thread::Builder::new().name("jobs".into()).spawn(move || {
            every(&stop, TICK, || {
                if let Err(error) = jobs::tick(&ctx) {
                    tracing::warn!("following the jobs failed: {}", crate::log::clean(format!("{error:#}")));
                }
                ctx.send_unsent(None);
            })
        })?);
    }
    {
        let (ctx, stop) = (ctx.clone(), stop.clone());
        threads.push(std::thread::Builder::new().name("posting".into()).spawn(move || {
            every(&stop, TICK, || {
                if let Err(error) = queue::tick(&ctx) {
                    tracing::warn!("posting round failed: {}", crate::log::clean(format!("{error:#}")));
                }
            })
        })?);
    }
    for thread in threads {
        let _ = thread.join();
    }
    Ok(())
}
