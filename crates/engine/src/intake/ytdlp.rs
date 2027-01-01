//! Downloading from links with yt-dlp.
//!
//! Clipkit keeps its own copy of yt-dlp in its tools folder, starting from the one that ships inside the app,
//! and refreshes it once a day, because video sites change often and an old copy stops working.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, Context, Result};
use serde_json::Value;

use super::route::{self, Net, Route};
use super::{
    age_restricted, blocked, download_failed, geo_blocked, gone, link_key, media, no_internet,
    kick, not_a_video, private, rate_limited, subscribers_only, twitch, Chapter, Downloader, Kind, Progress, Step, VideoInfo, Want,
};
use crate::model::untrusted;
use crate::problem::{Code, Problem};
use crate::process::{is_stall, run, run_cancellable, run_watched, stall, Output};
use crate::tools;
use crate::{download, paths};

const RELEASES: &str = "https://github.com/yt-dlp/yt-dlp/releases";
/// yt-dlp is a folder, `tools/yt-dlp`, holding the program (also called `yt-dlp`) and the libraries it loads. It is the "onedir"
/// build: the one-file build unpacks itself into a temporary folder on every start, which took ten seconds each time.
const PROGRAM: &str = "yt-dlp";
/// The release's download of that build for this system, and the name its program has inside it.
#[cfg(target_os = "macos")]
const RELEASE: (&str, &str) = ("yt-dlp_macos.zip", "yt-dlp_macos");
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const RELEASE: (&str, &str) = ("yt-dlp_linux_aarch64.zip", "yt-dlp_linux_aarch64");
#[cfg(all(target_os = "linux", not(target_arch = "aarch64")))]
const RELEASE: (&str, &str) = ("yt-dlp_linux.zip", "yt-dlp_linux");
#[cfg(windows)]
const RELEASE: (&str, &str) = ("yt-dlp_win.zip", "yt-dlp.exe");
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
const RELEASE: (&str, &str) = ("yt-dlp_linux.zip", "yt-dlp_linux");
const ARCHIVE: &str = RELEASE.0;
const ARCHIVE_PROGRAM: &str = RELEASE.1;
/// The program's file name in its folder: `yt-dlp`, and on Windows `yt-dlp.exe` (a program there is a file with that ending).
const PROGRAM_FILE: &str = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
const REFRESH_EVERY: Duration = Duration::from_secs(24 * 3600);
/// A site's media links stop working after a few hours, so saved details are
/// only reused while they are fresh.
const DETAILS_LAST: Duration = Duration::from_secs(3 * 3600);
/// The most sound-only download that is accepted (a day of speech is about 1.4 GB): a link to something endless must not fill the disk.
const MOST_AUDIO: &str = "4G";
/// How long yt-dlp may print nothing before a download is taken to be stuck. Progress lines come every moment while data
/// arrives; the quietest stretch of a healthy one is joining a long video's picture and sound, which takes far less.
const STALL_AFTER: Duration = Duration::from_secs(240);
/// How many times a download that got stuck is started again before the person is told.
const STALL_TRIES: usize = 3;
/// How many seconds yt-dlp, and the ffmpeg it runs to cut a part out of a stream, wait for the site to send or take a piece
/// before giving up: without it a connection that goes quiet is waited for forever. `CLIPKIT_NETWORK_TIMEOUT_SECS` changes
/// it (the tests use it to wait seconds, not half a minute).
const NETWORK_TIMEOUT_SECS: u64 = 30;
/// A part that came out shorter than this much of what was asked for was cut off by a stall.
const MOST_MISSING: f64 = 0.15;
const PROGRESS_MARK: &str = "CLIPKIT|";
const FILE_MARK: &str = "CLIPKIT_FILE|";

pub struct YtDlp;

/// What has gone through a proxy since it was last taken, in bytes: every try, whether or not it worked.
static PROXIED: AtomicU64 = AtomicU64::new(0);
/// About what reading a video's page takes.
const PAGE_BYTES: u64 = 1_500_000;

/// The bytes that went through a proxy since this was last asked, where every one is paid for.
pub fn take_proxied() -> u64 {
    PROXIED.swap(0, Ordering::SeqCst)
}

fn count(route: &Route, bytes: u64) {
    if route.proxied() {
        PROXIED.fetch_add(bytes, Ordering::SeqCst);
    }
}

/// The bytes of the files in `folder` whose names start with `stem` and a dot: what a download has saved, whole or part.
fn saved(dest: &Path) -> Vec<(PathBuf, u64)> {
    let (Some(folder), Some(stem)) = (dest.parent(), dest.file_name().and_then(|name| name.to_str())) else { return Vec::new() };
    let stem = format!("{stem}.");
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(|name| name.starts_with(&stem)))
        .filter_map(|entry| entry.metadata().ok().filter(|found| found.is_file()).map(|found| (entry.path(), found.len())))
        .collect()
}

fn saved_bytes(dest: &Path) -> u64 {
    saved(dest).iter().map(|file| file.1).sum()
}

/// How much of `file` was among `there`: its part, which is what a download carries on from, or the whole of it.
fn kept(there: &[(PathBuf, u64)], file: &str) -> u64 {
    let Some(name) = Path::new(file).file_name() else { return 0 };
    let mut part = name.to_os_string();
    part.push(".part");
    let of = |name: &std::ffi::OsStr| there.iter().find(|found| found.0.file_name() == Some(name)).map(|found| found.1);
    of(&part).or_else(|| of(name)).unwrap_or(0)
}

/// A flag that is never set, for the downloads that cannot be stopped.
static NEVER: AtomicBool = AtomicBool::new(false);

impl Downloader for YtDlp {
    fn info(&self, url: &str) -> Result<VideoInfo> {
        // A Kick link with an earlier kind of id is the same stream under a current one: that is the link everything after this uses.
        let url = &current_link(url);
        parse_info(&details(url)?, url)
    }

    fn audio(
        &self,
        url: &str,
        folder: &Path,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<PathBuf> {
        let out = download(url, &NEVER, &folder.join("audio"), on_progress, &|command, route| {
            command.args([
                "-f",
                audio_format(route.proxied()),
                "--max-filesize",
                MOST_AUDIO,
                "--print",
                &format!("after_move:{FILE_MARK}%(filepath)s"),
            ]);
            command.arg("-o").arg(folder.join("audio.%(ext)s"));
            // Kick hands a recording out slowly, one piece at a time: several at once make a stream's sound come in minutes and not an hour.
            if site_tag_of(url) == "kick" {
                command.args(["--concurrent-fragments", "6"]);
            }
        }, &|| Ok(()))?;
        out.stdout
            .lines()
            .find_map(|line| line.strip_prefix(FILE_MARK))
            .map(PathBuf::from)
            .ok_or_else(|| anyhow!("yt-dlp finished without saving the audio."))
    }

    fn section(
        &self,
        url: &str,
        (start, end): (f64, f64),
        want: Want,
        dest: &Path,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(Progress),
    ) -> Result<()> {
        let format = section_format(want);
        let configure = |command: &mut Command, _: &Route| {
            // A try that was cut off leaves its part behind, and it would be taken for the one asked for now.
            let _ = std::fs::remove_file(dest);
            for (left, _) in saved(&dest.with_extension("")) {
                let _ = std::fs::remove_file(left);
            }
            command.args(["-f", &format, "--merge-output-format", "mp4"]);
            command.args(["--download-sections", &format!("*{start:.3}-{end:.3}")]);
            command.arg("-o").arg(dest.with_extension("%(ext)s"));
        };
        download(url, cancel, &dest.with_extension(""), on_progress, &configure, &|| {
            if !dest.is_file() {
                return Err(anyhow!(
                    "yt-dlp finished without saving that part of the video."
                ));
            }
            // ffmpeg ends a stream that went quiet cleanly, with what it has: a part much shorter than asked for was cut off.
            let got = media::probe(dest)?.duration;
            if got < (end - start) * (1.0 - MOST_MISSING) - 1.0 {
                return Err(cut_off(got, end - start));
            }
            Ok(())
        })?;
        Ok(())
    }

    fn captions(&self, url: &str, language: &str, dest: &Path) -> Result<bool> {
        // The "-orig" track is the speech as spoken; the plain one can be a translation.
        let tracks = [format!("{language}-orig"), language.to_string()];
        let base = dest.with_extension("");
        download(url, &NEVER, &base, &mut |_| {}, &|command, _| {
            command.args([
                "--skip-download",
                "--write-auto-subs",
                "--sub-format",
                "json3",
                "--sub-langs",
                &tracks.join(","),
            ]);
            command.arg("-o").arg(&base);
        }, &|| Ok(()))?;
        // yt-dlp adds the track's name to each file it saves: captions.en-orig.json3
        let saved = tracks.map(|track| base.with_extension(format!("{track}.json3")));
        let Some(best) = saved.iter().find(|file| file.is_file()) else {
            return Ok(false);
        };
        std::fs::rename(best, dest)?;
        for file in &saved {
            let _ = std::fs::remove_file(file);
        }
        Ok(true)
    }
}

/// What to download for the sound alone. A site that has no sound-only stream (a Twitch clip) gives its smallest whole
/// video, and the sound is taken from it. Through a paid proxy (`lean`) the smaller stream is taken first, about 25 MB an
/// hour instead of 60: plenty for speech.
fn audio_format(lean: bool) -> &'static str {
    if lean {
        "ba[abr<=80][ext=m4a]/ba[abr<=80]/ba[ext=m4a]/ba/w"
    } else {
        "ba[ext=m4a]/ba/w"
    }
}

/// What to download for a picture as tall as `want` says: the common H.264 where there is a choice, which every Mac plays and
/// decodes fast. Sites have no H.264 above 1080, so for a taller picture asking for it would quietly give 1080: the best
/// picture within the height is taken in whatever codec it comes. With a floor, a picture at least that tall comes first, in
/// any codec (a wide movie's tall enough picture is not H.264); when the site has none that tall, the best there is.
fn section_format(want: Want) -> String {
    let Want {
        max_height,
        min_height,
    } = want;
    let h264 = if max_height > 1080 {
        ""
    } else {
        "[vcodec^=avc1]"
    };
    let within = format!("[height<={max_height}]");
    let floor = if min_height > 0 {
        format!("[height>={min_height}]")
    } else {
        String::new()
    };
    let best_within = if floor.is_empty() {
        String::new()
    } else {
        format!("bv*{within}+ba/")
    };
    format!("bv*{within}{floor}{h264}+ba[ext=m4a]/bv*{within}{floor}+ba/{best_within}b{within}/b")
}

/// Runs one download, reporting progress. `configure` adds what to fetch and
/// where to put it.
///
/// The details saved by [`YtDlp::info`] are tried first, which skips a round
/// trip to the site. If they have gone stale the site is asked again. `check`
/// looks at what a try saved: one it finds cut off is made again. `dest` is where it saves, without the ending.
fn download(
    url: &str,
    cancel: &AtomicBool,
    dest: &Path,
    on_progress: &mut dyn FnMut(Progress),
    configure: &dyn Fn(&mut Command, &Route),
    check: &dyn Fn() -> Result<()>,
) -> Result<Output> {
    ensure_link(url)?;
    let net = Net::from_env();
    persist(&net, url, |route| {
        let mut attempt = |page: u64, source: &dyn Fn(&mut Command)| -> Result<Output> {
            let mut command = base_command(route)?;
            // `--progress` keeps the progress lines coming when `--print` makes yt-dlp quiet.
            command.args(["--progress", "--newline", "--progress-template"]);
            command.arg(format!("download:{PROGRESS_MARK}%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s|%(progress.downloaded_bytes)s|%(progress.filename)s"));
            configure(&mut command, route);
            source(&mut command);
            let there = saved(dest);
            let before: u64 = there.iter().map(|file| file.1).sum();
            // When a site will not carry on from the part on disk, the file is written from its start, and it grows by less than
            // what arrived. yt-dlp's count of a file's bytes falls back when that happens: what it had replaced is added to the
            // growth. Each file has its own count: a try can fetch two, or save under another name than the one before it.
            let (mut high, mut lost) = (BTreeMap::new(), 0);
            let ran = run_watched(
                &mut command,
                net.download_limit(url, Duration::from_secs(2 * 3600)),
                STALL_AFTER,
                cancel,
                |line| {
                    if let Some((got, file)) = downloaded_bytes(line) {
                        let high = high.entry(file.to_string()).or_insert_with(|| kept(&there, file));
                        // Only a fall to under half: a piece of a stream that is fetched again makes the count dip a little.
                        if got < *high / 2 {
                            lost += *high;
                            *high = got;
                        }
                        *high = got.max(*high);
                    }
                    if let Some((percent, detail)) = parse_progress(line) {
                        on_progress(Progress {
                            percent: Some(percent),
                            detail,
                            ..Progress::step(Step::Download)
                        });
                    }
                },
            );
            // Counted however the try ended: what arrived is paid for.
            count(route, page + (saved_bytes(dest) + lost).saturating_sub(before));
            let out = ran?;
            if out.success {
                Ok(out)
            } else {
                Err(route.explain(&out.stderr).into())
            }
        };
        let details = details_file(url);
        let mut saved = None;
        if age(&details).is_some_and(|age| age < DETAILS_LAST) {
            match attempt(0, &|command| {
                command.arg("--load-info-json").arg(&details);
            }) {
                Ok(out) => saved = Some(out),
                // Starting again from the site's own answer is for details gone stale; a stall, or a stop asked for, is told as it is.
                Err(error) if is_stall(&error) || Problem::is_cancelled(&error) => {
                    return Err(error)
                }
                Err(_) => {}
            }
        }
        let out = match saved {
            Some(out) => out,
            None => attempt(PAGE_BYTES, &|command| {
                // After `--` it is a link and nothing else, whatever it looks like.
                command.arg("--").arg(url);
            })?,
        };
        check()?;
        Ok(out)
    })
}

/// The try that last worked for each link fetched through a route, so that its later downloads start there.
static WORKED: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

fn worked(url: &str) -> usize {
    WORKED.lock().unwrap_or_else(PoisonError::into_inner).get(url).copied().unwrap_or(0)
}

/// Runs `once` until it works. With nothing set in `net` (a person's own computer) only a stall is tried again. From a server
/// each further try takes another route (proxy address, player client), a few times at most, and only for what another route
/// could get past.
fn persist<T>(net: &Net, url: &str, mut once: impl FnMut(&Route) -> Result<T>) -> Result<T> {
    if !net.applies(url) {
        let direct = Route::default();
        return retrying_stalls(STALL_TRIES, url, || once(&direct));
    }
    let first = worked(url);
    let mut tried = 1;
    loop {
        let attempt = first + tried - 1;
        let route = net.route(url, attempt)?;
        match once(&route) {
            Ok(done) => {
                WORKED.lock().unwrap_or_else(PoisonError::into_inner).insert(url.to_string(), attempt);
                return Ok(done);
            }
            Err(error) if tried < net.tries() && route::worth_another(&error, &route) => {
                tracing::warn!(
                    host = crate::logging::host_of(url),
                    attempt = tried,
                    tries = net.tries(),
                    "trying another way: {error:#}"
                );
                std::thread::sleep(net.pause * tried as u32);
                tried += 1;
            }
            Err(error) if is_stall(&error) => return Err(stuck(url, &error)),
            Err(error) => return Err(error),
        }
    }
}

/// Runs `once` again when it got stuck (said nothing, or came out cut off), up to `tries` times in all, and then says so
/// plainly. Anything else it fails with is returned as it is.
fn retrying_stalls<T>(tries: usize, url: &str, mut once: impl FnMut() -> Result<T>) -> Result<T> {
    let mut last = None;
    for attempt in 1..=tries {
        match once() {
            Err(error) if is_stall(&error) => {
                tracing::warn!(
                    host = crate::logging::host_of(url),
                    attempt,
                    tries,
                    "download stalled: {error:#}"
                );
                last = Some(error)
            }
            other => return other,
        }
    }
    Err(match last {
        Some(error) => stuck(url, &error),
        None => anyhow!("no try was made"),
    })
}

/// What the person is told when every try got stuck.
fn stuck(url: &str, error: &anyhow::Error) -> anyhow::Error {
    let site = site_label(site_tag_of(url));
    Problem::new(Code::Interrupted, format!("{site} stopped sending the video, and did not start again.")).fix("Check the internet connection and press Try again. A busy site often carries on a minute later.").detail(format!("{error:#}")).into()
}

/// What a web address has between `//` and its path: the host, with any port, name and password.
fn authority(url: &str) -> &str {
    url.split_once("//").and_then(|(_, rest)| rest.split(['/', '?', '#']).next()).unwrap_or_default()
}

/// yt-dlp's name for the site a link is on ("youtube", "twitch", "kick"), or nothing when it is not one that is known.
pub(crate) fn site_tag_of(url: &str) -> &str {
    let authority = authority(url);
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    // `youtube.com:x@other.host` is a link to `other.host`: with a name or password in it a link is taken for no site.
    if authority.contains('@') || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return "";
    }
    let host = host.to_ascii_lowercase();
    match host.strip_prefix("www.").unwrap_or(&host) {
        "youtube.com" | "m.youtube.com" | "youtu.be" => "youtube",
        host if host.ends_with("twitch.tv") => "twitch",
        "kick.com" => "kick",
        _ => "",
    }
}

/// The error for a part that came out much shorter than asked for: the site stopped sending it part-way and ffmpeg
/// (whose own read timeout ended the wait) kept what it had.
fn cut_off(got: f64, wanted: f64) -> anyhow::Error {
    stall(
        Problem::new(
            Code::Interrupted,
            "The video site stopped sending a part of the video before it was all there.",
        )
        .fix("Try again.")
        .detail(format!("got {got:.1} s of {wanted:.1} s")),
    )
}

/// Only a web address goes to yt-dlp as the video to fetch: a "link" that starts with `-` would be one of yt-dlp's own options
/// (`--exec` runs any command), and any other scheme or a file path would make it read this Mac. A link with a name or password
/// in it is refused too: it can be made to look like a link to another site.
pub(crate) fn ensure_link(url: &str) -> Result<()> {
    if (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(char::is_control)
        && !authority(url).contains('@')
    {
        return Ok(());
    }
    Err(not_a_video().into())
}

/// Everything the site says about a video, asked of it now.
pub fn details(url: &str) -> Result<Value> {
    if let Some(blocked) = simulated_block() {
        return Err(blocked.into());
    }
    ensure_link(url)?;
    if let Some(refused) = twitch::refuse(url).or_else(|| kick::refuse(url)) {
        return Err(refused.into());
    }
    // Asked a moment ago (the Home screen's guess, or an earlier run): not asked again.
    let saved = details_file(url);
    if age(&saved).is_some_and(|age| age < DETAILS_LAST) {
        if let Some(value) = paths::read_json::<Value>(&saved) {
            return Ok(value);
        }
    }
    let net = Net::from_env();
    let out = persist(&net, url, |route| {
        let mut command = base_command(route)?;
        command.args(["--dump-single-json", "--"]).arg(url);
        count(route, PAGE_BYTES);
        let out = run(&mut command, None, net.details_limit(url, Duration::from_secs(180)))?;
        if !out.success {
            return Err(route.explain(&out.stderr).into());
        }
        Ok(out)
    })?;
    let json = out.stdout.trim();
    let mut value: Value =
        serde_json::from_str(json).context("yt-dlp printed details that are not JSON")?;
    if value["is_live"].as_bool() == Some(true) {
        return Err(twitch::live_stream(
            "This is a live stream, and live streams aren't supported yet.",
        )
        .into());
    }
    add_site_facts(&mut value)?;
    // Kept so the downloads that follow do not ask the site for them again.
    let _ = paths::write_atomic(&details_file(url), &value.to_string());
    Ok(value)
}

/// What Twitch and Kick say about a past stream that yt-dlp does not: whether it is still being recorded (the stream is on, which is refused like a
/// live stream) and the language the streamer set (yt-dlp gives none for either, and the speech model needs one). The answer from the site is
/// asked for once and kept with the details; a site that cannot be asked leaves the details as they were.
fn add_site_facts(value: &mut Value) -> Result<()> {
    let id = value["id"].as_str().unwrap_or_default().to_string();
    let facts = match value["extractor_key"].as_str() {
        Some("TwitchVod") => twitch::facts(id.strip_prefix('v').unwrap_or(&id)),
        Some("KickVOD") => value["channel_id"].as_str().and_then(|channel| kick::facts(channel, &id)),
        _ => None,
    };
    let Some((still_on, language)) = facts else {
        return Ok(());
    };
    if still_on {
        return Err(twitch::live_stream("This stream is still on, and live streams aren't supported yet.").into());
    }
    if value["language"].is_null() {
        if let Some(language) = language {
            value["language"] = Value::String(language);
        }
    }
    Ok(())
}

/// The link as the downloader can open it: a Kick link with an earlier kind of id is looked up under its current one (see [`kick::current_link`]).
fn current_link(url: &str) -> String {
    kick::current_link(url).unwrap_or_else(|| url.to_string())
}

/// The longest the chat replay of a stream is waited for: a long stream's comes in many small requests, one after another.
const CHAT_TIMEOUT: Duration = Duration::from_secs(600);
/// Left beside the video when the site said it has no chat replay, so that it is not asked again each time the video is made.
const NO_CHAT: &str = "live_chat.none";
/// Left beside the video when fetching its chat replay failed (a refusal, a replay that did not come down in time): it is tried again after a day, not on
/// every make of the video.
const CHAT_FAILED: &str = "live_chat.failed";
const CHAT_RETRY_AFTER: Duration = Duration::from_secs(24 * 3600);

/// Whether fetching the chat replay of the video in `folder` failed in the last day.
pub(crate) fn chat_failed_lately(folder: &Path) -> bool {
    age(&folder.join(CHAT_FAILED)).is_some_and(|age| age < CHAT_RETRY_AFTER)
}

/// Whether the video in `folder` is known to have no chat replay.
pub(crate) fn no_chat_marked(folder: &Path) -> bool {
    folder.join(NO_CHAT).is_file()
}

pub(crate) fn mark_chat_failed(folder: &Path) {
    let _ = std::fs::write(folder.join(CHAT_FAILED), "");
}

pub(crate) fn mark_no_chat(folder: &Path) {
    let _ = std::fs::write(folder.join(NO_CHAT), "");
}

/// The chat replay of a YouTube live that has ended, saved as `live_chat.json` in `folder` (one JSON object a line, each with the
/// second of the stream it was written at). `None` when the video has no replay, which is remembered, and when fetching it failed less than a day ago.
/// Setting `cancel` stops the wait.
pub fn live_chat(url: &str, folder: &Path, cancel: &AtomicBool) -> Result<Option<PathBuf>> {
    ensure_link(url)?;
    let kept = folder.join("live_chat.json");
    if kept.is_file() {
        return Ok(Some(kept));
    }
    if no_chat_marked(folder) || chat_failed_lately(folder) {
        return Ok(None);
    }
    let route = Net::from_env().route(url, worked(url))?;
    let mut command = base_command(&route)?;
    command
        .args(["--no-warnings", "--skip-download", "--write-subs", "--sub-langs", "live_chat", "-o"])
        .arg(folder.join("chat"))
        .args(["--"])
        .arg(url);
    let failed = || mark_chat_failed(folder);
    let ran = run_cancellable(&mut command, CHAT_TIMEOUT, cancel, |_| {});
    count(&route, PAGE_BYTES + saved_bytes(&folder.join("chat")));
    let out = ran.inspect_err(|error| {
        // A stop is not a failure of the fetch.
        if !Problem::is_cancelled(error) {
            failed();
        }
    })?;
    let got = folder.join("chat.live_chat.json");
    if !got.is_file() {
        // No replay is not a failure; a refusal from the site is.
        if !out.success {
            failed();
            return Err(route.explain(&out.stderr).into());
        }
        mark_no_chat(folder);
        return Ok(None);
    }
    std::fs::rename(&got, &kept)?;
    Ok(Some(kept))
}

/// A test hook: with `CLIPKIT_SIMULATE_DOWNLOAD=blocked` every link is refused the way YouTube refuses a robot, without any request.
fn simulated_block() -> Option<Problem> {
    (std::env::var("CLIPKIT_SIMULATE_DOWNLOAD").as_deref() == Ok("blocked"))
        .then(|| classify("ERROR: [youtube] abc: Sign in to confirm you're not a bot"))
}

/// Where what the site said about `url` is kept. The name is a SHA-256 of the link: with a hash that is easy to make collide
/// (FNV), a link someone sent could be given the name of another, and the details of the first (where to download from) would
/// then be used for the second.
pub fn details_file(url: &str) -> PathBuf {
    use sha2::{Digest, Sha256};
    let name: String = Sha256::digest(url.as_bytes())
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    paths::home()
        .join("cache/yt-dlp")
        .join(format!("{name}.json"))
}

/// What keeps a connection that goes quiet from being waited for forever, for yt-dlp's own requests and for the ffmpeg it
/// starts to cut a part out of a stream (`-rw_timeout`, in microseconds, goes before that ffmpeg's `-i`).
fn network_flags() -> Vec<String> {
    let seconds = std::env::var("CLIPKIT_NETWORK_TIMEOUT_SECS")
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .unwrap_or(NETWORK_TIMEOUT_SECS);
    network_flags_for(seconds)
}

fn network_flags_for(seconds: u64) -> Vec<String> {
    let flags = [
        "--socket-timeout",
        &seconds.to_string(),
        "--retries",
        "3",
        "--fragment-retries",
        "5",
        "--extractor-retries",
        "2",
        "--downloader-args",
        &format!("ffmpeg_i:-rw_timeout {}", seconds * 1_000_000),
    ];
    flags.map(String::from).to_vec()
}

/// The extractors yt-dlp is held to (`CLIPKIT_YTDLP_EXTRACTORS`, such as `youtube`): set on a server, where only the yt-dlp
/// of its image may run and nothing is downloaded to replace it.
fn held_to() -> Option<String> {
    std::env::var("CLIPKIT_YTDLP_EXTRACTORS").ok().map(|names| names.trim().to_string()).filter(|names| !names.is_empty())
}

/// yt-dlp with the options every call shares.
fn base_command(route: &Route) -> Result<Command> {
    let mut command = Command::new(binary()?);
    // Nothing but what Clipkit asks for: not a config file (which can carry `--exec`) or a plugin that this Mac has lying around.
    command.args(["--ignore-config", "--no-plugin-dirs", "--no-playlist"]);
    // After `--no-plugin-dirs`: the one plugin folder a server names is added back.
    route.apply(&mut command);
    command.args(network_flags());
    tools::trust_shipped_certificates(&mut command);
    // A server holds yt-dlp to the extractors it names (also after a redirect), and downloads no file over 4 GB and
    // nothing of a video over 4 hours (`?`: a length not said passes; `fetch` asks and measures it).
    if let Some(extractors) = held_to() {
        command.args(["--use-extractors", &extractors, "--max-filesize", "4G", "--match-filters", "duration<=?14500"]);
    }
    if let Some(folder) = media::tool("ffmpeg")?.parent() {
        command.arg("--ffmpeg-location").arg(folder);
    }
    // YouTube hides its video links behind a small program that has to be run. yt-dlp runs it with Node, and
    // without one some formats are missing. The Node that ships inside the app does it.
    if let Some(node) = tools::find("node") {
        command
            .arg("--js-runtimes")
            .arg(format!("node:{}", node.display()));
    }
    Ok(command)
}

/// Clipkit's copy of yt-dlp, in its tools folder. It starts as the copy that ships inside the app (downloaded
/// instead when there is none, as in a development build) and is refreshed once a day, since sites change often
/// and an old copy stops working. When the app itself is newer than the copy kept here, the app's wins.
fn binary() -> Result<PathBuf> {
    // A yt-dlp the person names (`CLIPKIT_YTDLP`: a container that has its own, a Linux install from a package) is used as it is, never refreshed.
    if let Some(named) = std::env::var_os(tools::variable_for(PROGRAM)).map(PathBuf::from).filter(|named| named.is_file()) {
        return Ok(named);
    }
    if held_to().is_some() {
        return tools::find(PROGRAM).ok_or_else(|| Problem::new(Code::NotInstalled, "yt-dlp is not in this image.").into());
    }
    // Parts are downloaded several at a time, and each starts here: only one at a time may set the copy up or refresh it.
    static SETTING_UP: Mutex<()> = Mutex::new(());
    let _only_one = SETTING_UP.lock().unwrap_or_else(PoisonError::into_inner);
    let folder = paths::tools_dir().join(PROGRAM);
    let path = folder.join(PROGRAM_FILE);
    let stamp = paths::tools_dir().join("yt-dlp.checked");
    if !path.is_file() {
        // (A Clipkit before this kept yt-dlp as one file of the same name as this folder; it is replaced.)
        match tools::bundled(PROGRAM) {
            Some(shipped) => place(&shipped, &folder).context("could not set up yt-dlp")?,
            None => install_latest(&folder).context("could not download yt-dlp")?,
        }
        let _ = std::fs::write(&stamp, "");
    } else if age(&stamp).is_none_or(|age| age > REFRESH_EVERY) {
        // A failed refresh is not fatal: the copy already here may still work.
        if let Err(error) = refresh(&folder, &path) {
            tracing::warn!("could not refresh yt-dlp: {error:#}");
        }
        if let Some(shipped) = tools::bundled(PROGRAM)
            .filter(|shipped| newer(&version_of(shipped), &version_of(&path)))
        {
            place(&shipped, &folder).context("could not set up yt-dlp")?;
        }
        let _ = std::fs::write(&stamp, "");
    }
    Ok(path)
}

/// Downloads the newest release into `folder` when it is newer than the copy there. (The program cannot update itself: the
/// onedir build is not allowed to.)
fn refresh(folder: &Path, program: &Path) -> Result<()> {
    let latest = latest_version()?;
    if newer(&latest, &version_of(program)) {
        install_release(&latest, folder)?;
        tracing::info!(version = latest, "yt-dlp refreshed");
    }
    Ok(())
}

/// The newest release's version ("2026.11.23"): where GitHub sends a visit to `releases/latest` (not followed).
fn latest_version() -> Result<String> {
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(60))
        .build()
        .get(&format!("{RELEASES}/latest"))
        .call()
        .context("could not ask which yt-dlp is the newest")?;
    response
        .header("location")
        .and_then(|address| address.rsplit('/').next())
        .filter(|version| is_version(version))
        .map(String::from)
        .ok_or_else(|| anyhow!("GitHub did not say which yt-dlp is the newest"))
}

/// A release's name as yt-dlp writes it: dates with an optional build number ("2026.11.23", "2026.11.23.123456").
fn is_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() < 20
        && text.split('.').all(|part| {
            !part.is_empty() && part.len() < 10 && part.chars().all(|c| c.is_ascii_digit())
        })
}

/// Downloads the newest release (development builds, which have none shipped with them).
fn install_latest(folder: &Path) -> Result<()> {
    install_release(&latest_version()?, folder)
}

/// Downloads yt-dlp `version` and makes it the copy in `folder`.
fn install_release(version: &str, folder: &Path) -> Result<()> {
    let base = format!("{RELEASES}/download/{version}");
    // The release lists the SHA-256 of each of its files; the download must be the file it lists.
    let sums = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(60))
        .build()
        .get(&format!("{base}/SHA2-256SUMS"))
        .call()
        .context("could not get the list of checksums")?
        .into_string()?;
    let wanted = sum_for(&sums, ARCHIVE)
        .ok_or_else(|| anyhow!("the release's list of checksums does not name {ARCHIVE}"))?;
    let archive = folder.with_extension("zip");
    // Never carried on from an earlier attempt: the latest release may have changed since.
    let _ = std::fs::remove_file(paths::partial(&archive));
    download::to_file(
        &format!("{base}/{ARCHIVE}"),
        "GitHub",
        &archive,
        Some(&wanted),
        &mut |_, _| {},
    )?;
    let fresh = folder.with_extension("new");
    remove_any(&fresh);
    let unpacked = unpack(&archive, &fresh, version);
    let _ = std::fs::remove_file(&archive);
    unpacked?;
    publish(&fresh, folder)
}

/// Unpacks the release's archive into `into`, and makes its program runnable under the name `yt-dlp`.
fn unpack(archive: &Path, into: &Path, version: &str) -> Result<()> {
    // Paths are kept inside `into`, and links only point inside it.
    zip::ZipArchive::new(std::fs::File::open(archive)?)?.extract(into)?;
    std::fs::rename(into.join(ARCHIVE_PROGRAM), into.join(PROGRAM_FILE))
        .context("the archive holds no yt-dlp program")?;
    std::fs::write(
        into.join(format!("{PROGRAM}.version")),
        format!("{version}\n"),
    )?;
    make_runnable(&into.join(PROGRAM_FILE))
}

/// The version of a yt-dlp, such as "2026.10.26": what its `.version` file next to it says, else what it says itself.
fn version_of(program: &Path) -> String {
    let saved = std::fs::read_to_string(program.with_extension("version"))
        .ok()
        .map(|text| text.trim().to_string());
    saved
        .filter(|version| !version.is_empty())
        .or_else(|| {
            run(
                Command::new(program).arg("--version"),
                None,
                Duration::from_secs(60),
            )
            .ok()
            .filter(|out| out.success)
            .map(|out| out.stdout.trim().to_string())
        })
        .unwrap_or_default()
}

/// Is version `a` later than `b`? Versions are dates ("2026.10.26", sometimes with a build number after).
fn newer(a: &str, b: &str) -> bool {
    let parts = |version: &str| {
        version
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    !a.is_empty() && parts(a) > parts(b)
}

/// Copies the yt-dlp that ships with the app (the folder `shipped`, the program, is in) to `dest`.
fn place(shipped: &Path, dest: &Path) -> Result<()> {
    let from = shipped
        .parent()
        .filter(|folder| folder.file_name().is_some_and(|name| name == PROGRAM))
        .ok_or_else(|| anyhow!("the yt-dlp in the app is not in a folder of its own"))?;
    let fresh = dest.with_extension("new");
    remove_any(&fresh);
    copy_folder(from, &fresh)?;
    publish(&fresh, dest)
}

/// Copies a folder and everything in it, keeping what may be run runnable and links as links.
fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, target)?;
            #[cfg(not(unix))]
            std::fs::copy(entry.path(), target)?;
        } else if kind.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Makes a whole yt-dlp the one at `dest`, which is not touched until then. What was there is thrown away.
fn publish(fresh: &Path, dest: &Path) -> Result<()> {
    make_runnable(&fresh.join(PROGRAM_FILE))?;
    let old = dest.with_extension("old");
    remove_any(&old);
    if dest.symlink_metadata().is_ok() {
        std::fs::rename(dest, &old)?;
    }
    std::fs::rename(fresh, dest)?;
    remove_any(&old);
    Ok(())
}

#[cfg(unix)]
fn make_runnable(program: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

/// A program on Windows is one by its name.
#[cfg(not(unix))]
fn make_runnable(_program: &Path) -> Result<()> {
    Ok(())
}

/// Removes a file or a folder, if there is one.
fn remove_any(path: &Path) {
    if path.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

fn age(path: &Path) -> Option<Duration> {
    SystemTime::now()
        .duration_since(path.metadata().ok()?.modified().ok()?)
        .ok()
}

/// The SHA-256 a `SHA2-256SUMS` file (lines of `<hex>  <file name>`) gives for `file`.
fn sum_for(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (sum, name) = line.split_once(char::is_whitespace)?;
        (name.trim().trim_start_matches('*') == file
            && sum.len() == 64
            && sum.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| sum.to_ascii_lowercase())
    })
}

/// How much of a video's description is kept: names and subjects come early, the rest is links and credits.
const DESCRIPTION_MOST: usize = 3000;

/// Turns yt-dlp's description of a video into ours.
pub fn parse_info(value: &Value, url: &str) -> Result<VideoInfo> {
    let text = |name: &str| value[name].as_str().map(untrusted::visible);
    // What a site says about a video is its own words, of any length: kept to what a title, a name or a language can be,
    // without the characters that cannot be seen.
    let short = |name: &str, most: usize| {
        text(name).map(|said| said.chars().take(most).collect::<String>())
    };
    let id = text("id").ok_or_else(|| anyhow!("yt-dlp did not say which video this is"))?;
    let chapters: Vec<Chapter> = value["chapters"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|chapter| {
                    Some(Chapter {
                        start: chapter["start_time"].as_f64()?,
                        end: chapter["end_time"].as_f64()?,
                        title: untrusted::visible(chapter["title"].as_str().unwrap_or_default())
                            .chars()
                            .take(200)
                            .collect(),
                    })
                })
                .take(1000)
                .collect()
        })
        .unwrap_or_default();
    // Timestamps typed into the description by the creator are chapters too, when the site did not read them as such.
    let duration = value["duration"].as_f64().unwrap_or(0.0);
    let chapters = if chapters.is_empty() {
        text("description").map_or_else(Vec::new, |said| super::chapters::from_description(&said, duration))
    } else {
        chapters
    };
    let has_entries = |name: &str| {
        value[name]
            .as_object()
            .is_some_and(|tracks| !tracks.is_empty())
    };
    let extractor = text("extractor_key");
    let height = value["height"].as_u64().unwrap_or(0) as u32;
    // A Twitch clip gives a height and no width: its picture is the usual 16:9.
    let width = value["width"].as_u64().map_or_else(
        || {
            (f64::from(height) * value["aspect_ratio"].as_f64().unwrap_or(16.0 / 9.0)).round()
                as u32
        },
        |width| width as u32,
    );
    Ok(VideoInfo {
        key: match extractor.as_deref() {
            Some(name) if name.starts_with("Twitch") => twitch::key(name, &id),
            Some(name) if name.starts_with("Kick") => super::kick::key(name, &id),
            other => link_key(other.unwrap_or("video"), &id),
        },
        kind: Kind::Link,
        origin: url.to_string(),
        title: short("title", 300).unwrap_or_else(|| id.chars().take(300).collect()),
        channel: short("channel", 200).or_else(|| short("uploader", 200)),
        duration,
        width,
        height,
        fps: value["fps"].as_f64().unwrap_or(0.0),
        chapters,
        has_captions: has_entries("subtitles") || has_entries("automatic_captions"),
        description: short("description", DESCRIPTION_MOST).filter(|said| !said.trim().is_empty()),
        // "en-US" -> "en": captions and speech models go by the language alone.
        // It is also handed to yt-dlp as a pattern and to the speech model, so only what a language code is made of is kept.
        language: text("language")
            .and_then(|code| code.split('-').next().map(str::to_owned))
            .filter(|code| {
                (1..=12).contains(&code.len())
                    && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            }),
    })
}

/// One of our progress lines: the percent done, and "speed, time left".
pub fn parse_progress(line: &str) -> Option<(f32, String)> {
    let mut parts = line
        .trim()
        .strip_prefix(PROGRESS_MARK)?
        .split('|')
        .map(str::trim);
    let percent = parts.next()?.trim_end_matches('%').parse::<f32>().ok()?;
    let speed = parts.next().unwrap_or_default();
    let left = parts.next().unwrap_or_default();
    let known = |text: &str| !text.is_empty() && !text.contains("Unknown") && text != "NA";
    let detail = match (known(speed), known(left)) {
        (true, true) => format!("{speed}, {left} left"),
        (true, false) => speed.to_string(),
        _ => String::new(),
    };
    Some((percent, detail))
}

/// The bytes one of our progress lines says are there of the file being fetched, and that file's path.
fn downloaded_bytes(line: &str) -> Option<(u64, &str)> {
    let mut parts = line.trim().strip_prefix(PROGRESS_MARK)?.splitn(5, '|').skip(3);
    Some((parts.next()?.trim().parse().ok()?, parts.next()?))
}

/// Works out why yt-dlp failed, from what it printed. yt-dlp reports every
/// failure as text on stderr, so the text is the only signal there is.
pub fn classify(stderr: &str) -> Problem {
    let error = stderr
        .lines()
        .rev()
        .find(|line| line.starts_with("ERROR:"))
        .map(|line| line.trim_start_matches("ERROR:").trim());
    let lower = stderr.to_lowercase().replace('’', "'");
    let has = |needle: &str| lower.contains(needle);
    let twitch_error = error.is_some_and(|line| line.starts_with("[twitch"));
    let named = if has("subscriber-only")
        || has("subscribers only")
        || has("vod_manifest_restricted")
        || has("unauthorized_entitlements")
    {
        subscribers_only()
    } else if twitch_error
        && (has("no longer available") || has("does not exist") || has("not found"))
    {
        gone("Twitch")
    } else if has("not a bot") {
        blocked(&site_name(error.unwrap_or_default()))
    } else if has("rate-limited") || has("rate limited") || has("too many requests") || has("http error 429")
        || has("content isn't available, try again later")
    {
        rate_limited(&site_name(error.unwrap_or_default()))
    } else if has("available in your country")
        || has("geo restrict")
        || has("geo-restrict")
        || has("blocked it in your country")
        || has("from your location")
    {
        geo_blocked()
    } else if has("video unavailable") || has("has been removed") || has("been terminated") || has("video is no longer available") {
        match site_name(error.unwrap_or_default()).as_str() {
            "The site" => gone("site"),
            site => gone(site),
        }
    } else if has("confirm your age") || has("age-restricted") || has("age restricted") {
        age_restricted()
    } else if has("private video") || has("this video is private") || has("members-only") || has("channel's members") {
        private()
    } else if has("getaddrinfo")
        || has("name or service not known")
        || has("nodename nor servname")
        || has("network is unreachable")
        || has("temporary failure in name resolution")
    {
        no_internet()
    } else if has("unsupported url") || has("is not a valid url") {
        not_a_video()
    } else {
        // Its own last line is the message here, so it is not repeated as the detail.
        return download_failed(error.unwrap_or("yt-dlp stopped without saying why"));
    };
    named.detail(error.unwrap_or_default())
}

/// The site an error line such as "[youtube] abc: …" came from, as its name is written.
fn site_name(error: &str) -> String {
    let tag = error
        .strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .map(|(tag, _)| tag.to_lowercase());
    site_label(tag.as_deref().unwrap_or_default()).to_string()
}

/// A site as it is written to a person, from yt-dlp's name for it.
fn site_label(tag: &str) -> &'static str {
    match tag {
        "youtube" => "YouTube",
        "twitch" => "Twitch",
        "kick" => "Kick",
        _ => "The site",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_chat_replay_that_is_kept_is_given_back_and_a_video_known_to_have_none_is_not_asked_again() {
        let folder = scratch("ytdlp-live-chat");
        let never = AtomicBool::new(false);
        // The site said this video has no chat replay: nothing is run, there is none.
        std::fs::write(folder.join(NO_CHAT), "").unwrap();
        assert_eq!(live_chat("https://youtu.be/x", &folder, &never).unwrap(), None);
        // A replay on disk is the replay, whatever was noted before.
        std::fs::write(folder.join("live_chat.json"), "{}").unwrap();
        assert_eq!(live_chat("https://youtu.be/x", &folder, &never).unwrap(), Some(folder.join("live_chat.json")));
        // What is not a link is refused before anything else.
        assert!(live_chat("/Users/you/video.mp4", &folder, &never).is_err());
    }

    #[test]
    fn a_chat_replay_that_failed_to_come_down_is_not_asked_for_again_until_a_day_has_passed() {
        let folder = scratch("ytdlp-live-chat-failed");
        let never = AtomicBool::new(false);
        assert!(!chat_failed_lately(&folder));
        std::fs::write(folder.join(CHAT_FAILED), "").unwrap();
        assert!(chat_failed_lately(&folder));
        // Nothing is run: there is no replay for now, and no error either.
        assert_eq!(live_chat("https://youtu.be/x", &folder, &never).unwrap(), None);
        // A note from two days ago is old.
        let old = SystemTime::now() - Duration::from_secs(2 * 24 * 3600);
        std::fs::File::options().write(true).open(folder.join(CHAT_FAILED)).unwrap().set_modified(old).unwrap();
        assert!(!chat_failed_lately(&folder));
    }

    /// A zip laid out like the release's `yt-dlp_macos.zip`: the program and an `_internal` folder of libraries.
    fn release_zip(at: &Path) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
        let runnable = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        let plain = zip::write::SimpleFileOptions::default().unix_permissions(0o644);
        zip.start_file(ARCHIVE_PROGRAM, runnable).unwrap();
        zip.write_all(b"#!/bin/sh\necho 2026.11.23\n").unwrap();
        zip.add_directory("_internal/", runnable).unwrap();
        zip.add_directory("_internal/sub/", runnable).unwrap();
        zip.start_file("_internal/Python", runnable).unwrap();
        zip.write_all(b"library").unwrap();
        zip.start_file("_internal/sub/data.txt", plain).unwrap();
        zip.write_all(b"data").unwrap();
        zip.finish().unwrap();
    }

    #[test]
    fn a_yt_dlp_named_in_the_environment_is_used_as_it_is() {
        let dir = scratch("ytdlp-named");
        let mine = dir.join("my-yt-dlp");
        std::fs::write(&mine, "#!/bin/sh\n").unwrap();
        std::env::set_var("CLIPKIT_YTDLP", &mine);
        let found = binary();
        std::env::remove_var("CLIPKIT_YTDLP");
        assert_eq!(found.unwrap(), mine);
    }

    #[test]
    fn a_release_archive_becomes_a_runnable_folder_with_its_libraries_and_version() {
        let dir = scratch("ytdlp-unpack");
        let (archive, into) = (dir.join(ARCHIVE), dir.join("fresh"));
        release_zip(&archive);
        unpack(&archive, &into, "2026.11.23").unwrap();
        let program = into.join(PROGRAM_FILE);
        assert!(program.is_file() && !into.join(ARCHIVE_PROGRAM).exists());
        assert_eq!(
            program.metadata().unwrap().permissions().mode() & 0o111,
            0o111
        );
        assert_eq!(
            std::fs::read(into.join("_internal/sub/data.txt")).unwrap(),
            b"data"
        );
        assert_eq!(version_of(&program), "2026.11.23");
        assert!(
            run(&mut Command::new(&program), None, Duration::from_secs(10))
                .unwrap()
                .stdout
                .contains("2026.11.23")
        );
        // An archive without the program is refused.
        let empty = dir.join("empty.zip");
        zip::ZipWriter::new(std::fs::File::create(&empty).unwrap())
            .finish()
            .unwrap();
        assert!(unpack(&empty, &dir.join("none"), "1").is_err());
    }

    #[test]
    fn an_archive_cannot_write_outside_its_folder() {
        let dir = scratch("ytdlp-slip");
        let archive = dir.join("evil.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
        zip.start_file("../escaped.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
        let _ = unpack(&archive, &dir.join("inside"), "1");
        assert!(!dir.join("escaped.txt").exists());
    }

    #[test]
    fn the_apps_yt_dlp_is_copied_whole_replacing_an_older_kept_one_and_a_one_file_one() {
        let dir = scratch("ytdlp-place");
        let (archive, shipped_folder) = (dir.join("r.zip"), dir.join("app/yt-dlp"));
        release_zip(&archive);
        unpack(&archive, &shipped_folder, "2026.11.23").unwrap();
        std::os::unix::fs::symlink("Python", shipped_folder.join("_internal/link")).unwrap();
        let kept = dir.join("home/yt-dlp");
        std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
        // What an earlier Clipkit kept: yt-dlp as one file.
        std::fs::write(&kept, "old one-file program").unwrap();
        place(&shipped_folder.join("yt-dlp"), &kept).unwrap();
        assert!(kept.join("yt-dlp").is_file() && kept.join("_internal/Python").is_file());
        assert_eq!(
            std::fs::read_link(kept.join("_internal/link")).unwrap(),
            Path::new("Python")
        );
        assert_eq!(version_of(&kept.join("yt-dlp")), "2026.11.23");
        assert!(!kept.with_extension("new").exists() && !kept.with_extension("old").exists());
        // Again, over a folder.
        place(&shipped_folder.join("yt-dlp"), &kept).unwrap();
        assert!(kept.join("yt-dlp").is_file());
        // A program that is not in a folder of its own is never copied (that would copy a whole tools folder).
        let loose = dir.join("tools/yt-dlp");
        std::fs::create_dir_all(loose.parent().unwrap()).unwrap();
        std::fs::write(&loose, "").unwrap();
        assert!(place(&loose, &dir.join("home/other")).is_err());
    }

    #[test]
    fn only_a_release_named_like_a_date_is_taken_for_a_version() {
        for good in ["2026.11.23", "2026.11.23.123456"] {
            assert!(is_version(good), "{good}");
        }
        for bad in [
            "",
            "latest",
            "../2026",
            "2026..11",
            "v2026.11.23",
            "2026.11.23/x",
        ] {
            assert!(!is_version(bad), "{bad:?}");
        }
    }

    #[test]
    fn a_links_saved_details_are_named_by_a_hash_that_cannot_be_made_to_collide() {
        let (a, b) = (
            details_file("https://youtu.be/abc"),
            details_file("https://youtu.be/abd"),
        );
        assert_ne!(a, b);
        assert_eq!(a, details_file("https://youtu.be/abc"));
        assert_eq!(a.file_name().unwrap().len(), 32 + ".json".len());
    }

    #[test]
    fn nothing_but_a_web_address_ever_reaches_yt_dlp_as_the_video() {
        for bad in [
            "--exec touch /tmp/pwned",
            "-o /etc/cron.d/x",
            "--config-locations /tmp/x",
            "file:///etc/passwd",
            "/etc/passwd",
            "ftp://example.com/a",
            "javascript:alert(1)",
            "https://example.com/a\n--exec id",
            "https://youtube.com:x@other.example/v",
            "http://user@example.com/v.mp4",
            "",
        ] {
            assert!(ensure_link(bad).is_err(), "{bad:?}");
            // Asking for the details (which is what the Home screen does first) stops before any program is started.
            assert_eq!(
                Problem::of(&details(bad).unwrap_err()).code,
                crate::problem::Code::NotAVideo,
                "{bad:?}"
            );
        }
        for good in [
            "https://www.youtube.com/watch?v=abc",
            "http://example.com/v.mp4",
            "https://example.com/@channel?to=a@b",
        ] {
            assert!(ensure_link(good).is_ok());
        }
    }

    #[test]
    fn the_program_is_the_file_the_release_lists() {
        let sums = format!(
            "{} yt-dlp\n{}  yt-dlp_macos\nnot-a-sum  yt-dlp_x86\n",
            "a".repeat(64),
            "B".repeat(64)
        );
        assert_eq!(sum_for(&sums, "yt-dlp_macos"), Some("b".repeat(64)));
        assert_eq!(
            sum_for(&sums, "yt-dlp_x86"),
            None,
            "a line that is not a sum is not one"
        );
        assert_eq!(sum_for(&sums, "missing"), None);
    }

    #[test]
    fn compares_versions_by_date() {
        assert!(newer("2026.11.01", "2026.10.26"));
        assert!(newer("2026.10.26.232815", "2026.10.26"));
        assert!(!newer("2026.10.26", "2026.10.26"));
        assert!(!newer("2025.12.31", "2026.01.02"));
        assert!(!newer("", "2026.10.26"));
    }

    #[test]
    fn a_picture_taller_than_1080_is_not_asked_for_in_h264() {
        assert_eq!(
            section_format(Want::up_to(1080)),
            "bv*[height<=1080][vcodec^=avc1]+ba[ext=m4a]/bv*[height<=1080]+ba/b[height<=1080]/b"
        );
        assert_eq!(
            section_format(Want::up_to(2160)),
            "bv*[height<=2160]+ba[ext=m4a]/bv*[height<=2160]+ba/b[height<=2160]/b"
        );
    }

    #[test]
    fn a_floor_asks_for_a_tall_enough_picture_first_and_the_best_there_is_after() {
        // A wide movie: the 1080 tier is 1920 x 804 in H.264, the tall enough 1072 one comes only in VP9.
        let want = Want {
            max_height: 1094,
            min_height: 1026,
        };
        assert_eq!(
            section_format(want),
            "bv*[height<=1094][height>=1026]+ba[ext=m4a]/bv*[height<=1094][height>=1026]+ba/bv*[height<=1094]+ba/b[height<=1094]/b"
        );
        let small = Want {
            max_height: 1080,
            min_height: 1026,
        };
        assert!(
            section_format(small).starts_with("bv*[height<=1080][height>=1026][vcodec^=avc1]+ba")
        );
    }
    use crate::problem::Code;
    use serde_json::json;

    #[test]
    fn chapters_typed_into_the_description_are_read_when_the_site_gave_none_and_the_sites_own_win() {
        let typed = json!({
            "id": "abc", "extractor_key": "Youtube", "title": "T", "duration": 900,
            "description": "In this one:\n00:00 - Intro\n05:03 - Why Tigers Are Gentlemen\n08:14 - Tiger vs Lion"
        });
        let info = parse_info(&typed, "https://youtu.be/abc").unwrap();
        let seen: Vec<(f64, f64, &str)> = info.chapters.iter().map(|c| (c.start, c.end, c.title.as_str())).collect();
        assert_eq!(seen, [(0.0, 303.0, "Intro"), (303.0, 494.0, "Why Tigers Are Gentlemen"), (494.0, 900.0, "Tiger vs Lion")]);
        let given = json!({
            "id": "abc", "extractor_key": "Youtube", "title": "T", "duration": 900,
            "chapters": [{"start_time": 0.0, "end_time": 900.0, "title": "All of it"}],
            "description": "00:00 - Intro\n05:03 - Two\n08:14 - Three"
        });
        assert_eq!(parse_info(&given, "https://youtu.be/abc").unwrap().chapters.len(), 1);
    }

    #[test]
    fn reads_a_videos_details() {
        let value = json!({
            "id": "gbeXe_o-Xf4", "extractor_key": "Youtube", "title": "A podcast", "channel": "Some Channel",
            "duration": 367, "width": 1920, "height": 1080, "fps": 25, "language": "en-US",
            "chapters": [{"start_time": 0.0, "end_time": 28.0, "title": "Intro"}],
            "automatic_captions": {"en": [{"ext": "json3"}]}, "subtitles": {}
        });
        let info = parse_info(&value, "https://youtu.be/gbeXe_o-Xf4").unwrap();
        assert_eq!(info.key, "youtube-gbeXe_o-Xf4");
        assert_eq!(info.kind, Kind::Link);
        assert_eq!(
            (info.width, info.height, info.fps, info.duration),
            (1920, 1080, 25.0, 367.0)
        );
        assert_eq!(
            info.chapters,
            vec![Chapter {
                start: 0.0,
                end: 28.0,
                title: "Intro".into()
            }]
        );
        assert!(info.has_captions);
        assert_eq!(info.channel.as_deref(), Some("Some Channel"));
    }

    #[test]
    fn reads_the_details_of_a_twitch_broadcast_and_clip() {
        let broadcast = json!({
            "id": "v2927770277", "extractor_key": "TwitchVod", "title": "Partner Party", "uploader": "Twitch", "duration": 148, "width": 1920, "height": 1080, "fps": 59.495,
            "chapters": [{"start_time": 0, "end_time": 148, "title": "Music"}], "subtitles": null, "automatic_captions": null
        });
        let info = parse_info(&broadcast, "https://www.twitch.tv/videos/2927770277").unwrap();
        assert_eq!(
            (
                info.key.as_str(),
                info.title.as_str(),
                info.channel.as_deref()
            ),
            ("twitch-2927770277", "Partner Party", Some("Twitch"))
        );
        assert!(!info.has_captions);
        assert_eq!((info.language, info.chapters.len()), (None, 1));
        // A clip: a height and no width or frame rate; "channel" is who streamed it and "uploader" who clipped it.
        let clip = json!({"id": "1134607784", "extractor_key": "TwitchClips", "title": "Someone tell Sebastian?", "channel": "Twitch", "uploader": "Kappastronaut", "duration": 9, "height": 1080, "fps": 0.0, "aspect_ratio": 1.7777777777777777});
        let info = parse_info(
            &clip,
            "https://clips.twitch.tv/StrangeGorgeousCobblerArsonNoSexy",
        )
        .unwrap();
        assert_eq!(
            (
                info.key.as_str(),
                info.channel.as_deref(),
                info.width,
                info.height,
                info.duration
            ),
            ("twitch-clip-1134607784", Some("Twitch"), 1920, 1080, 9.0)
        );
    }

    #[test]
    fn a_video_without_captions_or_chapters_is_fine() {
        let info = parse_info(
            &json!({"id": "abc/1", "uploader": "Me"}),
            "https://example.com/v",
        )
        .unwrap();
        assert_eq!(info.key, "video-abc_1");
        assert!(!info.has_captions && info.chapters.is_empty());
        assert_eq!(info.channel.as_deref(), Some("Me"));
        assert_eq!(info.title, "abc/1");
    }

    #[test]
    fn reads_progress_lines_and_ignores_the_rest() {
        assert_eq!(
            parse_progress("CLIPKIT| 45.2%|  1.20MiB/s|00:12"),
            Some((45.2, "1.20MiB/s, 00:12 left".into()))
        );
        assert_eq!(
            parse_progress("CLIPKIT|100.0%|Unknown B/s|NA"),
            Some((100.0, String::new()))
        );
        assert_eq!(parse_progress("[download] Destination: audio.m4a"), None);
        assert_eq!(parse_progress("CLIPKIT_FILE|/tmp/audio.m4a"), None);
    }

    #[test]
    fn names_the_reason_a_download_failed() {
        let cases = [
            ("ERROR: [youtube] abc: Sign in to confirm you’re not a bot. Use --cookies", Code::Blocked, "YouTube blocked this download."),
            ("ERROR: [SomeSite] abc: Please prove you're not a bot", Code::Blocked, "The site blocked this download."),
            ("ERROR: [youtube] abc: Private video. Sign in if you've been granted access", Code::Private, "This video is private."),
            ("ERROR: [youtube] abc: Sign in to confirm your age. This video may be inappropriate", Code::AgeRestricted, "This video is age-restricted and cannot be downloaded."),
            ("ERROR: Unable to download webpage: <urlopen error [Errno 8] nodename nor servname provided>", Code::NoInternet, "No internet connection."),
            ("ERROR: Unsupported URL: https://example.com/page", Code::NotAVideo, "That link is not a video Clipkit can download."),
            ("ERROR: [twitch:vod] 123: You must be logged into an account that has access to this subscriber-only content. Use --cookies", Code::SubscribersOnly, "This Twitch video is for subscribers only."),
            ("ERROR: [twitch:vod] 123: vod_manifest_restricted", Code::SubscribersOnly, "This Twitch video is for subscribers only."),
            ("ERROR: [twitch:clips] Slug: This clip is no longer available", Code::NotFound, "That Twitch video is not available any more."),
            ("ERROR: [twitch:vod] 123: Video 123 does not exist", Code::NotFound, "That Twitch video is not available any more."),
            ("WARNING: something\nERROR: [youtube] abc: Video unavailable", Code::NotFound, "That YouTube video is not available any more."),
            ("ERROR: [youtube] abc: The uploader has not made this video available in your country", Code::GeoBlocked, "This video is not available in your country."),
            ("ERROR: [youtube] abc: Video unavailable. This video contains content from X, who has blocked it in your country on copyright grounds", Code::GeoBlocked, "This video is not available in your country."),
            ("ERROR: [youtube] abc: This content isn't available, try again later. The current session has been rate-limited by YouTube for up to an hour", Code::Busy, "YouTube is limiting downloads from this Mac for now."),
            ("ERROR: unable to download video data: HTTP Error 429: Too Many Requests", Code::Busy, "The site is limiting downloads from this Mac for now."),
            ("ERROR: [youtube] abc: This content isn't available, try again later.", Code::Busy, "YouTube is limiting downloads from this Mac for now."),
            ("ERROR: [youtube] abc: This video is no longer available due to a copyright claim", Code::NotFound, "That YouTube video is not available any more."),
            ("ERROR: [youtube] abc: This video is available to this channel's members on level: X", Code::Private, "This video is private."),
            ("ERROR: something nobody has seen before", Code::Unexpected, "The download failed: something nobody has seen before"),
        ];
        for (stderr, code, message) in cases {
            let problem = classify(stderr);
            assert_eq!(
                (problem.code, problem.message.as_str()),
                (code, message),
                "{stderr}"
            );
        }
    }

    #[test]
    fn every_call_has_a_read_timeout_for_yt_dlp_and_for_the_ffmpeg_it_starts() {
        let flags = network_flags_for(NETWORK_TIMEOUT_SECS);
        let at = |flag: &str| {
            flags
                .iter()
                .position(|each| each == flag)
                .map(|at| flags[at + 1].clone())
        };
        assert_eq!(at("--socket-timeout").as_deref(), Some("30"));
        assert_eq!(
            at("--downloader-args").as_deref(),
            Some("ffmpeg_i:-rw_timeout 30000000")
        );
        assert!(at("--retries").is_some());
    }

    #[test]
    fn a_stalled_download_is_started_again_and_then_told_plainly_other_errors_are_not_retried() {
        let mut calls = 0;
        let error = retrying_stalls::<()>(3, "https://www.twitch.tv/videos/1", || {
            calls += 1;
            Err(cut_off(1.0, 10.0))
        })
        .unwrap_err();
        assert_eq!(calls, 3);
        let problem = Problem::of(&error);
        assert_eq!(
            (problem.code, problem.message.as_str()),
            (
                Code::Interrupted,
                "Twitch stopped sending the video, and did not start again."
            )
        );
        assert!(problem.fix.unwrap().contains("Try again"));

        let mut calls = 0;
        let ok = retrying_stalls(3, "https://youtu.be/x", || {
            calls += 1;
            if calls < 2 {
                Err(cut_off(1.0, 10.0))
            } else {
                Ok(calls)
            }
        });
        assert_eq!(ok.unwrap(), 2);

        let mut calls = 0;
        let error = retrying_stalls::<()>(3, "https://youtu.be/x", || {
            calls += 1;
            Err(not_a_video().into())
        })
        .unwrap_err();
        assert_eq!((calls, Problem::of(&error).code), (1, Code::NotAVideo));
    }

    fn server(pairs: &[(&str, &str)]) -> Net {
        let mut net = Net::from_vars(|name| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| value.to_string()));
        net.pause = Duration::ZERO;
        net
    }

    /// Runs [`persist`] with a download that fails as `failures` say, one a try, and then works. Gives what became of it and how many tries there were.
    fn tries(net: &Net, url: &str, failures: &[&str]) -> (Result<()>, usize) {
        let mut calls = 0;
        let outcome = persist(net, url, |route| {
            calls += 1;
            match failures.get(calls - 1) {
                Some(&"stall") => Err(cut_off(1.0, 10.0)),
                Some(stderr) => Err(route.explain(stderr).into()),
                None => Ok(()),
            }
        });
        (outcome, calls)
    }

    #[test]
    fn from_a_server_a_refusal_is_tried_again_a_few_times_and_the_video_itself_is_not() {
        let net = server(&[(route::PROXY, "http://u:secretpw@gate.example:80")]);
        let bot = "ERROR: [youtube] abc: Sign in to confirm you're not a bot";

        let (outcome, calls) = tries(&net, "https://youtu.be/retry-once", &[bot]);
        assert!(outcome.is_ok() && calls == 2);

        let (outcome, calls) = tries(&net, "https://youtu.be/always-bot", &[bot; 9]);
        assert_eq!((calls, Problem::of(&outcome.unwrap_err()).code), (3, Code::Blocked));

        let (outcome, calls) = tries(&net, "https://youtu.be/private", &["ERROR: [youtube] abc: Private video"; 9]);
        assert_eq!((calls, Problem::of(&outcome.unwrap_err()).code), (1, Code::Private));

        let (outcome, calls) = tries(&net, "https://youtu.be/stalls", &["stall"; 9]);
        let problem = Problem::of(&outcome.unwrap_err());
        assert_eq!((calls, problem.code), (3, Code::Interrupted));
        assert!(problem.message.starts_with("YouTube stopped sending"), "{}", problem.message);
    }

    #[test]
    fn the_route_that_worked_is_where_the_next_download_of_that_video_starts() {
        let net = server(&[(route::PROXY, "http://first.example:80,http://second.example:80")]);
        let url = "https://youtu.be/remembered";
        assert!(tries(&net, url, &["ERROR: [youtube] abc: Sign in to confirm you're not a bot"]).0.is_ok());
        assert_eq!(worked(url), 1);
        assert_eq!(worked("https://youtu.be/never-fetched"), 0);
    }

    #[test]
    fn on_a_persons_own_computer_a_refusal_is_told_at_once() {
        let (outcome, calls) = tries(&server(&[]), "https://youtu.be/at-home", &["ERROR: [youtube] abc: Sign in to confirm you're not a bot"; 9]);
        assert_eq!((calls, Problem::of(&outcome.unwrap_err()).code), (1, Code::Blocked));
    }

    #[test]
    fn through_a_paid_proxy_the_smaller_sound_is_asked_for_first() {
        assert_eq!(audio_format(false), "ba[ext=m4a]/ba/w");
        assert!(audio_format(true).starts_with("ba[abr<=80]") && audio_format(true).ends_with(audio_format(false)));
    }

    /// A site that sends the first part of a video and then goes silent with the connection open (what a real stall is).
    fn serve_then_go_silent(file: Vec<u8>, sent: usize) -> String {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!(
            "http://127.0.0.1:{}/clip.mp4",
            listener.local_addr().unwrap().port()
        );
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let file = file.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let (mut head, mut from) = (String::new(), 0);
                    let mut line = String::new();
                    while reader.read_line(&mut line).is_ok_and(|count| count > 2) {
                        if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=")
                        {
                            from = range
                                .trim()
                                .split('-')
                                .next()
                                .and_then(|start| start.parse().ok())
                                .unwrap_or(0);
                        }
                        head.push_str(&line);
                        line.clear();
                    }
                    let body = &file[from.min(file.len())..];
                    let partial = if from > 0 {
                        format!(
                            "Content-Range: bytes {from}-{}/{}\r\n",
                            file.len() - 1,
                            file.len()
                        )
                    } else {
                        String::new()
                    };
                    let reply = format!("HTTP/1.1 {} X\r\nContent-Type: video/mp4\r\nAccept-Ranges: bytes\r\n{partial}Content-Length: {}\r\n\r\n", if from > 0 { 206 } else { 200 }, body.len());
                    let mut stream = stream;
                    if !head.starts_with("HEAD") {
                        let _ = stream.write_all(reply.as_bytes());
                        let _ = stream.write_all(&body[..sent.min(body.len())]);
                        let _ = stream.flush();
                        std::thread::sleep(Duration::from_secs(120));
                    } else {
                        let _ = stream.write_all(reply.as_bytes());
                    }
                });
            }
        });
        address
    }

    /// With the real yt-dlp and ffmpeg: a site that goes silent in the middle of a part ends in a plain problem after a few
    /// seconds, where it used to be waited for until the two-hour limit.
    #[test]
    fn a_site_that_goes_silent_ends_in_a_plain_problem_and_not_a_hang() {
        let (Some(_), Ok(ffmpeg)) = (tools::bundled("yt-dlp"), media::tool("ffmpeg")) else {
            return;
        };
        crate::process::with_home("ytdlp-stall", || {
            std::env::set_var("CLIPKIT_NETWORK_TIMEOUT_SECS", "2");
            let dir = crate::process::scratch("ytdlp-stall-files");
            let sample = dir.join("sample.mp4");
            let made = run(
                Command::new(&ffmpeg)
                    .args([
                        "-y",
                        "-v",
                        "error",
                        "-f",
                        "lavfi",
                        "-i",
                        "testsrc=d=6:s=320x240:r=25",
                        "-f",
                        "lavfi",
                        "-i",
                        "sine=d=6",
                        "-c:v",
                        "libx264",
                        "-c:a",
                        "aac",
                        "-pix_fmt",
                        "yuv420p",
                        "-movflags",
                        "+faststart",
                    ])
                    .arg(&sample),
                None,
                Duration::from_secs(60),
            )
            .unwrap();
            assert!(made.success, "{}", made.stderr);
            let file = std::fs::read(&sample).unwrap();
            let address = serve_then_go_silent(file.clone(), file.len() / 3);
            let began = std::time::Instant::now();
            let error = YtDlp
                .section(
                    &address,
                    (0.0, 5.0),
                    Want::up_to(360),
                    &dir.join("part.mp4"),
                    &AtomicBool::new(false),
                    &mut |_| {},
                )
                .unwrap_err();
            std::env::remove_var("CLIPKIT_NETWORK_TIMEOUT_SECS");
            let problem = Problem::of(&error);
            assert_eq!(problem.code, Code::Interrupted, "{problem:?}");
            assert!(
                problem.message.contains("stopped sending"),
                "{}",
                problem.message
            );
            assert!(
                began.elapsed() < Duration::from_secs(100),
                "{:?}",
                began.elapsed()
            );
        });
    }
}
