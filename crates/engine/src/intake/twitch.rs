//! Twitch links. yt-dlp does the downloading, as for every site; this says what a Twitch link points at, and turns away
//! the ones Clipkit cannot clip: a channel (which is its live stream) and a page that lists videos.
//!
//! Supported: a past broadcast or a highlight (`twitch.tv/videos/<id>`) and a clip (`clips.twitch.tv/<slug>`,
//! `twitch.tv/<channel>/clip/<slug>`). A video for subscribers only is turned away by the downloader's own error (see
//! `ytdlp::classify`). A broadcast that Twitch is still recording (the stream is on) is turned away too: see [`facts`].
//!
//! A past broadcast also has a chat replay, which Twitch's web page asks its GraphQL service for ([`chat`]).

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use serde_json::{json, Value};

use super::chatlog::Messages;
use crate::problem::{Code, Problem};

/// What a Twitch link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// A past broadcast or a highlight.
    Video,
    Clip,
    /// A channel's page: its live stream, when it is on.
    Channel,
    /// A page that lists videos or clips, such as a channel's "Videos" tab.
    Listing,
}

/// The id of the broadcast or highlight a link points at (digits only), or `None` for any other link.
pub fn video_id(url: &str) -> Option<String> {
    let rest = url.trim().split_once("://")?.1;
    let (path, query) = rest.split_once('/').map_or(("", ""), |(_, tail)| {
        tail.split_once('?').unwrap_or((tail, ""))
    });
    let path = path.split('#').next().unwrap_or_default();
    let from_query = query
        .split('#')
        .next()
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("video="));
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let id = match segments.as_slice() {
        ["videos", id] | [_, "v" | "video" | "b", id] => Some(*id),
        _ => from_query,
    }?;
    let id = id.strip_prefix('v').unwrap_or(id);
    (!id.is_empty() && id.chars().all(|c| c.is_ascii_digit())).then(|| id.to_string())
}

/// What `url` points at, or `None` when it is not a link to something on Twitch that this knows.
pub fn parse(url: &str) -> Option<Link> {
    let rest = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (path, query) = path.split_once('?').map_or((path, ""), |(path, query)| {
        (path, query.split('#').next().unwrap_or_default())
    });
    let path = path.split('#').next().unwrap_or_default();
    let segments: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let host = host
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .or_else(|| host.strip_prefix("go."))
        .unwrap_or(&host);
    let asks_for = |name: &str| {
        query.split('&').any(|pair| {
            pair.split_once('=')
                .is_some_and(|(key, value)| key == name && !value.is_empty())
        })
    };
    match host {
        "clips.twitch.tv" => (!segments.is_empty() || asks_for("clip")).then_some(Link::Clip),
        "player.twitch.tv" if asks_for("video") => Some(Link::Video),
        "player.twitch.tv" if asks_for("channel") => Some(Link::Channel),
        "twitch.tv" => match segments.as_slice() {
            ["videos", _] => Some(Link::Video),
            [_, "clip", _] => Some(Link::Clip),
            [_, "v" | "video" | "b", _] => Some(Link::Video),
            [_, "videos" | "clips" | "profile" | "collections", ..] | ["videos"] => {
                Some(Link::Listing)
            }
            [_] => Some(Link::Channel),
            _ => None,
        },
        _ => None,
    }
}

/// The problem with `url` when it is a Twitch link that cannot be clipped.
pub fn refuse(url: &str) -> Option<Problem> {
    match parse(url)? {
        Link::Channel => Some(live_stream(
            "That link is a channel, and live streams aren't supported yet.",
        )),
        Link::Listing => Some(
            Problem::new(
                Code::NotAVideo,
                "That link is a list of videos, not one video.",
            )
            .fix("Open the broadcast, highlight or clip you want and paste its link."),
        ),
        Link::Video | Link::Clip => None,
    }
}

/// Live streams are planned for later. `message` says what was pasted.
pub fn live_stream(message: &str) -> Problem {
    Problem::new(Code::LiveStream, message).fix("Paste the link of a past broadcast, a highlight or a clip instead. A broadcast is ready on Twitch once the stream has ended.")
}

const GQL: &str = "https://gql.twitch.tv/gql";
/// The public Client-ID of Twitch's own web page: anyone's browser sends it.
const CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";
/// The query the web page asks for a broadcast's chat replay with (a hash Twitch can change: [`chat`] then says so).
const COMMENTS_HASH: &str = "b70a3591ff0f4e0313d126c6a1502d79a1c02baebb288227c582044aa76adf6a";
/// How many pages of chat are asked for at once (a busy stream's replay is thousands of them, each of about 60 comments).
const CHAT_WORKERS: usize = 12;
/// The longest the whole replay is waited for.
const CHAT_MOST: Duration = Duration::from_secs(40 * 60);

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(40))
        .build()
}

fn ask(agent: &ureq::Agent, body: &Value) -> Result<Value> {
    let reply = agent
        .post(GQL)
        .set("Client-ID", CLIENT_ID)
        .send_json(body)?;
    Ok(reply.into_json()?)
}

/// What Twitch says about a broadcast beyond what yt-dlp gives: whether it is still being recorded and the language the streamer set.
/// `None` when Twitch cannot be asked (the details are then used as they are).
pub fn facts(id: &str) -> Option<(bool, Option<String>)> {
    let query = format!("{{ video(id:\"{id}\") {{ status language }} }}");
    let reply = ask(&agent(), &json!({ "query": query })).ok()?;
    let video = reply.pointer("/data/video")?;
    let recording = video["status"].as_str() == Some("RECORDING");
    let language = video["language"]
        .as_str()
        .map(str::to_lowercase)
        .filter(|code| {
            (2..=3).contains(&code.len()) && code.chars().all(|c| c.is_ascii_lowercase())
        });
    Some((recording, language))
}

/// One page of the chat replay: the comments (second, text, id) and whether there are more after it.
#[derive(Debug)]
pub struct Page {
    pub comments: Vec<(f64, String, String)>,
    pub more: bool,
}

/// Reads a reply of the comments query. An error from Twitch is an `Err` that says what it was.
pub fn parse_page(reply: &Value) -> Result<Page> {
    let answer = reply.get(0).unwrap_or(reply);
    if let Some(error) = answer["errors"].get(0) {
        return Err(anyhow!(
            "Twitch answered the chat query with an error: {}",
            error["message"].as_str().unwrap_or("unknown")
        ));
    }
    let comments = &answer["data"]["video"]["comments"];
    let mut page = Page {
        comments: Vec::new(),
        more: comments["pageInfo"]["hasNextPage"]
            .as_bool()
            .unwrap_or(false),
    };
    for edge in comments["edges"].as_array().into_iter().flatten() {
        let node = &edge["node"];
        let Some(at) = node["contentOffsetSeconds"].as_f64() else {
            continue;
        };
        // The words of a comment are its fragments; an emote's is its name ("KEKW").
        let text: String = node["message"]["fragments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .collect();
        page.comments.push((
            at,
            text,
            node["id"].as_str().unwrap_or_default().to_string(),
        ));
    }
    Ok(page)
}

fn comments_page(agent: &ureq::Agent, id: &str, offset: u64) -> Result<Page> {
    let body = json!([{
        "operationName": "VideoCommentsByOffsetOrCursor",
        "variables": { "videoID": id, "contentOffsetSeconds": offset },
        "extensions": { "persistedQuery": { "version": 1, "sha256Hash": COMMENTS_HASH } }
    }]);
    let mut last = anyhow!("no try was made");
    for attempt in 0..4u64 {
        match ask(agent, &body).and_then(|reply| parse_page(&reply)) {
            Ok(page) => return Ok(page),
            // A query Twitch no longer knows will not come back by asking again.
            Err(error) if error.to_string().contains("PersistedQuery") => return Err(error),
            Err(error) => {
                last = error;
                std::thread::sleep(Duration::from_millis(700 * (attempt + 1) * (attempt + 1)));
            }
        }
    }
    Err(last)
}

/// The chat replay of a broadcast of `seconds` seconds. Twitch hands out about 60 comments around the second asked for and does not
/// let a page be followed to the next one without signing in, so the replay is walked by asking again at the last comment's second
/// (comments heard twice are dropped by their id). The stream is cut into stretches that are walked side by side.
/// `Ok(None)` when the broadcast has no chat.
pub fn chat(id: &str, seconds: f64, cancel: &AtomicBool) -> Result<Option<Messages>> {
    let agent = agent();
    let began = Instant::now();
    let total = seconds.max(1.0) as u64;
    let workers = CHAT_WORKERS.min((total / 600).max(1) as usize);
    let stretch = total.div_ceil(workers as u64);
    let walked: Vec<Result<Vec<(f64, String, String)>>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..workers as u64)
            .map(|worker| {
                let (agent, from, to) = (
                    &agent,
                    worker * stretch,
                    ((worker + 1) * stretch).min(total),
                );
                scope.spawn(move || {
                    let mut got = Vec::new();
                    let mut at = from;
                    while at < to {
                        if cancel.load(Ordering::Relaxed) {
                            return Err(Problem::cancelled().into());
                        }
                        if began.elapsed() > CHAT_MOST {
                            return Err(anyhow!(
                                "Twitch's chat replay took more than {} minutes",
                                CHAT_MOST.as_secs() / 60
                            ));
                        }
                        let page = comments_page(agent, id, at)?;
                        let last = page
                            .comments
                            .iter()
                            .map(|(second, ..)| *second as u64)
                            .max();
                        got.extend(page.comments);
                        // On to the last comment's second; a page with nothing past `at` and no more after it is the end.
                        match last {
                            Some(last) if last > at => at = last,
                            _ if !page.more => break,
                            _ => at += 1,
                        }
                    }
                    Ok(got)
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
    let mut seen = HashSet::new();
    let mut messages = Vec::new();
    for part in walked {
        for (at, text, comment) in part? {
            if (comment.is_empty() || seen.insert(comment)) && !text.trim().is_empty() {
                messages.push((at, text));
            }
        }
    }
    messages.sort_by(|a, b| a.0.total_cmp(&b.0));
    tracing::info!(
        messages = messages.len(),
        seconds = began.elapsed().as_secs(),
        "twitch: the chat replay is read"
    );
    Ok((!messages.is_empty()).then_some(messages))
}

/// The key that names a Twitch video's work folder: `twitch-<id>` for a broadcast or highlight (yt-dlp calls it `v<id>`)
/// and `twitch-clip-<id>` for a clip, so that a clip and a broadcast never share a folder.
pub fn key(extractor: &str, id: &str) -> String {
    if extractor == "TwitchClips" {
        super::link_key("twitch-clip", id)
    } else {
        super::link_key(
            "twitch",
            id.strip_prefix('v')
                .filter(|rest| rest.chars().all(|c| c.is_ascii_digit()))
                .unwrap_or(id),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_what_a_twitch_link_points_at() {
        let cases = [
            ("https://www.twitch.tv/videos/2927770277", Some(Link::Video)),
            ("https://twitch.tv/videos/2927770277?t=1h2m", Some(Link::Video)),
            ("https://m.twitch.tv/videos/2927770277", Some(Link::Video)),
            ("https://www.twitch.tv/somechannel/v/123", Some(Link::Video)),
            ("https://player.twitch.tv/?video=v123&parent=x.com", Some(Link::Video)),
            ("https://clips.twitch.tv/NonsensicalSlipperyBeanYouWHY", Some(Link::Clip)),
            ("https://clips.twitch.tv/embed?clip=Slug&parent=x.com", Some(Link::Clip)),
            ("https://www.twitch.tv/twitch/clip/StrangeGorgeousCobblerArsonNoSexy?filter=clips&range=7d", Some(Link::Clip)),
            ("https://www.twitch.tv/twitch", Some(Link::Channel)),
            ("https://twitch.tv/Twitch/", Some(Link::Channel)),
            ("https://www.twitch.tv/twitch?sr=a", Some(Link::Channel)),
            ("https://player.twitch.tv/?channel=twitch&parent=x.com", Some(Link::Channel)),
            ("https://www.twitch.tv/twitch/videos?filter=archives", Some(Link::Listing)),
            ("https://www.twitch.tv/twitch/clips", Some(Link::Listing)),
            ("https://www.twitch.tv/videos", Some(Link::Listing)),
            ("https://www.twitch.tv/", None),
            ("https://youtu.be/abc", None),
            ("https://nottwitch.tv/videos/1", None),
            ("not a link", None),
        ];
        for (url, expected) in cases {
            assert_eq!(parse(url), expected, "{url}");
        }
    }

    #[test]
    fn a_channel_is_a_live_stream_and_a_listing_is_not_one_video() {
        let live = refuse("https://www.twitch.tv/kaicenat").unwrap();
        assert_eq!(live.code, Code::LiveStream);
        assert!(
            live.message.contains("live streams aren't supported yet"),
            "{}",
            live.message
        );
        assert_eq!(
            refuse("https://www.twitch.tv/kaicenat/videos")
                .unwrap()
                .code,
            Code::NotAVideo
        );
        assert!(refuse("https://www.twitch.tv/videos/123").is_none());
        assert!(refuse("https://clips.twitch.tv/Slug").is_none());
        assert!(refuse("https://youtu.be/abc").is_none());
    }

    #[test]
    fn a_broadcast_and_a_clip_have_their_own_folders() {
        assert_eq!(key("TwitchVod", "v2927770277"), "twitch-2927770277");
        assert_eq!(key("TwitchClips", "1134607784"), "twitch-clip-1134607784");
        assert_eq!(key("TwitchClips", "Slug-AbC/d"), "twitch-clip-Slug-AbC_d");
    }

    #[test]
    fn the_id_of_a_broadcast_is_read_from_every_kind_of_link_to_one() {
        for url in [
            "https://www.twitch.tv/videos/2944332558",
            "https://twitch.tv/videos/2944332558?t=1h2m",
            "https://m.twitch.tv/videos/2944332558",
            "https://www.twitch.tv/nickeh30/v/2944332558",
            "https://player.twitch.tv/?video=v2944332558&parent=x.com",
            "https://player.twitch.tv/?video=2944332558",
        ] {
            assert_eq!(video_id(url).as_deref(), Some("2944332558"), "{url}");
        }
        for url in [
            "https://www.twitch.tv/nickeh30",
            "https://clips.twitch.tv/Slug",
            "https://www.twitch.tv/videos/abc",
            "https://youtu.be/x",
            "not a link",
        ] {
            assert_eq!(video_id(url), None, "{url}");
        }
    }

    #[test]
    fn a_saved_comments_reply_gives_each_comment_with_its_second_and_its_emotes_as_names() {
        let reply: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/twitch_comments.json"))
                .unwrap();
        let page = parse_page(&reply).unwrap();
        assert!(page.more);
        assert_eq!(page.comments.len(), 4);
        assert!(
            page.comments[0].1.starts_with("Good morning ehWaving"),
            "{}",
            page.comments[0].1
        );
        assert_eq!(
            page.comments[2],
            (
                3333.0,
                "Hit it against a pole".to_string(),
                page.comments[2].2.clone()
            )
        );
        assert!(!page.comments[2].2.is_empty());
    }

    #[test]
    fn an_error_from_twitch_is_an_error_and_a_video_with_no_comments_is_an_empty_page() {
        let integrity = json!([{"errors": [{"message": "failed integrity check"}], "data": {"video": {"comments": null}}}]);
        let error = parse_page(&integrity).unwrap_err().to_string();
        assert!(error.contains("failed integrity check"), "{error}");
        let none = json!([{"data": {"video": {"comments": {"edges": [], "pageInfo": {"hasNextPage": false}}}}}]);
        let page = parse_page(&none).unwrap();
        assert!(page.comments.is_empty() && !page.more);
        // A comment without a second is skipped, and one with no words is kept for the caller to drop.
        let odd = json!([{"data": {"video": {"comments": {"edges": [{"node": {"message": {"fragments": [{"text": "x"}]}}}, {"node": {"contentOffsetSeconds": 5, "message": {"fragments": []}}}], "pageInfo": {}}}}}]);
        assert_eq!(parse_page(&odd).unwrap().comments.len(), 1);
    }
}
