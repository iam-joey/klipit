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
