//! The title of a gaming clip, as the reference reels write it: a white rounded box on the seam between the streamer's camera and the
//! game, shown for the whole clip: one event in five to eight words on two lines, starting with the streamer's name or the thing itself,
//! with an emoji at the end on most.
//!
//! The model writes the title (with its emoji as a character). The box is drawn from a font that has no colour emoji, so the emoji
//! is taken off the end of the text and drawn as a picture, one of the stickers the captions package has. Hindi and Hinglish clips
//! never get a title in Devanagari: the model is asked for Roman letters, and a title with any other script is not used.
//!
//! How long a title may be is one test, [`fits`], used wherever a title is taken or replaced ([`replacement`]). A title is never
//! chopped to make it fit: one that is too long is asked for again, and a replacement that is too long is not taken.

/// The most words a title has, and the most characters with its spaces and its emoji (the reference reels' white-box titles have a
/// median of 8 words and 40 characters, on two lines).
pub const MOST_WORDS: usize = 8;
pub const MOST_CHARACTERS: usize = 48;

/// What every request that writes a title is told about its length and shape, in the same words.
pub const RULE: &str = "ONE event in 5 to 8 words, never more than 8, and at most 48 characters including the emoji: it has to fit on two short lines. No second clause and no second event: no \"then\", \"after which\", \"while\" or \"and\" joining a second thing that happens; leave the rest out. It starts with the streamer's name (the name people call them, not the channel's handle) or with the thing itself, in plain mixed case. It is written in English even when the streamer speaks another language (a Czech stream gets an English title); only a Hindi or Hinglish stream may have a title in Roman Hinglish";

/// The emoji a title may end with, as every request lists them.
pub const EMOJI: &str = "💀 😭 😂 🤯 😱 🔥 👀 💯 ❗";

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
/// usable is left, or the title is in another script than Latin. The words are never cut short: a title made before titles had a
/// length is drawn whole (the box makes it smaller), and a new one is held to [`fits`] when it is taken.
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
    Some(Title { text, sticker })
}

/// How many words a title has.
pub fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// How long `title` is as it is counted against [`MOST_CHARACTERS`]: its words with their spaces, and two more (a space and the emoji)
/// when it has an emoji.
pub fn characters(title: &str) -> usize {
    let text: String = title.chars().filter(|c| !is_emoji_part(*c)).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().count()
        + if title.chars().any(is_emoji_part) {
            2
        } else {
            0
        }
}

/// The one test of a title's length: at most [`MOST_WORDS`] words and [`MOST_CHARACTERS`] characters with its emoji. (The emoji is not a word.)
pub fn fits(title: &str) -> bool {
    let text: String = title.chars().filter(|c| !is_emoji_part(*c)).collect();
    words(&text) <= MOST_WORDS && characters(title) <= MOST_CHARACTERS
}

/// The name people call the streamer, as the titles of `titles` (the picks, best first) have it: the first word that most of them
/// start with, when at least two do. `None` when no two titles start alike (a title may start with the thing itself: "THESE NPC'S
/// ARE BUILT DIFFERENT" does not make the streamer "THESE").
pub fn streamer_name<'a>(titles: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for word in titles.filter_map(|title| title.split_whitespace().next()) {
        let word = word
            .trim_end_matches("'s")
            .trim_matches(|c: char| !c.is_alphanumeric());
        if word.chars().count() < 2 {
            continue;
        }
        match counts
            .iter_mut()
            .find(|(known, _)| known.eq_ignore_ascii_case(word))
        {
            Some((_, count)) => *count += 1,
            None => counts.push((word.to_string(), 1)),
        }
    }
    // (The first of two words that come as often wins: the titles are best first.)
    let most = counts
        .iter()
        .map(|(_, count)| *count)
        .max()
        .filter(|count| *count >= 2)?;
    counts
        .into_iter()
        .find(|(_, count)| *count == most)
        .map(|(word, _)| word)
}

/// `new` as the title to put in the place of `given`, or `None` when it is not to be taken. A new title is taken when it can be drawn
/// (Latin letters, a few words), is inside the length ([`fits`]), is not longer than the one it replaces (unless that one is itself
/// too long), and either names the streamer (`name`, when it is known) or has four words (a title of the thing itself).
pub fn replacement(given: &str, new: &str, name: Option<&str>) -> Option<String> {
    let new = new.trim();
    let parsed = parse(new)?;
    if !fits(new) || (fits(given) && characters(new) > characters(given)) {
        return None;
    }
    let named = name.is_none_or(|name| parsed.text.to_lowercase().contains(&name.to_lowercase()));
    (named || words(&parsed.text) >= 4).then(|| new.to_string())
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

/// What a request that writes a title for a Hindi or Hinglish stream is told about its language: the title stays in the language it was
/// first written in, and is never in Devanagari.
pub const HINGLISH: &str = " The streamer speaks Hindi or Hinglish. A new title stays in the language the current title is in: an English title stays English, and a Hinglish title stays Hinglish in Roman letters. Never Devanagari.";

/// The request that checks the titles of the clips against what happens in them and against the length a title may have: each clip's own
/// lines and signals, and the title it has. The model keeps a title that names nothing the clip does not bear out and is short enough,
/// and writes another from the clip's own words for one that is not.
pub fn check_prompt(streamer_hint: &str, hinglish: bool, subjects: &[Subject]) -> String {
    let mut text = format!(
        "These are titles for short clips of a game stream{streamer_hint}. Each title sits over its clip in a white box for the whole clip, on two short lines. A title must be TRUE of the clip itself and SHORT. \
         True: it names nothing that the clip does not say or show (what is said in it and what the signals show, not what happened in the stream before or after it, and not a guess about the game's story). A title is not wrong for leaving out a detail or a second event: it names one thing that happens, not everything. \
         Short: {RULE}. \
         For each clip, check its title against its lines and signals. If it is true and short, return it unchanged and answer supported true. If it names something the clip does not say or show (an event, a name, a cause, a feeling that is not there), answer supported false. If it is not supported, or it is over 8 words or over 48 characters, write a new title of the clip's main event from the clip's own words, inside that length and not longer than the title you were given, ending with one emoji from this list only: {EMOJI}. Prefer what is heard (quote or paraphrase the line) over what is guessed. No hashtags, no quotation marks around the title. Write it in the language the title you were given is in.{}\n\nFor each clip answer with its id, the title to use, and whether the title you were given was supported (true or false).\n",
        if hinglish { HINGLISH } else { "" }
    );
    for subject in subjects {
        let _ = std::fmt::Write::write_fmt(
            &mut text,
            format_args!("\nid {}\ntitle: {}\n", subject.id, subject.title),
        );
        if let Some(peak) = subject.peak {
            let _ = std::fmt::Write::write_fmt(
                &mut text,
                format_args!("reaction peaks at: {peak:.0} s\n"),
            );
        }
        text.push_str("lines:\n");
        for (at, line) in &subject.lines {
            let _ = std::fmt::Write::write_fmt(&mut text, format_args!("  [{at:.0} s] {line}\n"));
        }
        if subject.lines.is_empty() {
            text.push_str("  (nothing is said)\n");
        }
        let _ = std::fmt::Write::write_fmt(
            &mut text,
            format_args!(
                "signals: {}\n",
                if subject.seen.is_empty() {
                    "none".to_string()
                } else {
                    subject.seen.join("; ")
                }
            ),
        );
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

/// The title to use for a clip that had `given`, when the check answered `answered` and said whether the given one was `supported`: the
/// given one when it was borne out and is inside the length, else the answer when it may take its place (see [`replacement`]), else the
/// given one still.
pub fn checked(given: &str, answered: &str, supported: bool, name: Option<&str>) -> String {
    if supported && fits(given) {
        return given.to_string();
    }
    replacement(given, answered, name).unwrap_or_else(|| given.to_string())
}

/// The last word on a title that is still longer than a title may be after it was asked for again: it is refused, and the clip takes its
/// short title (the two to five words the picker wrote for the same clip) when that can be drawn. With none, the long title stays, and is
/// drawn whole. Returns how many titles were still too long.
pub fn without_long_titles(picks: &mut [crate::picks::Pick]) -> usize {
    let mut refused = 0;
    for pick in picks.iter_mut().filter(|pick| !fits(&pick.title)) {
        refused += 1;
        let short = pick.short_title.trim().to_string();
        let reason = if parse(&short).is_some() && fits(&short) {
            let was = std::mem::replace(&mut pick.title, short);
            format!("the title \"{was}\" is longer than a title may be ({MOST_WORDS} words, {MOST_CHARACTERS} characters) and no shorter one was written: the short title is used")
        } else {
            format!("the title is longer than a title may be ({MOST_WORDS} words, {MOST_CHARACTERS} characters) and no shorter one was written: it stays")
        };
        pick.adjustments.push(crate::picks::Adjustment {
            points: 0.0,
            reason,
        });
    }
    refused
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
    fn the_title_check_shows_each_clips_own_lines_and_signals_and_only_a_title_the_clip_does_not_bear_out_is_replaced(
    ) {
        let subjects = [Subject {
            id: 3,
            title: "Speed freezes at the cutscene's brutal threat 😱",
            lines: vec![
                (0.0, "I'm not doing this".to_string()),
                (4.5, "no no no no".to_string()),
            ],
            seen: vec!["a shout: 16 dB above the usual level".to_string()],
            peak: Some(5.0),
        }];
        let text = check_prompt(" by IShowSpeed", false, &subjects);
        assert!(
            text.contains("id 3")
                && text.contains("[5 s] ") == false
                && text.contains("[4 s] no no no no")
                || text.contains("[5 s] no no no no"),
            "{text}"
        );
        assert!(
            text.contains("title: Speed freezes")
                && text.contains("a shout: 16 dB")
                && text.contains("reaction peaks at: 5 s")
        );
        assert!(text.contains("by IShowSpeed") && !text.contains("Roman letters"));
        assert!(check_prompt("", true, &subjects).contains("Roman letters"));
        // Supported: kept. Not supported: the new one, when it can be drawn and names the streamer.
        assert_eq!(
            checked("Speed screams 😱", "Speed yells again", true, Some("Speed")),
            "Speed screams 😱"
        );
        assert_eq!(
            checked(
                "Speed freezes at the brutal threat 😱",
                " Speed yells no no no no 😭 ",
                false,
                Some("Speed")
            ),
            "Speed yells no no no no 😭"
        );
        // An answer in Devanagari, or one that forgot the name and is no title of a thing either, is not used.
        assert_eq!(
            checked("Carry hansa 😂", "कैरी हँसा 😂", false, Some("Carry")),
            "Carry hansa 😂"
        );
        assert_eq!(
            checked("Speed freezes 😱", "He yells 😭", false, Some("Speed")),
            "Speed freezes 😱"
        );
        // A title that is true but too long is replaced by the shorter one the check wrote; a longer answer is never taken.
        let long = "Speed got EXCITED after finding out GTA 6 put him in as an easter egg 😭";
        assert_eq!(
            checked(long, "Speed finds himself in GTA 6 😭", true, Some("Speed")),
            "Speed finds himself in GTA 6 😭"
        );
        assert_eq!(
            checked(
                long,
                "Speed got EXCITED after finding out that GTA 6 put him in the game 😭",
                true,
                Some("Speed")
            ),
            long
        );
        assert!(
            check_schema()["properties"]["clips"]["items"]["required"]
                .as_array()
                .unwrap()
                .len()
                == 3
        );
    }

    #[test]
    fn a_long_title_is_never_cut_short_and_quotes_are_taken_off() {
        let long = "Kai treats incoming jet missiles like boxing punches while flying to the base";
        assert_eq!(parse(long).unwrap().text, long);
        assert_eq!(
            parse("\"Not again\" says Speed").unwrap().text,
            "Not again says Speed"
        );
        assert_eq!(words("Speed shocked after the ending"), 5);
    }

    #[test]
    fn a_title_fits_with_eight_words_and_forty_eight_characters_counting_its_emoji() {
        // The reference reels' own: all inside.
        for title in [
            "THESE NPC'S ARE BUILT DIFFERENT",
            "Speed finally met Lucia 😭",
            "Speed's reaction after THAT heartbreaking ending",
            "Since when in GTA you need a key 💀",
            "Kai reaction on GTA graphics",
        ] {
            assert!(fits(title), "{title}");
        }
        // Nine words; and eight words that are too many characters.
        assert!(!fits(
            "Mythpat tries to befriend bikers then asks about gun"
        ));
        assert!(!fits(
            "Mythpat accidentally befriends extremely dangerous motorcycle gangsters outside"
        ));
        // The emoji counts as two characters (it and its space) and as no word.
        let exact = "Speed shocked after seeing emotions in GTA six";
        assert_eq!((characters(exact), words(exact)), (46, 8));
        assert!(fits(&format!("{exact} 😭")) && !fits(&format!("{exact}!! 😭")));
        assert_eq!(characters("Kai  shocked 😱🔥"), 13);
    }

    #[test]
    fn a_replacement_is_taken_only_when_it_fits_and_is_not_longer_than_the_title_it_replaces() {
        let given = "Mythpat scolds Jason for the hard robbery 😂";
        // Shorter and inside the length: taken, trimmed.
        assert_eq!(
            replacement(
                given,
                " Jason makes an easy robbery hard 😂 ",
                Some("Mythpat")
            )
            .as_deref(),
            Some("Jason makes an easy robbery hard 😂")
        );
        // Longer than what it replaces, though inside the length: not taken. Over the length: not taken, and never chopped.
        assert_eq!(
            replacement(
                given,
                "Mythpat scolds Jason for the very hard robbery 😂",
                Some("Mythpat")
            ),
            None
        );
        assert_eq!(
            replacement(
                given,
                "Mythpat scolds Jason for turning back and making an easy climb difficult 😂",
                Some("Mythpat")
            ),
            None
        );
        // In the place of a title that is itself too long, anything that fits is taken.
        let long = "Mythpat tries to befriend bikers, then asks why he pulled a gun 😂";
        assert_eq!(
            replacement(
                long,
                "Mythpat befriends bikers, gets a gun 😂",
                Some("Mythpat")
            )
            .as_deref(),
            Some("Mythpat befriends bikers, gets a gun 😂")
        );
        // Neither the name nor four words, or another script: not a title.
        assert_eq!(replacement(long, "He yells 😭", Some("Mythpat")), None);
        assert_eq!(replacement(long, "मिथपैट भागा", None), None);
        assert_eq!(
            replacement(long, "Bandook kyon nikali bhai 😂", Some("Mythpat")).as_deref(),
            Some("Bandook kyon nikali bhai 😂")
        );
    }

    #[test]
    fn the_streamers_name_is_the_word_most_titles_start_with_and_not_the_first_word_of_the_best_title(
    ) {
        let titles = [
            "THESE NPC'S ARE BUILT DIFFERENT",
            "Speed finally met Lucia",
            "Speed's car flies 💀",
            "Since when do you need a key",
        ];
        assert_eq!(streamer_name(titles.into_iter()).as_deref(), Some("Speed"));
        // No two titles start alike: no name is known, and a replacement is then not held to one.
        assert_eq!(
            streamer_name(
                ["THESE NPC'S ARE BUILT DIFFERENT", "Speed finally met Lucia"].into_iter()
            ),
            None
        );
        assert_eq!(streamer_name(std::iter::empty()), None);
        assert_eq!(
            checked(
                "THESE NPC'S ARE BUILT WRONG",
                "Speed hits a pole 😭",
                false,
                None
            ),
            "Speed hits a pole 😭"
        );
    }

    #[test]
    fn a_title_that_stayed_too_long_gives_way_to_the_clips_short_title_and_stays_when_there_is_none(
    ) {
        use crate::gaming::shape::tests::a_pick_scored;
        let long = "Mythpat tries to befriend bikers, then asks why he pulled a gun 😂";
        let mut picks = vec![
            a_pick_scored(0.0, 30.0, 6.0),
            a_pick_scored(40.0, 70.0, 5.0),
            a_pick_scored(80.0, 110.0, 4.0),
        ];
        picks[0].title = "Mythpat befriends bikers, gets a gun 😂".into();
        picks[1].title = long.into();
        picks[1].short_title = "Bandook kyon nikali".into();
        picks[2].title = long.into();
        assert_eq!(without_long_titles(&mut picks), 2);
        assert_eq!(picks[0].title, "Mythpat befriends bikers, gets a gun 😂");
        assert!(picks[0].adjustments.is_empty());
        assert_eq!(picks[1].title, "Bandook kyon nikali");
        assert!(picks[1]
            .adjustments
            .last()
            .unwrap()
            .reason
            .contains("the short title is used"));
        // With no short title nothing is made up and nothing is chopped: the title stays whole.
        assert_eq!(picks[2].title, long);
        assert!(picks[2]
            .adjustments
            .last()
            .unwrap()
            .reason
            .ends_with("it stays"));
    }

    #[test]
    fn every_title_request_states_the_same_length_rule() {
        let text = check_prompt("", true, &[]);
        assert!(
            text.contains(RULE)
                && text.contains(EMOJI)
                && text.contains("Never Devanagari")
                && text.contains("stays English")
        );
        assert!(
            RULE.contains("5 to 8 words")
                && RULE.contains("48 characters")
                && RULE.contains("\"then\"")
        );
        assert!(text.contains("not wrong for leaving out a detail"));
    }

    #[test]
    fn titles_are_asked_for_in_english_even_when_the_stream_is_not_in_english() {
        assert!(RULE.contains("written in English even when the streamer speaks another language"));
        assert!(include_str!("../picks/prompts/gaming.md").contains(
            "The title is in English even when the stream is spoken in another language"
        ));
        // A Czech title in Latin letters is not "another script", so only the request keeps it in English.
        assert!(!has_other_script("Fatty ztratil řidičák 😂"));
    }
}
