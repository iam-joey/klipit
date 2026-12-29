//! The chat editor in the app: one conversation about one clip, edited by the person's own Claude Code through the engine's tools.
//!
//! The screen asks with commands and hears back with `chat` events, the same way a job reports. All the work is the engine's
//! (`clipkit_engine::chat`); this file keeps what is open, runs a turn on its own thread, and turns what happens into messages.
//!
//! Only one chat is open at a time (opening another closes the first): a chat holds a clip in memory and, once it has been
//! written to, a Claude Code program that is only running while the chat is open. Closing the chat, or the app, ends the program.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use clipkit_engine::chat::claude::{self, Availability};
use clipkit_engine::chat::api_loop;
use clipkit_engine::chat::driver::{chat_options, split_choice, Driver, Event, Options, Spread, TurnRecord};
use clipkit_engine::chat::spread;
use clipkit_engine::paths;
use clipkit_engine::problem::{Code, Problem};
use clipkit_engine::results;
use clipkit_engine::settings;
use serde::Serialize;

use crate::events::{Host, CHAT_CHANNEL};
use crate::{blocking, problem, Core, Reply};

#[derive(Default)]
pub(crate) struct Chats {
    open: Mutex<Option<Open>>,
}

struct Open {
    key: String,
    clip: String,
    handle: Arc<Handle>,
}

struct Handle {
    driver: Mutex<Driver>,
    /// A turn is running: a second message waits for the first to end.
    busy: AtomicBool,
    cancel: Arc<AtomicBool>,
    folder: PathBuf,
    clip: String,
}

impl Handle {
    fn driver(&self) -> MutexGuard<'_, Driver> {
        self.driver
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Chats {
    fn open(&self) -> MutexGuard<'_, Option<Open>> {
        self.open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn handle(&self, key: &str, clip: &str) -> Reply<Arc<Handle>> {
        self.open()
            .as_ref()
            .filter(|open| open.key == key && open.clip == clip)
            .map(|open| open.handle.clone())
            .ok_or_else(|| {
                Problem::new(Code::BadInput, "That chat is not open.")
                    .fix("Open the chat of the clip again.")
            })
    }

    /// Ends the open chat of a video, if that is the one open, before the video's files are removed: it stops any turn that is
    /// running and lets go of the clip, so that nothing writes into the folder while it is being deleted. A turn that does not end
    /// within a few seconds is an error (the files are left alone).
    pub(crate) fn close_for(&self, key: &str) -> Reply<()> {
        let open = {
            let mut open = self.open();
            if open.as_ref().is_some_and(|open| open.key == key) {
                open.take()
            } else {
                None
            }
        };
        let Some(open) = open else {
            return Ok(());
        };
        open.handle.cancel.store(true, Ordering::Relaxed);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(5) && open.handle.busy.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if open.handle.busy.load(Ordering::Relaxed) {
            return Err(Problem::new(Code::Busy, "A chat edit of this video is still finishing.")
                .fix("Wait a moment and try again."));
        }
        open.handle.driver().close();
        Ok(())
    }

    /// The video whose chat is open, if one is.
    pub(crate) fn open_key(&self) -> Option<String> {
        self.open().as_ref().map(|open| open.key.clone())
    }

    /// Ends the open chat (and the program it started). Called when the app closes.
    pub(crate) fn close_all(&self) {
        let Some(open) = self.open().take() else {
            return;
        };
        open.handle.cancel.store(true, Ordering::Relaxed);
        // A turn that is running notices within a moment and ends its program; the program is ended with the driver.
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(2) && open.handle.busy.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        open.handle.driver().close();
    }
}

/// What the window hears while a turn runs.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Message<'a> {
    Started {
        key: &'a str,
        clip: &'a str,
        turn: u32,
    },
    Event {
        key: &'a str,
        clip: &'a str,
        turn: u32,
        event: &'a Event,
    },
    Done {
        key: &'a str,
        clip: &'a str,
        turn: &'a TurnView,
        can_undo: bool,
        can_redo: bool,
    },
    Failed {
        key: &'a str,
        clip: &'a str,
        problem: &'a Problem,
    },
}

/// A turn as the window gets it: the record, and whether its change can be made on the other clips too.
#[derive(Serialize)]
struct TurnView {
    #[serde(flatten)]
    turn: TurnRecord,
    carries: bool,
}

impl TurnView {
    fn of(turn: &TurnRecord) -> Self {
        Self {
            carries: !turn.direct && turn.edits.is_some() && !spread::replayable(turn).is_empty(),
            turn: turn.clone(),
        }
    }
}

#[derive(Serialize)]
pub struct ChatModel {
    /// What is saved and sent back: Claude Code's model id as it always was, else `provider:model`.
    id: String,
    label: &'static str,
    note: &'static str,
    /// Where it runs: `claude` (Claude Code) or an API provider's id.
    provider: &'static str,
    /// `$`, `$$`, `$$$`; empty for Claude Code, which a plan pays for.
    cost: &'static str,
}

fn models() -> Vec<ChatModel> {
    chat_options().into_iter().map(|option| ChatModel { id: option.value(), label: option.label, note: option.note, provider: option.provider, cost: option.cost }).collect()
}

/// Everything the window shows when a chat opens.
#[derive(Serialize)]
pub struct ChatView {
    key: String,
    clip: String,
    /// The clip's hook title.
    title: String,
    model: String,
    models: Vec<ChatModel>,
    turns: Vec<TurnView>,
    can_undo: bool,
    can_redo: bool,
    /// The newest preview made for the clip as it is now, when there is one.
    preview: Option<String>,
    /// How many other clips this video has, for "apply to all clips".
    others: usize,
    busy: bool,
}

fn view(key: &str, handle: &Handle) -> ChatView {
    let driver = handle.driver();
    let chat = driver
        .chat()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    ChatView {
        key: key.to_string(),
        clip: handle.clip.clone(),
        title: chat.clip().hook.lines.join(" "),
        model: driver.choice(),
        models: models(),
        turns: driver.history.turns.iter().map(TurnView::of).collect(),
        can_undo: chat.can_undo(),
        can_redo: chat.can_redo(),
        preview: chat.latest_preview().map(|file| file.display().to_string()),
        others: spread::others(&handle.folder, &handle.clip).map_or(0, |others| others.len()),
        busy: handle.busy.load(Ordering::Relaxed),
    }
}

impl Core {
    /// Whether the chat can be used: Claude Code installed, new enough, signed in. Takes a second or so (it asks the program).
    pub async fn chat_status(&self) -> Reply<Availability> {
        blocking(|| {
            let saved = settings::load();
            Ok(match saved.chat_provider().as_str() {
                "claude" => claude::check(),
                provider => api_loop::check(provider),
            })
        })
        .await
    }

    /// The models the chat can run on, and which is chosen.
    pub async fn chat_models(&self) -> Reply<Vec<ChatModel>> {
        Ok(models())
    }

    /// Opens the chat of a clip (closing any other), with what was said before. No program is started until the first message.
    pub async fn chat_open(&self, key: String, clip: String) -> Reply<ChatView> {
        if self.runner.current().is_some_and(|job| job.video_key.as_deref() == Some(key.as_str())) {
            return Err(Problem::new(Code::Busy, "The clips of this video are being made right now.").fix("Open the chat when that is done."));
        }
        // The same chat again: no change.
        if let Ok(handle) = self.chats.handle(&key, &clip) {
            return Ok(view(&key, &handle));
        }
        let previous = self.chats.open().take();
        let folder = results::folder_of(&key);
        let (opened_key, opened_clip) = (key.clone(), clip.clone());
        let handle = blocking(move || -> Reply<Arc<Handle>> {
            if let Some(previous) = previous {
                previous.handle.cancel.store(true, Ordering::Relaxed);
                previous.handle.driver().close();
            }
            let saved = settings::load();
            let driver = Driver::open(&paths::home(), &folder, &format!("{opened_clip}.json"), Options::new(saved.chat_model()).via(&saved.chat_provider())).map_err(problem)?;
            Ok(Arc::new(Handle { cancel: driver.cancel_flag(), driver: Mutex::new(driver), busy: AtomicBool::new(false), folder, clip: opened_clip }))
        })
        .await?;
        let shown = view(&key, &handle);
        *self.chats.open() = Some(Open { key: opened_key, clip: handle.clip.clone(), handle });
        Ok(shown)
    }

    /// Closes the chat: the program it started ends, and its history stays on the disk.
    pub async fn chat_close(&self, key: String, clip: String) -> Reply<()> {
        let open = {
            let mut open = self.chats.open();
            if open.as_ref().is_some_and(|open| open.key == key && open.clip == clip) {
                open.take()
            } else {
                None
            }
        };
        if let Some(open) = open {
            open.handle.cancel.store(true, Ordering::Relaxed);
            // The program ends when the last holder lets go of the driver: a running turn sees the stop and lets go.
            let _ = blocking(move || {
                open.handle.driver().close();
                Ok(())
            })
            .await;
        }
        Ok(())
    }

    /// Stops the turn that is running: the program is ended, and what it already changed stays (and can be undone).
    pub async fn chat_stop(&self, key: String, clip: String) -> Reply<()> {
        self.chats.handle(&key, &clip)?.cancel.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Chooses the model the chat runs on (Sonnet or Haiku). Takes effect from the next message.
    pub async fn chat_set_model(&self, model: String) -> Reply<settings::Settings> {
        let mut saved = settings::load();
        let (provider, model) = split_choice(&model);
        saved.chat_model = Some(model);
        saved.chat_provider = Some(provider);
        settings::save(&saved).map_err(problem)?;
        let saved = settings::load();
        if let Some(open) = self.chats.open().as_ref() {
            // A turn that is running goes on with the model it began with.
            if !open.handle.busy.load(Ordering::Relaxed) {
                open.handle.driver().set_engine(&saved.chat_provider(), &saved.chat_model());
            }
        }
        Ok(saved)
    }

    /// The person said something. Returns at once; the answer comes as `chat` messages.
    pub async fn chat_send(&self, key: String, clip: String, text: String) -> Reply<()> {
        let handle = self.chats.handle(&key, &clip)?;
        tracing::info!(chars = text.chars().count(), "chat message sent");
        start(self.host.clone(), handle, key, Work::Say(text))
    }

    /// Takes back the last change (the same as saying "undo", without asking the model).
    pub async fn chat_undo(&self, key: String, clip: String) -> Reply<()> {
        let handle = self.chats.handle(&key, &clip)?;
        start(self.host.clone(), handle, key, Work::Undo)
    }

    pub async fn chat_redo(&self, key: String, clip: String) -> Reply<()> {
        let handle = self.chats.handle(&key, &clip)?;
        start(self.host.clone(), handle, key, Work::Redo)
    }

    /// Makes the change of turn `turn` (a look, a caption style, a layout) on the video's other clips too.
    pub async fn chat_apply_to_all(&self, key: String, clip: String, turn: u32) -> Reply<()> {
        let handle = self.chats.handle(&key, &clip)?;
        start(self.host.clone(), handle, key, Work::ApplyToAll(turn))
    }

    /// Takes the change of turn `turn` back on the other clips it was applied to.
    pub async fn chat_undo_on_all(&self, key: String, clip: String, turn: u32) -> Reply<()> {
        let handle = self.chats.handle(&key, &clip)?;
        start(self.host.clone(), handle, key, Work::UndoOnAll(turn))
    }
}

enum Work {
    Say(String),
    Undo,
    Redo,
    ApplyToAll(u32),
    UndoOnAll(u32),
}

/// Runs `work` on a thread of its own and reports with `chat` messages. Returns at once.
fn start(host: Host, handle: Arc<Handle>, key: String, work: Work) -> Reply<()> {
    if handle
        .busy
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(
            Problem::new(Code::Busy, "The last message is still being worked on.")
                .fix("Wait for it to finish, or press Stop."),
        );
    }
    std::thread::spawn(move || {
        let mut driver = handle.driver();
        let clip = handle.clip.clone();
        let turn = driver.history.turns.last().map_or(1, |turn| turn.n + 1);
        let send = |message: &Message| {
            host.send(CHAT_CHANNEL, message);
        };
        send(&Message::Started {
            key: &key,
            clip: &clip,
            turn,
        });
        let mut show = |event: Event| {
            send(&Message::Event {
                key: &key,
                clip: &clip,
                turn,
                event: &event,
            })
        };
        let result = match work {
            Work::Say(text) => driver.turn(&text, &mut show),
            Work::Undo => driver.direct("/undo", &mut show),
            Work::Redo => driver.direct("/redo", &mut show),
            Work::ApplyToAll(n) => apply_to_all(&mut driver, &handle, n),
            Work::UndoOnAll(n) => undo_on_all(&mut driver, &handle, n),
        };
        let (can_undo, can_redo) = {
            let chat = driver
                .chat()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (chat.can_undo(), chat.can_redo())
        };
        match &result {
            Ok(turn) => send(&Message::Done {
                key: &key,
                clip: &clip,
                turn: &TurnView::of(turn),
                can_undo,
                can_redo,
            }),
            Err(error) => send(&Message::Failed {
                key: &key,
                clip: &clip,
                problem: &Problem::of(error),
            }),
        }
        drop(driver);
        handle.busy.store(false, Ordering::Release);
    });
    Ok(())
}

fn apply_to_all(driver: &mut Driver, handle: &Handle, n: u32) -> anyhow::Result<TurnRecord> {
    let origin = driver
        .history
        .turns
        .iter()
        .find(|turn| turn.n == n)
        .cloned()
        .ok_or_else(|| Problem::new(Code::BadInput, "That turn is not in this chat."))?;
    let calls = spread::replayable(&origin);
    if calls.is_empty() {
        return Err(Problem::new(
            Code::BadInput,
            "Nothing in that change carries over to the other clips.",
        )
        .fix("Cuts and effects at a moment belong to this clip. A look, a caption style or a layout carry over.")
        .into());
    }
    let label = format!(
        "Applied from another clip: {}",
        origin.edits.as_ref().map_or_else(
            || "the same change".to_string(),
            |edits| edits.notes.join(", ")
        )
    );
    let done: Vec<Spread> = spread::apply(
        &paths::home(),
        &handle.folder,
        driver.model(),
        &handle.clip,
        &label,
        &calls,
    )?;
    driver.record_spread(n, done)
}

fn undo_on_all(driver: &mut Driver, handle: &Handle, n: u32) -> anyhow::Result<TurnRecord> {
    let origin = driver
        .history
        .turns
        .iter()
        .find(|turn| turn.n == n)
        .cloned()
        .ok_or_else(|| Problem::new(Code::BadInput, "That turn is not in this chat."))?;
    spread::undo(
        &paths::home(),
        &handle.folder,
        driver.model(),
        &origin.spread,
    )?;
    driver.record_spread(n, Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn turn(tools: serde_json::Value, edited: bool, direct: bool) -> TurnRecord {
        let mut turn = TurnRecord::new(1, "x", 0);
        turn.tools = serde_json::from_value(tools).unwrap();
        turn.edits = edited.then(|| clipkit_engine::chat::session::TurnEdits {
            turn: 1,
            steps: 1,
            notes: vec!["look warm".into()],
        });
        turn.direct = direct;
        turn
    }

    fn call(name: &str, input: serde_json::Value) -> serde_json::Value {
        json!({"name": name, "input": input, "is_error": false, "answer": "", "answer_chars": 0})
    }

    #[test]
    fn only_a_turn_with_a_change_that_means_the_same_on_any_clip_offers_apply_to_all() {
        let look = turn(
            json!([call("set_look", json!({"name": "warm"}))]),
            true,
            false,
        );
        assert!(TurnView::of(&look).carries);
        let cut = turn(
            json!([call("cut_range", json!({"start": 4.0, "end": 4.8}))]),
            true,
            false,
        );
        assert!(
            !TurnView::of(&cut).carries,
            "a cut at a time is this clip's"
        );
        // Nothing changed, or it was a button: nothing to carry.
        let nothing = turn(
            json!([call("set_look", json!({"name": "warm"}))]),
            false,
            false,
        );
        assert!(!TurnView::of(&nothing).carries);
        let undo = turn(json!([]), true, true);
        assert!(!TurnView::of(&undo).carries);
    }

    #[test]
    fn what_the_window_hears_has_one_shape_for_each_kind_of_message() {
        let started = serde_json::to_value(Message::Started {
            key: "k",
            clip: "c",
            turn: 2,
        })
        .unwrap();
        assert_eq!(
            started,
            json!({"type": "started", "key": "k", "clip": "c", "turn": 2})
        );
        let event = Event::Chip {
            chip: clipkit_engine::chat::chips::Chip::done("Look: warm"),
        };
        let heard = serde_json::to_value(Message::Event {
            key: "k",
            clip: "c",
            turn: 2,
            event: &event,
        })
        .unwrap();
        assert_eq!(heard["type"], "event");
        assert_eq!(heard["event"]["type"], "chip");
        assert_eq!(heard["event"]["chip"]["text"], "Look: warm");
        let done = serde_json::to_value(Message::Done {
            key: "k",
            clip: "c",
            turn: &TurnView::of(&turn(json!([]), false, false)),
            can_undo: true,
            can_redo: false,
        })
        .unwrap();
        // The record's own fields sit beside `carries`, not under another name.
        assert_eq!(done["turn"]["carries"], false);
        assert_eq!(done["turn"]["n"], 1);
        assert_eq!(done["can_undo"], true);
    }

    #[test]
    fn a_chat_that_is_not_open_says_so_and_closing_nothing_is_fine() {
        let chats = Chats::default();
        let error = chats.handle("youtube-x", "1-a").err().unwrap();
        assert_eq!(error.code, Code::BadInput);
        chats.close_all();
    }
}
