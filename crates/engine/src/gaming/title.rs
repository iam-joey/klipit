//! The title of a gaming clip, as the winning reels write it: a white rounded box on the seam between the streamer's camera and the
//! game, shown for the whole clip, about eight words, usually starting with the streamer's name and describing the reaction, with an
//! emoji at the end on most.
//!
//! The model writes the title (with its emoji as a character). The box is drawn from a font that has no colour emoji, so the emoji
//! is taken off the end of the text and drawn as a picture, one of the stickers the captions package has. Hindi and Hinglish clips
//! never get a title in Devanagari: the model is asked for Roman letters, and a title with any other script is not used.

/// The most characters a title has, with its spaces.
pub const LONGEST: usize = 78;

/// The stickers the captions package can draw, by the emoji they stand for.
const STICKERS: [(&str, &str); 24] = [
    ("💀", "skull"),
    ("☠", "skull"),
    ("😭", "crying"),
    ("😢", "crying"),
    ("😂", "laughing"),
    ("🤣", "laughing"),
    ("😆", "laughing"),
    ("🤯", "mindblown"),
    ("😱", "shocked"),
    ("😨", "shocked"),
    ("😳", "surprised"),
    ("😮", "surprised"),
    ("😲", "surprised"),
    ("🔥", "fire"),
    ("💯", "hundred"),
    ("👀", "eyes"),
    ("❤", "heart"),
    ("🙏", "raised-hands"),
    ("👏", "clap"),
    ("🤔", "thinking"),
    ("❓", "question"),
    ("❗", "exclamation"),
    ("💰", "money"),
    ("⚡", "zap"),
];

fn is_emoji_part(c: char) -> bool {
    let n = c as u32;
    // Symbols and pictographs, emoticons, transport, supplemental symbols, the dingbats and misc symbols, and the joiners.
    (0x1F000..=0x1FAFF).contains(&n)
        || (0x2600..=0x27BF).contains(&n)
        || n == 0xFE0F
        || n == 0x200D
        || n == 0x20E3
}

/// Whether the text has letters of a script that is not Latin: a Hindi title in Devanagari is not used.
pub fn has_other_script(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_alphabetic() && !c.is_ascii() && !('\u{00C0}'..='\u{024F}').contains(&c))
}

/// A title ready to draw: its words, and the sticker for its emoji, if it has one.
#[derive(Debug, Clone, PartialEq)]
pub struct Title {
    pub text: String,
    pub sticker: Option<&'static str>,
}

/// Takes the emoji off the end of `title` (the first one that is a known sticker is kept) and tidies the words. `None` when nothing
/// usable is left, or the title is in another script than Latin.
pub fn parse(title: &str) -> Option<Title> {
    let mut sticker = None;
    let mut text = String::new();
    for c in title.chars() {
        if is_emoji_part(c) {
            if sticker.is_none() {
                sticker = STICKERS
                    .iter()
                    .find(|(emoji, _)| emoji.starts_with(c))
                    .map(|(_, name)| *name);
            }
        } else {
            text.push(c);
        }
    }
    let text = text
        .replace(['"', '“', '”'], "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if text.chars().filter(|c| c.is_alphanumeric()).count() < 3 || has_other_script(&text) {
        return None;
    }
    // Longest first: a title is cut at a word, never in the middle of one.
    let text = if text.chars().count() > LONGEST {
        let mut cut = String::new();
        for word in text.split(' ') {
            if cut.chars().count() + word.chars().count() + 1 > LONGEST {
                break;
            }
            if !cut.is_empty() {
                cut.push(' ');
            }
            cut.push_str(word);
        }
        cut
    } else {
        text
    };
    Some(Title { text, sticker })
}

/// Lines of the title for the box, about 3 words to a line is what the study's reels show: two or three lines of about eight words in
/// all. The box wraps by its width; this only says how many words a title has.
pub fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// What the title check is shown of each clip.
pub struct Subject<'a> {
    pub id: usize,
    pub title: &'a str,
    /// The lines said in the clip, with the second of the clip each starts at.
    pub lines: Vec<(f64, String)>,
    /// What the signals found in it (shouts, laughs, the face, the picture), in words.
    pub seen: Vec<String>,
    /// The second of the clip the reaction peaks at, when it is known.
    pub peak: Option<f64>,
}

/// The request that checks the titles of the clips against what happens in them: each clip's own lines and signals, and the title it has.
/// The model keeps a title that the clip bears out and writes another from the clip's own words for one that it does not.
pub fn check_prompt(streamer_hint: &str, hinglish: bool, subjects: &[Subject]) -> String {
    let mut text = format!(
        "These are titles for short clips of a game stream{streamer_hint}. Each title sits over its clip in a white box for the whole clip. A title must be true of THE CLIP ITSELF: what is said in it and what the signals show, not what happened in the stream before or after it, and not a guess about the game's story. For each clip, check its title against its lines and signals. If every claim in the title is supported by them, return the title unchanged. If it claims something the clip does not say or show (an event, a name, a cause, a feeling that is not there), write a new title from the clip's own words: the streamer's name (as people call them), then what they do or say or react to in this clip, in plain mixed case, about 8 words and never over 12, at most 78 characters including the emoji, ending with one emoji from this list only: 💀 😭 😂 🤯 😱 🔥 👀 💯 ❗. Prefer what is heard (quote or paraphrase the line) over what is guessed. No hashtags, no quotation marks around the title.{}\n\nFor each clip answer with its id, the title to use, and whether the title you were given was supported (true or false).\n",
        if hinglish { " The streamer speaks Hindi or Hinglish: write the title in Roman letters (Hinglish), never Devanagari." } else { "" }
    );
    for subject in subjects {
        let _ = std::fmt::Write::write_fmt(&mut text, format_args!("\nid {}\ntitle: {}\n", subject.id, subject.title));
        if let Some(peak) = subject.peak {
            let _ = std::fmt::Write::write_fmt(&mut text, format_args!("reaction peaks at: {peak:.0} s\n"));
        }
        text.push_str("lines:\n");
        for (at, line) in &subject.lines {
            let _ = std::fmt::Write::write_fmt(&mut text, format_args!("  [{at:.0} s] {line}\n"));
        }
        if subject.lines.is_empty() {
            text.push_str("  (nothing is said)\n");
        }
        let _ = std::fmt::Write::write_fmt(&mut text, format_args!("signals: {}\n", if subject.seen.is_empty() { "none".to_string() } else { subject.seen.join("; ") }));
    }
    text
}

/// The JSON schema of the answer.
pub fn check_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clips"],
        "properties": {"clips": {"type": "array", "maxItems": 100, "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "title", "supported"],
            "properties": {
                "id": {"type": "integer"},
                "title": {"type": "string", "minLength": 3, "maxLength": 120},
                "supported": {"type": "boolean"}
            }
        }}}
    })
}

/// The title to use for a clip that had `given`, when the check answered `answered` and said whether the given one was `supported`: the given
/// one when it was borne out (or the answer cannot be drawn), else the answer when it is a title that can be drawn (Latin letters, a few
/// words, starting with the streamer's name when `name` is given).
pub fn checked(given: &str, answered: &str, supported: bool, name: Option<&str>) -> String {
    if supported {
        return given.to_string();
    }
    let Some(new) = parse(answered) else {
        return given.to_string();
    };
    if name.is_some_and(|name| !new.text.to_lowercase().contains(&name.to_lowercase())) {
        return given.to_string();
    }
    answered.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_emoji_at_the_end_becomes_a_sticker_and_the_words_stay() {
        let title =
            parse("Speed got EXCITED after finding out GTA 6 put him in as an easter egg 😭🔥")
                .unwrap();
        assert_eq!(
            title.text,
            "Speed got EXCITED after finding out GTA 6 put him in as an easter egg"
        );
        assert_eq!(title.sticker, Some("crying"));
        assert_eq!(parse("Kai shocked 😱").unwrap().sticker, Some("shocked"));
        // A skin tone or a variation selector does not matter, and an emoji that has no sticker is only dropped.
        assert_eq!(parse("Speed rages ☠️").unwrap().sticker, Some("skull"));
        let plain = parse("Carry is cooked 🫠").unwrap();
        assert_eq!(
            (plain.text.as_str(), plain.sticker),
            ("Carry is cooked", None)
        );
    }

    #[test]
    fn a_title_in_devanagari_or_with_nothing_left_is_not_used() {
        assert!(parse("कैरी पुलिस से भागा 😭").is_none());
        assert!(parse("Carry पुलिस से भागा").is_none());
        assert!(parse("😭🔥").is_none());
        assert!(parse("  ").is_none());
        assert!(parse("Carry police se bhaag gaya 😂").is_some());
        // Accented Latin letters are fine.
        assert!(parse("Pokémon café crash").is_some());
    }

    #[test]
    fn the_title_check_shows_each_clips_own_lines_and_signals_and_only_a_title_the_clip_does_not_bear_out_is_replaced() {
        let subjects = [Subject {
            id: 3,
            title: "Speed freezes at the cutscene's brutal threat 😱",
            lines: vec![(0.0, "I'm not doing this".to_string()), (4.5, "no no no no".to_string())],
            seen: vec!["a shout: 16 dB above the usual level".to_string()],
            peak: Some(5.0),
        }];
        let text = check_prompt(" by IShowSpeed", false, &subjects);
        assert!(text.contains("id 3") && text.contains("[5 s] ") == false && text.contains("[4 s] no no no no") || text.contains("[5 s] no no no no"), "{text}");
        assert!(text.contains("title: Speed freezes") && text.contains("a shout: 16 dB") && text.contains("reaction peaks at: 5 s"));
        assert!(text.contains("by IShowSpeed") && !text.contains("Roman letters"));
        assert!(check_prompt("", true, &subjects).contains("Roman letters"));
        // Supported: kept. Not supported: the new one, when it can be drawn and names the streamer.
        assert_eq!(checked("Speed screams 😱", "Speed yells again", true, Some("Speed")), "Speed screams 😱");
        assert_eq!(checked("Speed freezes 😱", " Speed yells no no no no 😭 ", false, Some("Speed")), "Speed yells no no no no 😭");
        // An answer in Devanagari, or one that forgot the name, is not used.
        assert_eq!(checked("Carry hansa 😂", "कैरी हँसा 😂", false, Some("Carry")), "Carry hansa 😂");
        assert_eq!(checked("Speed freezes 😱", "He yells 😭", false, Some("Speed")), "Speed freezes 😱");
        assert!(check_schema()["properties"]["clips"]["items"]["required"].as_array().unwrap().len() == 3);
    }

    #[test]
    fn a_long_title_is_cut_at_a_word_and_quotes_are_taken_off() {
        let long = "Speed ".repeat(30);
        let title = parse(&long).unwrap();
        assert!(title.text.chars().count() <= LONGEST && title.text.ends_with("Speed"));
        assert_eq!(
            parse("\"Not again\" says Speed").unwrap().text,
            "Not again says Speed"
        );
        assert_eq!(words("Speed shocked after the ending"), 5);
    }
}
