//! Kick links. yt-dlp does the downloading; this says what a Kick link points at, turns away the ones Clipkit cannot clip (a channel,
//! which is its live stream, and a page that lists videos), and reads a finished stream's chat replay.
//!
//! Supported: a past stream (`kick.com/<channel>/videos/<id>`) and a clip (`kick.com/<channel>/clips/<id>`).
//!
//! Kick has no public API for any of this: what is asked here is the site's own, which Kick can change or close at any time. Every
//! address is in the constants below so that a change is one line, and a failure of the chat never stops a find (see
//! [`super::chatlog`]).
//!
//! A past stream's id is a time-ordered UUID since July 2026 (version 7). Links with the earlier random kind (version 4) are not
//! known to yt-dlp any more, so they are looked up by the stream's start time ([`current_link`]).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde_json::Value;

use super::chatlog::Messages;
use crate::problem::{Code, Problem};

/// A channel's details by its slug (the numeric id and the chat room).
const CHANNEL: &str = "https://kick.com/api/v2/channels";
/// A channel's streams by its numeric id: newest first, with the id yt-dlp knows, the start time, the language and whether it is still on.
const VIDEOS: &str = "https://web.kick.com/api/v1/channels";
/// A stream by its earlier (random) id.
const OLD_VIDEO: &str = "https://kick.com/api/v1/video";
/// The chat of a channel from a moment on (`?start_time=<ISO time>`): the messages of the next few seconds.
const HISTORY: &str = "https://web.kick.com/api/v1/chat";
/// The seconds of chat each history request covers.
const WINDOW: u64 = 5;
/// How many of those are asked for at once.
const CHAT_WORKERS: usize = 8;
const CHAT_MOST: Duration = Duration::from_secs(40 * 60);
/// A window that comes back with this many messages may have more than it is allowed to hold: it is told in the log.
const FULL_WINDOW: usize = 50;

/// What a Kick link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// A past stream.
    Video,
    Clip,
    /// A channel's page: its live stream, when it is on.
    Channel,
    /// A page that lists videos or clips.
    Listing,
}

fn path_of(url: &str) -> Option<Vec<String>> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let (host, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if host != "kick.com" && host != "www.kick.com" {
        return None;
    }
    let path = tail.split(['?', '#']).next().unwrap_or_default();
    Some(
        path.split('/')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect(),
    )
}

/// What `url` points at, or `None` when it is not a link to something on Kick that this knows.
pub fn parse(url: &str) -> Option<Link> {
    let segments = path_of(url)?;
    let query_clip = url.split_once('?').is_some_and(|(_, query)| {
        query
            .split('&')
            .any(|pair| pair.starts_with("clip=") && pair.len() > 5)
    });
    match segments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["video", _] | [_, "videos", _] => Some(Link::Video),
        [_, "clips", _] => Some(Link::Clip),
        [_, "videos" | "clips" | "about" | "schedule" | "chatroom"] | ["videos"] => {
            Some(Link::Listing)
        }
        [_] if query_clip => Some(Link::Clip),
        // The pages of the site itself are not channels.
        ["categories" | "browse" | "search" | "following" | "dashboard" | "clips"
        | "terms-of-service"]
        | [] => None,
        [_] => Some(Link::Channel),
        _ => None,
    }
}

/// The id of the stream a video link names.
pub fn video_id(url: &str) -> Option<String> {
    let segments = path_of(url)?;
    match segments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["video", id] | [_, "videos", id] => Some((*id).to_string()),
        _ => None,
    }
}

/// The channel's name a video link is under (`kick.com/<channel>/videos/<id>`).
fn channel_of(url: &str) -> Option<String> {
    let segments = path_of(url)?;
    match segments
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        [channel, "videos", _] if *channel != "video" => Some((*channel).to_string()),
        _ => None,
    }
}

/// Whether `id` is the time-ordered kind (a UUID of version 7) that Kick has used since July 2026.
pub fn is_current_id(id: &str) -> bool {
    id.split('-')
        .nth(2)
        .is_some_and(|group| group.starts_with('7'))
}

/// The problem with `url` when it is a Kick link that cannot be clipped.
pub fn refuse(url: &str) -> Option<Problem> {
    match parse(url)? {
        Link::Channel => Some(super::twitch::live_stream("That link is a channel, and live streams aren't supported yet.").fix("Paste the link of a finished stream (kick.com/<channel>/videos/...) instead. A stream is ready on Kick once it has ended.")),
        Link::Listing => Some(Problem::new(Code::NotAVideo, "That link is a list of videos, not one video.").fix("Open the stream or clip you want and paste its link.")),
        Link::Video | Link::Clip => None,
    }
}

/// The key that names a Kick video's work folder.
pub fn key(extractor: &str, id: &str) -> String {
    super::link_key(
        if extractor == "KickClip" {
            "kick-clip"
        } else {
            "kick"
        },
        id,
    )
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(20)).timeout_read(Duration::from_secs(30)).user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)").build()
}

fn get(agent: &ureq::Agent, url: &str) -> Result<Value> {
    Ok(agent.get(url).call()?.into_json()?)
}

/// A channel's streams as Kick lists them (newest first).
fn streams(agent: &ureq::Agent, channel_id: &str) -> Result<Vec<Value>> {
    let reply = get(agent, &format!("{VIDEOS}/{channel_id}/videos"))?;
    Ok(reply["data"].as_array().cloned().unwrap_or_default())
}

/// The listed stream called `id` (the one yt-dlp knows) among `streams`.
fn find<'a>(streams: &'a [Value], id: &str) -> Option<&'a Value> {
    streams
        .iter()
        .find(|stream| stream["id"].as_str() == Some(id))
}

/// What Kick says about a stream beyond what yt-dlp gives: whether it is still on and the language set for it. `None` when Kick cannot be asked.
pub fn facts(channel_id: &str, id: &str) -> Option<(bool, Option<String>)> {
    let list = streams(&agent(), channel_id).ok()?;
    let stream = find(&list, id)?;
    let live = stream["is_live"].as_bool() == Some(true);
    let language = stream["language"]
        .as_str()
        .map(str::to_lowercase)
        .filter(|code| {
            (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase())
        });
    Some((live, language))
}

/// The link of a stream with an earlier (random) id as yt-dlp can open it: the same stream under its current id. `None` when the link has a current
/// id already, or Kick does not know the stream.
pub fn current_link(url: &str) -> Option<String> {
    let old = video_id(url).filter(|id| !is_current_id(id))?;
    let agent = agent();
    let video = get(&agent, &format!("{OLD_VIDEO}/{old}")).ok()?;
    let channel = video["livestream"]["channel_id"].as_u64()?.to_string();
    let started = parse_time(video["livestream"]["start_time"].as_str()?)?;
    let list = streams(&agent, &channel).ok()?;
    let stream = list.iter().find(|stream| {
        stream["start_time"]
            .as_str()
            .and_then(parse_time)
            .is_some_and(|time| (time - started).abs() <= 90)
    })?;
    let (slug, id) = (stream["channel"]["slug"].as_str()?, stream["id"].as_str()?);
    // Only what a slug and an id are made of goes into the link.
    let plain = |text: &str| {
        !text.is_empty()
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };
    (plain(slug) && plain(id)).then(|| format!("https://kick.com/{slug}/videos/{id}"))
}

/// A time like `2026-11-29T01:56:32Z` or `2026-11-29T01:56:32+00:00`, as seconds since 1970.
pub fn parse_time(text: &str) -> Option<i64> {
    let (date, time) = text.get(..19)?.split_once('T')?;
    let mut d = date.split('-').map(|part| part.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let mut t = time.split(':').map(|part| part.parse::<i64>().ok());
    let (h, mi, s) = (t.next()??, t.next()??, t.next()??);
    // Days since 1970 from the civil date (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400 + h * 3600 + mi * 60 + s)
}

/// The messages of a history reply: (when it was written in seconds since 1970, what it says). An emote in the text is its name.
pub fn parse_history(reply: &Value) -> Vec<(i64, String)> {
    reply["data"]["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|message| {
            // Only what a person wrote: Kick's own lines (a sub, a gift, a raid) have another type.
            if message["type"]
                .as_str()
                .is_some_and(|kind| kind != "message" && kind != "reply")
            {
                return None;
            }
            let at = parse_time(message["created_at"].as_str()?)?;
            let text = plain(message["content"].as_str()?);
            (!text.is_empty()).then_some((at, text))
        })
        .collect()
}

/// A message's text with each `[emote:12345:Name]` as its name.
fn plain(content: &str) -> String {
    let mut out = String::new();
    let mut rest = content;
    while let Some(open) = rest.find("[emote:") {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        match tail.find(']') {
            Some(close) => {
                let name = tail[1..close].rsplit(':').next().unwrap_or_default();
                out.push_str(name);
                rest = &tail[close + 1..];
            }
            None => {
                rest = tail;
                break;
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The chat replay of a stream: `channel_id`'s chat from `started` (seconds since 1970, the stream's start) for `seconds` seconds, each
/// message at its second of the stream. Kick answers for a few seconds at a time, so the stream is asked for window by window, a few at
/// once. `Ok(None)` when the stream has no chat.
pub fn chat(
    channel_id: &str,
    started: i64,
    seconds: f64,
    cancel: &AtomicBool,
) -> Result<Option<Messages>> {
    let agent = agent();
    let began = Instant::now();
    let windows = (seconds.max(1.0) as u64).div_ceil(WINDOW);
    let next = std::sync::atomic::AtomicU64::new(0);
    let walked: Vec<Result<Vec<(i64, String)>>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..CHAT_WORKERS)
            .map(|_| {
                scope.spawn(|| {
                    let mut got = Vec::new();
                    loop {
                        let window = next.fetch_add(1, Ordering::Relaxed);
                        if window >= windows {
                            return Ok(got);
                        }
                        if cancel.load(Ordering::Relaxed) {
                            return Err(Problem::cancelled().into());
                        }
                        if began.elapsed() > CHAT_MOST {
                            return Err(anyhow!(
                                "Kick's chat replay took more than {} minutes",
                                CHAT_MOST.as_secs() / 60
                            ));
                        }
                        let moment = started + (window * WINDOW) as i64;
                        let url =
                            format!("{HISTORY}/{channel_id}/history?start_time={}", iso(moment));
                        let mut last = anyhow!("no try was made");
                        let mut reply = None;
                        for attempt in 0..4u64 {
                            match get(&agent, &url) {
                                Ok(value) => {
                                    reply = Some(value);
                                    break;
                                }
                                Err(error) => {
                                    last = error;
                                    std::thread::sleep(Duration::from_millis(
                                        700 * (attempt + 1) * (attempt + 1),
                                    ));
                                }
                            }
                        }
                        let reply = reply.ok_or(last)?;
                        let found = parse_history(&reply);
                        if found.len() >= FULL_WINDOW {
                            tracing::warn!(
                                window,
                                messages = found.len(),
                                "kick: a chat window came back full; it may have more"
                            );
                        }
                        // Only what was written inside the window: the answer can run on into the next one.
                        got.extend(
                            found
                                .into_iter()
                                .filter(|(at, _)| (moment..moment + WINDOW as i64).contains(at)),
                        );
                    }
                })
            })
            .collect();
        jobs.into_iter()
            .map(|job| {
                job.join()
                    .unwrap_or_else(|_| Err(anyhow!("a chat reader stopped")))
            })
            .collect()
    });
    let mut messages: Vec<(f64, String)> = Vec::new();
    for part in walked {
        messages.extend(
            part?
                .into_iter()
                .map(|(at, text)| ((at - started) as f64, text)),
        );
    }
    messages.sort_by(|a, b| a.0.total_cmp(&b.0));
    tracing::info!(
        messages = messages.len(),
        seconds = began.elapsed().as_secs(),
        "kick: the chat replay is read"
    );
    Ok((!messages.is_empty()).then_some(messages))
}

/// Seconds since 1970 as `2026-11-29T01:56:32.000Z`.
fn iso(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Civil date from days since 1970 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The numeric id of the channel a video link is under, asked of Kick by the channel's name. Only for a link whose details did not say.
pub fn channel_id(url: &str) -> Option<String> {
    let slug = channel_of(url)?;
    let reply = get(&agent(), &format!("{CHANNEL}/{slug}")).ok()?;
    reply["id"].as_u64().map(|id| id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_what_a_kick_link_points_at() {
        let cases = [
            (
                "https://kick.com/ogl/videos/01a22504-a880-7c28-9a6f-7f694a267e3c",
                Some(Link::Video),
            ),
            (
                "https://www.kick.com/ogl/videos/01a22504-a880-7c28-9a6f-7f694a267e3c?t=60",
                Some(Link::Video),
            ),
            (
                "https://kick.com/video/899a4f52-3f16-4942-b38f-0e8e89458611",
                Some(Link::Video),
            ),
            ("https://kick.com/ogl/clips/clip_01JXYZ", Some(Link::Clip)),
            ("https://kick.com/ogl?clip=clip_01JXYZ", Some(Link::Clip)),
            ("https://kick.com/ogl", Some(Link::Channel)),
            ("https://kick.com/ogl/", Some(Link::Channel)),
            ("https://kick.com/ogl/videos", Some(Link::Listing)),
            ("https://kick.com/ogl/clips", Some(Link::Listing)),
            ("https://kick.com/categories", None),
            ("https://kick.com/", None),
            ("https://notkick.com/ogl/videos/x", None),
            ("https://youtu.be/abc", None),
            ("not a link", None),
        ];
        for (url, expected) in cases {
            assert_eq!(parse(url), expected, "{url}");
        }
    }

    #[test]
    fn a_channel_is_a_live_stream_and_a_listing_is_not_one_video() {
        let live = refuse("https://kick.com/xqc").unwrap();
        assert_eq!(live.code, Code::LiveStream);
        assert!(
            live.message.contains("live streams aren't supported yet"),
            "{}",
            live.message
        );
        assert_eq!(
            refuse("https://kick.com/xqc/videos").unwrap().code,
            Code::NotAVideo
        );
        assert!(
            refuse("https://kick.com/xqc/videos/01a22504-a880-7c28-9a6f-7f694a267e3c").is_none()
        );
        assert!(refuse("https://youtu.be/abc").is_none());
    }

    #[test]
    fn the_id_of_a_stream_and_its_kind_are_read_from_the_link() {
        let url = "https://kick.com/ogl/videos/01a22504-a880-7c28-9a6f-7f694a267e3c";
        assert_eq!(
            video_id(url).as_deref(),
            Some("01a22504-a880-7c28-9a6f-7f694a267e3c")
        );
        assert_eq!(channel_of(url).as_deref(), Some("ogl"));
        assert!(is_current_id("01a22504-a880-7c28-9a6f-7f694a267e3c"));
        // The earlier random ids (version 4) are not the ones yt-dlp knows now.
        assert!(!is_current_id("899a4f52-3f16-4942-b38f-0e8e89458611"));
        assert_eq!(video_id("https://kick.com/ogl"), None);
        assert_eq!(
            key("KickVOD", "01a22504-a880-7c28-9a6f-7f694a267e3c"),
            "kick-01a22504-a880-7c28-9a6f-7f694a267e3c"
        );
        assert_eq!(key("KickClip", "clip_01J"), "kick-clip-clip_01J");
    }

    #[test]
    fn times_go_both_ways_between_text_and_seconds() {
        assert_eq!(parse_time("2026-11-29T01:56:32Z"), Some(1_795_917_392));
        assert_eq!(parse_time("2026-11-29T01:56:32+00:00"), Some(1_795_917_392));
        assert_eq!(parse_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso(1_795_917_392), "2026-11-29T01:56:32.000Z");
        assert_eq!(
            iso(parse_time("2024-02-29T23:59:59Z").unwrap()),
            "2024-02-29T23:59:59.000Z"
        );
        assert_eq!(parse_time("not a time"), None);
    }

    #[test]
    fn a_saved_history_reply_gives_its_messages_with_the_time_they_were_written() {
        let reply: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/kick_history.json")).unwrap();
        let messages = parse_history(&reply);
        assert_eq!(messages.len(), 4);
        assert_eq!(messages[0], (1_795_921_200, "1".to_string()));
        assert_eq!(messages[1].1, "im raging i could used my alt lol");
        assert_eq!(messages[3].0 - messages[0].0, 206);
    }

    #[test]
    fn an_emote_in_a_message_is_its_name_and_odd_replies_give_nothing() {
        assert_eq!(
            plain("Jake found it [emote:134237:oglDub] https://x.com/a"),
            "Jake found it oglDub https://x.com/a"
        );
        assert_eq!(plain("[emote:1:KEKW][emote:2:LUL]"), "KEKWLUL");
        assert_eq!(plain("a [emote:broken"), "a [emote:broken");
        assert!(parse_history(&serde_json::json!({"data": {"messages": []}})).is_empty());
        assert!(parse_history(&serde_json::json!({"nothing": 1})).is_empty());
        // Kick's own lines are not people writing.
        let lines = serde_json::json!({"data": {"messages": [
            {"type": "message", "content": "hi", "created_at": "2026-11-29T03:00:00Z"},
            {"type": "reply", "content": "yo", "created_at": "2026-11-29T03:00:01Z"},
            {"type": "sub", "content": "x subscribed", "created_at": "2026-11-29T03:00:02Z"}]}});
        assert_eq!(parse_history(&lines).len(), 2);
        assert!(
            parse_history(&serde_json::json!({"data": {"messages": [{"content": "x"}]}}))
                .is_empty()
        );
    }
}
