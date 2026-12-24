//! The chat replay of a finished stream, from whichever site it is on, saved the way the gaming signals read it.
//!
//! YouTube's replay is a file yt-dlp writes (see [`super::ytdlp::live_chat`]). Twitch and Kick have no such file: their replays are asked
//! of the sites' own services ([`super::twitch::chat`], [`super::kick::chat`]) and saved as `live_chat.json` with a line each
//! (`{"at": seconds into the stream, "text": "what it says"}`), which `gaming::chat::read` reads as well as YouTube's.
//!
//! A chat that cannot be fetched is never the find's failure: the caller goes on without it and says so.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::Result;

use super::{kick, twitch, ytdlp};
use crate::problem::Problem;

/// A chat replay: each message's second of the stream and its text.
pub type Messages = Vec<(f64, String)>;

/// The name of the saved replay in the video's folder.
pub const FILE: &str = "live_chat.json";

/// The chat replay of the video `url` is, saved as [`FILE`] in `folder`; `None` when it has none (remembered, so that it is not asked again
/// each time) or when fetching it failed less than a day ago. An `Err` is a failure to fetch it, and a stop asked for.
pub fn fetch(url: &str, folder: &Path, cancel: &AtomicBool) -> Result<Option<PathBuf>> {
    match ytdlp::site_tag_of(url) {
        "twitch" | "kick" => replay(url, folder, cancel),
        _ => ytdlp::live_chat(url, folder, cancel),
    }
}

fn replay(url: &str, folder: &Path, cancel: &AtomicBool) -> Result<Option<PathBuf>> {
    ytdlp::ensure_link(url)?;
    let kept = folder.join(FILE);
    if kept.is_file() {
        return Ok(Some(kept));
    }
    if ytdlp::no_chat_marked(folder) || ytdlp::chat_failed_lately(folder) {
        return Ok(None);
    }
    let found = fetch_messages(url, cancel).inspect_err(|error| {
        // A stop is not a failure of the fetch.
        if !Problem::is_cancelled(error) {
            ytdlp::mark_chat_failed(folder);
        }
    })?;
    let Some(messages) = found else {
        ytdlp::mark_no_chat(folder);
        return Ok(None);
    };
    write(&kept, &messages)?;
    Ok(Some(kept))
}

fn fetch_messages(url: &str, cancel: &AtomicBool) -> Result<Option<Messages>> {
    let details = ytdlp::details(url)?;
    let seconds = details["duration"].as_f64().unwrap_or(0.0);
    if ytdlp::site_tag_of(url) == "twitch" {
        let id = details["id"]
            .as_str()
            .map(|id| id.strip_prefix('v').unwrap_or(id).to_string())
            .or_else(|| twitch::video_id(url));
        return match id {
            Some(id) => twitch::chat(&id, seconds, cancel),
            None => Ok(None),
        };
    }
    // Kick: the chat is the channel's, from the moment the stream started.
    let started = details["timestamp"].as_i64();
    let channel = details["channel_id"]
        .as_str()
        .map(str::to_string)
        .or_else(|| kick::channel_id(url));
    match (channel, started) {
        (Some(channel), Some(started)) => kick::chat(&channel, started, seconds, cancel),
        _ => Ok(None),
    }
}

/// Saves `messages` as the replay file `file`.
pub fn write(file: &Path, messages: &Messages) -> Result<()> {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::fs::File::create(file)?);
    for (at, text) in messages {
        writeln!(out, "{}", serde_json::json!({ "at": at, "text": text }))?;
    }
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    #[test]
    fn a_saved_replay_is_one_json_line_a_message() {
        let folder = scratch("chatlog-write");
        let file = folder.join(FILE);
        write(
            &file,
            &vec![
                (12.0, "KEKW".to_string()),
                (13.5, "w \"streamer\"".to_string()),
            ],
        )
        .unwrap();
        let lines: Vec<serde_json::Value> = std::fs::read_to_string(&file)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1]["at"], 13.5);
        assert_eq!(lines[1]["text"], "w \"streamer\"");
    }

    #[test]
    fn a_replay_kept_in_the_folder_is_given_back_and_a_site_with_no_chat_is_not_asked_again() {
        let folder = scratch("chatlog-kept");
        let never = AtomicBool::new(false);
        let url = "https://www.twitch.tv/videos/1";
        std::fs::write(folder.join("live_chat.none"), "").unwrap();
        assert_eq!(fetch(url, &folder, &never).unwrap(), None);
        std::fs::remove_file(folder.join("live_chat.none")).unwrap();
        std::fs::write(folder.join(FILE), "").unwrap();
        assert_eq!(
            fetch(url, &folder, &never).unwrap(),
            Some(folder.join(FILE))
        );
        // A fetch that failed a moment ago is not made again at once.
        std::fs::remove_file(folder.join(FILE)).unwrap();
        std::fs::write(folder.join("live_chat.failed"), "").unwrap();
        assert_eq!(
            fetch(
                "https://kick.com/ogl/videos/01a22504-a880-7c28-9a6f-7f694a267e3c",
                &folder,
                &never
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn a_file_on_this_mac_is_never_asked_of_a_site() {
        let folder = scratch("chatlog-file");
        assert!(fetch("/Users/you/video.mp4", &folder, &AtomicBool::new(false)).is_err());
    }
}
