//! The debug log: one plain-text file a day, kept for a week, written by the engine, the command line and the app alike.
//!
//! It lives in `~/Library/Logs/<the product's folder name>/` (or in `logs/` under `CLIPKIT_HOME` when that is set, so that
//! tests and trial runs never write into the real one). A line is `time (UTC) LEVEL thread span{job id, video} module:
//! what happened`. The level is `info` unless `CLIPKIT_LOG` says otherwise (`CLIPKIT_LOG=debug`, or a full filter such as
//! `clipkit_engine::process=debug`).
//!
//! Two rules matter more than the rest:
//!
//! * **Logging never hurts the app.** If the folder cannot be made or written, nothing is logged and nothing is said; the
//!   writing happens on its own thread, and a line that cannot be kept up with is dropped rather than waited for.
//! * **Nothing secret and nothing private is written.** Every line passes through [`redact`] on its way to the file, and
//!   again when it is read back for "Copy recent logs". The code that logs never passes in a key, a prompt or a
//!   transcript: counts, ids and names of the app's own choices only.

mod redact;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use tracing::Subscriber;
use tracing_appender::non_blocking::{NonBlocking, NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::EnvFilter;

pub use redact::{arg_for_log, host_of, redact, shorten};

/// How many days of logs are kept.
const KEEP_FILES: usize = 7;
/// "Copy recent logs" gives this many lines.
pub const RECENT_LINES: usize = 500;
/// The most of one day's file that is read back for the lines above.
const READ_AT_MOST: u64 = 4 << 20;
/// The names (module paths) that are Clipkit's own, as opposed to the libraries it uses.
const OWN_TARGETS: [&str; 4] = ["clipkit_engine", "clipkit_desktop", "clipkit", "window"];

/// A time for a log line: seconds, to a hundredth.
pub fn secs(took: std::time::Duration) -> f64 {
    (took.as_secs_f64() * 100.0).round() / 100.0
}

/// The folder the logs are in.
pub fn dir() -> PathBuf {
    crate::paths::logs_dir()
}

/// The log files are called `<folder name>.<date>.log`.
fn prefix() -> &'static str {
    crate::brand::folder()
}

static GUARD: OnceLock<Mutex<Option<WorkerGuard>>> = OnceLock::new();

/// Starts the log for this program (`app` is what to call it in the first line). Safe to call more than once, and from
/// anything that starts: it does nothing the second time, and nothing at all if the log folder cannot be used.
pub fn init(app: &str) {
    let first = GUARD.set(Mutex::new(None)).is_ok();
    if !first {
        return;
    }
    let Some((subscriber, guard)) =
        build(&dir(), filter(std::env::var("CLIPKIT_LOG").ok().as_deref()))
    else {
        return;
    };
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        return;
    }
    if let Some(keep) = GUARD.get() {
        *keep.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(guard);
    }
    install_panic_hook();
    tracing::info!(app, pid = std::process::id(), folder = %dir().display(), "log started");
}

/// The first lines of a run of the app: what it is and what it is running on. The programs inside the app are looked for,
/// and started once to see that they run, in the background, so that opening the app does not wait for it.
pub fn log_start(app: &str, version: &str) {
    tracing::info!(
        app,
        version,
        system = crate::stats::machine(),
        arch = std::env::consts::ARCH,
        home = %crate::paths::home().display(),
        level = std::env::var("CLIPKIT_LOG").unwrap_or_default(),
        "starting"
    );
    let _ = std::thread::Builder::new()
        .name("self-check".into())
        .spawn(crate::tools::log_self_check);
}

/// Writes out what is waiting to be written. Call it before the program ends with `std::process::exit`, which would
/// otherwise cut the last lines off.
pub fn flush() {
    if let Some(keep) = GUARD.get() {
        drop(
            keep.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take(),
        );
    }
}

/// The subscriber that writes to the files in `folder`, and the guard that keeps its writer going. `None` when the
/// folder cannot be used.
fn build(folder: &Path, filter: EnvFilter) -> Option<(impl Subscriber + Send + Sync, WorkerGuard)> {
    // What is logged mentions folders and file names: the folder is for this user only.
    crate::paths::private_dir(folder).ok()?;
    let files = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(prefix())
        .filename_suffix("log")
        .max_log_files(KEEP_FILES)
        .build(folder)
        .ok()?;
    let (writer, guard) = NonBlockingBuilder::default().lossy(true).finish(files);
    let subscriber = tracing_subscriber::fmt()
        .with_writer(Redacting(writer))
        .with_ansi(false)
        .with_thread_names(true)
        .with_env_filter(filter)
        .finish();
    Some((subscriber, guard))
}

/// The filter for what `CLIPKIT_LOG` says. A bare level (`debug`) is for Clipkit's own code only: the libraries it uses
/// stay at warnings, so that the log is not buried. Anything else is taken as a full filter. Not understood is `info`.
fn filter(setting: Option<&str>) -> EnvFilter {
    let own = |level: &str| {
        let own = OWN_TARGETS
            .map(|target| format!("{target}={level}"))
            .join(",");
        EnvFilter::new(format!("warn,{own}"))
    };
    match setting.map(str::trim).filter(|text| !text.is_empty()) {
        None => own("info"),
        Some(level)
            if ["error", "warn", "info", "debug", "trace"]
                .contains(&level.to_lowercase().as_str()) =>
        {
            own(&level.to_lowercase())
        }
        Some(directives) => EnvFilter::try_new(directives).unwrap_or_else(|_| own("info")),
    }
}

/// A writer for one event: it holds what is written to it and gives it to the file, redacted, when it is dropped.
struct EventWriter {
    file: NonBlocking,
    text: Vec<u8>,
}

impl Write for EventWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.text.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for EventWriter {
    fn drop(&mut self) {
        let line = redact(&String::from_utf8_lossy(&self.text));
        let _ = self.file.write_all(line.as_bytes());
    }
}

/// Where every line goes through [`redact`] before the file.
#[derive(Clone)]
struct Redacting(NonBlocking);

impl<'a> MakeWriter<'a> for Redacting {
    type Writer = EventWriter;

    fn make_writer(&'a self) -> EventWriter {
        EventWriter {
            file: self.0.clone(),
            text: Vec::new(),
        }
    }
}

/// A panic is a bug someone will want to find later: where, and what it said.
fn install_panic_hook() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let place = info
            .location()
            .map_or_else(String::new, |at| format!("{}:{}", at.file(), at.line()));
        let said = info
            .payload()
            .downcast_ref::<&str>()
            .map(|text| text.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_default();
        tracing::error!(place, said, "panic");
        before(info);
    }));
}

/// The last `lines` lines of the logs, newest last, redacted: what "Copy recent logs" puts on the clipboard. Reaches back
/// over earlier days when today's file is short. Empty when there are no logs.
pub fn recent(lines: usize) -> String {
    recent_in(&dir(), lines)
}

fn recent_in(folder: &Path, lines: usize) -> String {
    let mut kept: Vec<String> = Vec::new();
    for file in log_files(folder).iter().rev() {
        let text = read_end(file, READ_AT_MOST);
        let mut earlier: Vec<String> = text.lines().map(tidy).collect();
        earlier.append(&mut kept);
        kept = earlier;
        if kept.len() >= lines {
            break;
        }
    }
    let from = kept.len().saturating_sub(lines);
    kept[from..].join("\n")
}

/// Text as it may leave this Mac: secrets taken out ([`redact`]) and the home folder written as `~`, so that a pasted line or a
/// report does not say whose Mac it is from. Any other `/Users/<name>` is made `~` too.
pub fn tidy(text: &str) -> String {
    static USERS: OnceLock<regex::Regex> = OnceLock::new();
    let home = crate::paths::user_home().display().to_string();
    let text = match home.as_str() {
        "" | "/" => redact(text),
        home => redact(text).replace(home, "~"),
    };
    let users =
        USERS.get_or_init(|| regex::Regex::new(r#"/Users/[^/\s"'<>]+"#).expect("users rule"));
    users.replace_all(&text, "~").into_owned()
}

/// The log files in `folder`, oldest first (the date is in the name, so the names sort in time order).
fn log_files(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix()) && name.ends_with(".log"))
        })
        .collect();
    files.sort();
    files
}

/// The last `days` days' log files as `(file name, text)`, newest last, each [`tidy`]; at most `most` bytes of text in all, taken
/// from the newest, so that a report cannot grow without end.
pub fn recent_days(days: usize, most: usize) -> Vec<(String, String)> {
    let mut left = most;
    let mut kept = Vec::new();
    for file in log_files(&dir()).iter().rev().take(days) {
        if left == 0 {
            break;
        }
        let text = tidy(&read_end(file, left.min(READ_AT_MOST as usize) as u64));
        left = left.saturating_sub(text.len());
        let name = file
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        kept.push((name, text));
    }
    kept.reverse();
    kept
}

/// The last `most` bytes of a file as text (starting at a whole line).
fn read_end(path: &Path, most: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let length = file.metadata().map_or(0, |meta| meta.len());
    let from = length.saturating_sub(most);
    if file.seek(SeekFrom::Start(from)).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    let _ = file.read_to_end(&mut bytes);
    let text = String::from_utf8_lossy(&bytes);
    match (from, text.split_once('\n')) {
        (0, _) | (_, None) => text.into_owned(),
        (_, Some((_cut, rest))) => rest.to_string(),
    }
}

/// The last `count` lines of `text`, each cut short, joined with ` | ` for one log line. Used for a program's complaint.
pub fn tail(text: &str, count: usize) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .collect();
    let from = lines.len().saturating_sub(count);
    lines[from..]
        .iter()
        .map(|line| shorten(line, 400))
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Gives the whole test run a subscriber of its own that takes every event at debug and writes none, once. Without one, a call site (the
/// place in the code that logs) that is first reached while the only subscribers alive belong to other tests, which filter by level (the
/// tests of the log's levels), is remembered by the tracing library as one nobody wants, and a test that logs there later and asks for
/// it by `capture` sees nothing. A subscriber that wants everything, for good, keeps that from happening.
#[cfg(test)]
fn keep_events_enabled() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = tracing::subscriber::set_global_default(
            tracing_subscriber::fmt()
                .with_writer(std::io::sink)
                .with_max_level(tracing::Level::DEBUG)
                .finish(),
        );
    });
}

#[cfg(not(test))]
fn keep_events_enabled() {}

/// Runs `body` with a log that goes to a string, for a test of what gets logged (in this crate and in the app's). Everything
/// is kept, at debug, and the text is redacted like the real log.
#[doc(hidden)]
pub fn capture(body: impl FnOnce()) -> String {
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Vec<u8>>>);
    impl Write for Memory {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    struct Each(Memory);
    impl Write for Each {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            let line = redact(&String::from_utf8_lossy(bytes));
            self.0.write_all(line.as_bytes())?;
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl<'a> MakeWriter<'a> for Memory {
        type Writer = Each;
        fn make_writer(&'a self) -> Each {
            Each(self.clone())
        }
    }
    keep_events_enabled();
    let memory = Memory::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(memory.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::DEBUG)
        .finish();
    tracing::subscriber::with_default(subscriber, body);
    let text = String::from_utf8_lossy(&memory.0.lock().unwrap()).into_owned();
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::{scratch, with_home};

    #[test]
    fn the_logs_are_under_the_product_folder_name_or_under_the_home_when_that_is_set() {
        with_home("logs-folder", || {
            assert_eq!(dir(), crate::paths::home().join("logs"));
        });
        // Not set: the Mac's own place for logs, named from app.json like the other folders.
        let before = std::env::var_os("CLIPKIT_HOME");
        let _turn = crate::process::HOME_TURN
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        std::env::remove_var("CLIPKIT_HOME");
        let real = dir();
        if let Some(value) = before {
            std::env::set_var("CLIPKIT_HOME", value);
        }
        #[cfg(target_os = "macos")]
        assert!(
            real.ends_with(format!("Library/Logs/{}", crate::brand::folder())),
            "{}",
            real.display()
        );
        #[cfg(not(target_os = "macos"))]
        assert!(real.ends_with("logs"), "{}", real.display());
    }

    #[test]
    fn lines_reach_the_file_redacted_and_an_unusable_folder_is_ignored() {
        let folder = scratch("logs-file").join("made-on-demand");
        let (subscriber, guard) = build(&folder, filter(None)).expect("a folder that can be made");
        tracing::subscriber::with_default(subscriber, || {
            let _job = tracing::info_span!("job", id = 7, kind = "find").entered();
            tracing::info!("asked https://api.example.com/v1/x?key=abc123 with Authorization: Bearer sk-live-1234567890");
            tracing::debug!("not at the default level");
        });
        drop(guard);
        let text = recent_in(&folder, 50);
        assert!(
            text.contains("INFO") && text.contains("job{id=7 kind=\"find\"}"),
            "{text}"
        );
        assert!(
            text.contains("https://api.example.com/v1/x?[query removed]"),
            "{text}"
        );
        assert!(
            !text.contains("abc123") && !text.contains("sk-live"),
            "{text}"
        );
        assert!(!text.contains("not at the default level"), "{text}");
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .flatten()
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names
                .iter()
                .all(|name| name.starts_with(prefix()) && name.ends_with(".log")),
            "{names:?}"
        );

        // A place that cannot be a folder: no log, and no trouble.
        let file = scratch("logs-blocked").join("a-file");
        std::fs::write(&file, "x").unwrap();
        assert!(build(&file.join("inside"), filter(None)).is_none());
    }

    #[test]
    fn the_level_comes_from_the_setting_and_is_for_clipkits_own_code() {
        // What reaches the file when four events are logged: ours and a library's, at info and at debug.
        let kept = |setting: Option<&str>| {
            let folder = scratch("logs-level");
            let (subscriber, guard) = build(&folder, filter(setting)).unwrap();
            tracing::subscriber::with_default(subscriber, || {
                tracing::info!(target: "clipkit_engine::make", "own-info");
                tracing::debug!(target: "clipkit_engine::make", "own-debug");
                tracing::info!(target: "ureq::stream", "lib-info");
                tracing::debug!(target: "ureq::stream", "lib-debug");
            });
            drop(guard);
            let text = recent_in(&folder, 50);
            ["own-info", "own-debug", "lib-info", "lib-debug"].map(|word| text.contains(word))
        };
        assert_eq!(kept(None), [true, false, false, false]);
        assert_eq!(kept(Some("debug")), [true, true, false, false]);
        assert_eq!(kept(Some("ureq=debug")), [false, false, true, true]);
        assert_eq!(
            kept(Some("this is not a filter [[[")),
            [true, false, false, false]
        );
    }

    #[test]
    fn a_job_span_puts_its_number_and_later_its_video_on_every_line() {
        let text = capture(|| {
            let job =
                tracing::info_span!("job", id = 4, kind = "find", video = tracing::field::Empty);
            let _in_job = job.enter();
            tracing::info!("before the video is known");
            tracing::Span::current().record("video", "youtube-abc123");
            tracing::info!("after");
        });
        let lines: Vec<&str> = text.lines().collect();
        assert!(
            lines[0].contains("job{id=4 kind=\"find\"}") && lines[0].contains("before"),
            "{text}"
        );
        assert!(
            lines[1].contains("id=4")
                && lines[1].contains("video=\"youtube-abc123\"")
                && lines[1].contains("after"),
            "{text}"
        );
    }

    #[test]
    fn recent_lines_come_from_the_newest_files_and_are_redacted_again() {
        let folder = scratch("logs-recent");
        let name = |day: &str| folder.join(format!("{}.{day}.log", prefix()));
        std::fs::write(name("2026-11-01"), "old 1\nold 2\n").unwrap();
        std::fs::write(name("2026-11-02"), "new 1\nnew token=hunter2 here\nnew 3\n").unwrap();
        std::fs::write(folder.join("unrelated.txt"), "not a log\n").unwrap();
        let home = crate::paths::user_home().display().to_string();
        std::fs::write(name("2026-11-03"), format!("saw {home}/Library/x\n")).unwrap();
        assert_eq!(recent_in(&folder, 1), "saw ~/Library/x");
        std::fs::remove_file(name("2026-11-03")).unwrap();
        assert_eq!(recent_in(&folder, 2), "new token=[redacted] here\nnew 3");
        assert_eq!(
            recent_in(&folder, 4),
            "old 2\nnew 1\nnew token=[redacted] here\nnew 3"
        );
        assert_eq!(recent_in(&scratch("logs-none"), 5), "");
    }

    #[test]
    fn a_programs_complaint_is_cut_to_its_last_lines() {
        let text = (1..=30).map(|n| format!("line {n}\n")).collect::<String>();
        assert_eq!(tail(&text, 3), "line 28 | line 29 | line 30");
        assert_eq!(tail("", 3), "");
        assert!(tail(&"x".repeat(1000), 1).chars().count() <= 401);
    }
}
