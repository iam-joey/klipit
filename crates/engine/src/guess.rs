//! The app's guess at what kind of video a link or file is, so that the Podcast / Gaming switch starts in the right place.
//!
//! It looks only at what the site says about the video (its category, title, channel and tags) or at a file's name, so it
//! costs one quick request and no model. The person can change the switch; the model is asked about the video's kind only
//! when nothing was chosen (the command line).

use serde_json::Value;

use crate::intake::{self, ytdlp, Source};
use crate::paths;

/// Words that, in a title, a channel or a tag, mean someone is playing a game.
const GAMING: [&str; 22] = [
    "gameplay",
    "playthrough",
    "walkthrough",
    "let's play",
    "lets play",
    "gaming",
    "first time playing",
    "speedrun",
    "twitch",
    "streamer",
    "fortnite",
    "minecraft",
    "roblox",
    "valorant",
    "gta",
    "call of duty",
    "warzone",
    "elden ring",
    "league of legends",
    "apex legends",
    "stream highlights",
    "ranked",
];

/// Twitch categories where people talk instead of playing a game (a Twitch video's category is the game being played).
const TALKING: [&str; 13] = [
    "just chatting",
    "talk shows & podcasts",
    "irl",
    "music",
    "art",
    "asmr",
    "politics",
    "special events",
    "science & technology",
    "food & drink",
    "fitness & health",
    "travel & outdoors",
    "pools, hot tubs, and beaches",
];
/// Words that, in the title of a Twitch video, mean people talking.
const TALK_TITLE: [&str; 4] = ["podcast", "interview", "just chatting", "q&a"];

/// "podcast" or "gaming".
pub fn content_type(input: &str) -> &'static str {
    match intake::parse_source(input) {
        Ok(Source::Link(url)) => match link_details(&url) {
            Some(details) if is_twitch(&details) => of_twitch(&details),
            Some(details) => of_words(&about(&details)),
            None => "podcast",
        },
        Ok(Source::File(path)) => of_words(
            &path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default(),
        ),
        Err(_) => "podcast",
    }
}

fn of_words(text: &str) -> &'static str {
    let lower = text.to_lowercase().replace('’', "'");
    if lower.split('|').any(|piece| piece.trim() == "gaming")
        || GAMING.iter().any(|word| lower.contains(word))
    {
        "gaming"
    } else {
        "podcast"
    }
}

/// What the site says about the video: the saved details when the link was seen before, else asked.
fn link_details(url: &str) -> Option<Value> {
    paths::read_json::<Value>(&ytdlp::details_file(url)).or_else(|| ytdlp::details(url).ok())
}

fn is_twitch(details: &Value) -> bool {
    details["extractor_key"]
        .as_str()
        .is_some_and(|name| name.starts_with("Twitch"))
}

/// A Twitch video is a stream or a clip of one, so gaming unless what it says it is about is talking: its title, or its
/// category (the game; a broadcast has one per stretch of it, and the one that fills most of the video counts).
fn of_twitch(details: &Value) -> &'static str {
    let talking = |name: &str| TALKING.contains(&name.to_lowercase().as_str());
    let title = details["title"].as_str().unwrap_or_default().to_lowercase();
    if TALK_TITLE.iter().any(|word| title.contains(word)) {
        return "podcast";
    }
    let stretches = details["chapters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|chapter| {
            Some((
                chapter["end_time"].as_f64()? - chapter["start_time"].as_f64()?,
                talking(chapter["title"].as_str()?),
            ))
        });
    let (talk, total) = stretches.fold((0.0, 0.0), |(talk, total), (length, is_talk)| {
        (talk + if is_talk { length } else { 0.0 }, total + length)
    });
    if total > 0.0 {
        return if talk * 2.0 > total {
            "podcast"
        } else {
            "gaming"
        };
    }
    let categories: Vec<&str> = details["categories"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if !categories.is_empty() && categories.iter().all(|name| talking(name)) {
        "podcast"
    } else {
        "gaming"
    }
}

/// What the site says about the video, as one piece of text.
fn about(details: &Value) -> String {
    let text = |name: &str| details[name].as_str().unwrap_or_default().to_string();
    let list = |name: &str| {
        details[name]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .unwrap_or_default()
    };
    format!(
        "{}|{}|{}|{}",
        text("title"),
        text("channel"),
        list("categories"),
        list("tags")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_in_the_title_or_the_category_means_gaming_and_anything_else_a_podcast() {
        assert_eq!(
            of_words("Kai Cenat's First Time Playing GTA 6!|Kai Cenat|Gaming|"),
            "gaming"
        );
        assert_eq!(of_words("A title|A channel|Gaming|"), "gaming");
        assert_eq!(of_words("Minecraft speedrun world record"), "gaming");
        assert_eq!(
            of_words("Do THIS Habit 10 Minutes Before Sleeping|Dr Mike|People & Blogs|"),
            "podcast"
        );
        assert_eq!(
            of_words("Lex Fridman interview with a historian|Lex|Education"),
            "podcast"
        );
        assert_eq!(of_words(""), "podcast");
    }

    #[test]
    fn a_twitch_video_is_gaming_unless_it_is_about_talking() {
        use serde_json::json;
        let twitch = |title: &str, categories: Value, chapters: Value| json!({"extractor_key": "TwitchVod", "title": title, "categories": categories, "chapters": chapters});
        assert!(
            is_twitch(&twitch("x", json!(null), json!(null)))
                && !is_twitch(&json!({"extractor_key": "Youtube"}))
        );
        // A game, no category known, or a game's name in no list: gaming.
        assert_eq!(
            of_twitch(&twitch("Road to Diamond", json!(["Valorant"]), json!(null))),
            "gaming"
        );
        assert_eq!(
            of_twitch(&twitch("Late night stream", json!(null), json!(null))),
            "gaming"
        );
        // Talking categories, and the title's own words.
        assert_eq!(
            of_twitch(&twitch(
                "hanging out",
                json!(["Just Chatting"]),
                json!(null)
            )),
            "podcast"
        );
        assert_eq!(
            of_twitch(&twitch(
                "Interview with the devs",
                json!(["Elden Ring"]),
                json!(null)
            )),
            "podcast"
        );
        // A broadcast with several stretches counts what fills most of it.
        let talk_most = json!([{"title": "Just Chatting", "start_time": 0, "end_time": 6000}, {"title": "Fortnite", "start_time": 6000, "end_time": 7000}]);
        let play_most = json!([{"title": "Just Chatting", "start_time": 0, "end_time": 1000}, {"title": "Fortnite", "start_time": 1000, "end_time": 7000}]);
        assert_eq!(
            of_twitch(&twitch("Sunday", json!(null), talk_most)),
            "podcast"
        );
        assert_eq!(
            of_twitch(&twitch("Sunday", json!(null), play_most)),
            "gaming"
        );
        // The channel's name ("Twitch") or "TwitchCon" is not a game.
        assert_eq!(
            of_twitch(
                &json!({"extractor_key": "TwitchClips", "title": "D:", "channel": "Twitch", "categories": ["Just Chatting"]})
            ),
            "podcast"
        );
    }

    #[test]
    fn a_file_is_judged_by_its_name_and_a_missing_one_is_a_podcast() {
        assert_eq!(content_type("/no/such/file-gameplay.mp4"), "podcast");
    }
}
