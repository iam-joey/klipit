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
    "gameplay", "playthrough", "walkthrough", "let's play", "lets play", "gaming", "first time playing", "speedrun", "twitch", "streamer", "fortnite", "minecraft", "roblox", "valorant", "gta",
    "call of duty", "warzone", "elden ring", "league of legends", "apex legends", "stream highlights", "ranked",
];

/// "podcast" or "gaming".
pub fn content_type(input: &str) -> &'static str {
    let words = match intake::parse_source(input) {
        Ok(Source::Link(url)) => about_link(&url),
        Ok(Source::File(path)) => path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default(),
        Err(_) => String::new(),
    };
    of_words(&words)
}

fn of_words(text: &str) -> &'static str {
    let lower = text.to_lowercase().replace('’', "'");
    if lower.split('|').any(|piece| piece.trim() == "gaming") || GAMING.iter().any(|word| lower.contains(word)) {
        "gaming"
    } else {
        "podcast"
    }
}

/// What the site says about the video, as one piece of text: from the saved details when the link was seen before, else asked.
fn about_link(url: &str) -> String {
    let saved = paths::read_json::<Value>(&ytdlp::details_file(url));
    let Some(details) = saved.or_else(|| ytdlp::details(url).ok()) else { return String::new() };
    let text = |name: &str| details[name].as_str().unwrap_or_default().to_string();
    let list = |name: &str| details[name].as_array().map(|items| items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("|")).unwrap_or_default();
    format!("{}|{}|{}|{}", text("title"), text("channel"), list("categories"), list("tags"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_in_the_title_or_the_category_means_gaming_and_anything_else_a_podcast() {
        assert_eq!(of_words("Kai Cenat's First Time Playing GTA 6!|Kai Cenat|Gaming|"), "gaming");
        assert_eq!(of_words("A title|A channel|Gaming|"), "gaming");
        assert_eq!(of_words("Minecraft speedrun world record"), "gaming");
        assert_eq!(of_words("Do THIS Habit 10 Minutes Before Sleeping|Dr Mike|People & Blogs|"), "podcast");
        assert_eq!(of_words("Lex Fridman interview with a historian|Lex|Education"), "podcast");
        assert_eq!(of_words(""), "podcast");
    }

    #[test]
    fn a_file_is_judged_by_its_name_and_a_missing_one_is_a_podcast() {
        assert_eq!(content_type("/no/such/file-gameplay.mp4"), "podcast");
    }
}
