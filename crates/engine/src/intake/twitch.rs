//! Twitch links. yt-dlp does the downloading, as for every site; this says what a Twitch link points at, and turns away
//! the ones Clipkit cannot clip: a channel (which is its live stream) and a page that lists videos.
//!
//! Supported: a past broadcast or a highlight (`twitch.tv/videos/<id>`) and a clip (`clips.twitch.tv/<slug>`,
//! `twitch.tv/<channel>/clip/<slug>`). A video for subscribers only is turned away by the downloader's own error (see
//! `ytdlp::classify`).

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
}
