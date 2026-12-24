//! Swear words: nothing is censored unless the person chooses it.
//!
//! The clip file always keeps the words as they were said. What a caption shows and what the export lets be heard is
//! worked out from the clip's [`SwearMode`] when the captions are drawn and the sound is mixed, so switching the mode
//! back and forth loses nothing.
//!
//! Which words count is a data file, `swears.json` (one list of word starts for each language), which a file named
//! `clip-swears.json` in the Clipkit home folder replaces as a whole.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::{caption, settings, ClipFile, Fix, Span, Timeline};
use crate::problem::{Code, Problem};

const FILE: &str = "clip-swears.json";
const BUILT_IN: &str = include_str!("swears.json");

/// What is done about the swear words of a clip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwearMode {
    /// As said, in the captions and in the sound.
    #[default]
    Show,
    /// Starred in the captions: "f***".
    Star,
    /// Starred in the captions, and the word is silent in the sound.
    StarMute,
    /// Starred in the captions, and a beep takes the word's place in the sound.
    StarBleep,
}

/// What takes the place of a swear word in the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cover {
    Silence,
    Bleep,
}

impl SwearMode {
    pub const ALL: [SwearMode; 4] = [Self::Show, Self::Star, Self::StarMute, Self::StarBleep];

    pub fn name(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Star => "star",
            Self::StarMute => "star_mute",
            Self::StarBleep => "star_bleep",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name() == text)
            .ok_or_else(|| {
                Problem::new(
                    Code::BadInput,
                    format!("\"{text}\" is not a way to treat swear words."),
                )
                .fix(format!(
                    "Use one of: {}.",
                    Self::ALL.map(Self::name).join(", ")
                ))
                .into()
            })
    }

    /// Captions star the swear words.
    pub fn stars(self) -> bool {
        self != Self::Show
    }

    /// What replaces the word in the sound, if anything does.
    pub fn cover(self) -> Option<Cover> {
        match self {
            Self::StarMute => Some(Cover::Silence),
            Self::StarBleep => Some(Cover::Bleep),
            Self::Show | Self::Star => None,
        }
    }
}

/// The start of each swear in `language`, in lower case. `None` when there is no list for the language.
pub fn stems(home: &Path, language: &str) -> Result<Option<Vec<String>>> {
    Ok(
        settings::list(home, FILE, BUILT_IN, language)?.map(|words| {
            words
                .iter()
                .map(|word| word.to_lowercase())
                .filter(|word| !word.is_empty())
                .collect()
        }),
    )
}

fn is_swear(stems: &[String], text: &str) -> bool {
    let lower = text.to_lowercase();
    stems.iter().any(|stem| lower.contains(stem.as_str()))
}

/// Keeps the first letter of each swear and stars the rest: "fucking" -> "f***ing".
/// `stems` are lower case and match anywhere in a word, so "bullshit" is starred too. `None` when `text` has none.
fn star(stems: &[String], text: &str) -> Option<String> {
    // Nearly every word is clean, so find that out before building anything.
    if !is_swear(stems, text) {
        return None;
    }
    let mut shown: Vec<char> = text.chars().collect();
    let mut changed = false;
    for stem in stems {
        let stem: Vec<char> = stem.chars().collect();
        // Lower-casing letter by letter keeps both lists the same length.
        while let Some(at) = shown.windows(stem.len()).position(|part| {
            part.iter()
                .zip(&stem)
                .all(|(letter, wanted)| letter.to_lowercase().next() == Some(*wanted))
        }) {
            shown[at + 1..at + stem.len()].fill('*');
            changed = true;
        }
    }
    changed.then(|| shown.into_iter().collect())
}

/// A clip's swear mode with the words it applies to.
pub struct Censor {
    mode: SwearMode,
    stems: Vec<String>,
}

impl Censor {
    pub fn new(mode: SwearMode, stems: Vec<String>) -> Self {
        Self { mode, stems }
    }

    /// Nothing is censored.
    #[cfg(test)]
    pub fn none() -> Self {
        Self::new(SwearMode::Show, Vec::new())
    }

    /// The censor for `clip`, with the swear list of its language. A language with no list has nothing to censor.
    pub fn for_clip(home: &Path, clip: &ClipFile) -> Result<Self> {
        let mode = clip.captions.swears;
        // Showing swears as said never needs the list.
        let stems = if mode.stars() {
            stems(home, &clip.video.language)?.unwrap_or_default()
        } else {
            Vec::new()
        };
        Ok(Self::new(mode, stems))
    }

    /// The clip as its captions are drawn from it: the same, with the swear words starred when the mode says so. Whatever a
    /// person gave a word as its caption is starred too, as it would be on screen. The clip file itself is never changed.
    pub fn caption_view(&self, clip: &ClipFile) -> ClipFile {
        let mut view = clip.clone();
        if !self.mode.stars() {
            return view;
        }
        for word in &mut view.words {
            if let Some(starred) = caption(word).and_then(|text| star(&self.stems, text)) {
                word.fix = Some(Fix::Text { text: starred });
            }
        }
        // A keyword the style highlights is found by the word as it is shown.
        for keyword in &mut view.captions.keywords {
            if let Some(starred) = star(&self.stems, keyword) {
                *keyword = starred;
            }
        }
        for line in view.hook.texts_mut() {
            if let Some(starred) = star(&self.stems, line) {
                *line = starred;
            }
        }
        // The title a style wrote for the clip (a gaming clip's title box, a second line under a title) is drawn from the recipe, not the hook.
        if let Some(
            super::Title::Bar {
                text: Some(text), ..
            }
            | super::Title::Sub { text, .. },
        ) = view
            .recipe
            .as_mut()
            .and_then(|recipe| recipe.title.as_mut())
        {
            *text = self.shown(text);
        }
        view
    }

    /// `text` as it is shown on screen: its swear words starred when the mode says so.
    pub fn shown(&self, text: &str) -> String {
        Some(text)
            .filter(|_| self.mode.stars())
            .and_then(|text| star(&self.stems, text))
            .unwrap_or_else(|| text.to_string())
    }

    /// The stretches of the sound to cover, in seconds into the clip: the time of each word that was said and is a swear, from its
    /// start to its end. Empty unless the mode covers swears in the sound.
    pub fn covered(&self, clip: &ClipFile) -> Vec<Span> {
        if self.mode.cover().is_none() {
            return Vec::new();
        }
        let timeline = Timeline::new(clip);
        clip.words
            .iter()
            .filter(|word| is_swear(&self.stems, &word.text))
            .filter_map(|word| {
                let (start, end) = (
                    timeline.clip_time(word.start)?,
                    timeline.clip_time(word.end)?,
                );
                (end > start).then_some(Span { start, end })
            })
            .collect()
    }

    /// What the covered sound is made from, for telling whether an export is still current.
    pub fn fingerprint(&self, clip: &ClipFile) -> serde_json::Value {
        serde_json::json!({"cover": self.cover(), "spans": self.covered(clip)})
    }

    pub fn cover(&self) -> Option<Cover> {
        self.mode.cover()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::process::scratch;

    fn english(home: &Path) -> Vec<String> {
        stems(home, "en").unwrap().unwrap()
    }

    #[test]
    fn nothing_is_censored_by_default() {
        assert_eq!(SwearMode::default(), SwearMode::Show);
        assert_eq!(made().captions.swears, SwearMode::Show);
        assert!(!SwearMode::Show.stars() && SwearMode::Show.cover().is_none());
    }

    #[test]
    fn the_modes_are_named_and_read_back() {
        assert_eq!(
            SwearMode::ALL.map(|mode| SwearMode::parse(mode.name()).unwrap()),
            SwearMode::ALL
        );
        assert_eq!(
            Problem::of(&SwearMode::parse("hide").unwrap_err()).code,
            Code::BadInput
        );
        assert_eq!(
            serde_json::to_string(&SwearMode::StarBleep).unwrap(),
            "\"star_bleep\""
        );
        assert_eq!(
            (
                SwearMode::Star.cover(),
                SwearMode::StarMute.cover(),
                SwearMode::StarBleep.cover()
            ),
            (None, Some(Cover::Silence), Some(Cover::Bleep))
        );
    }

    #[test]
    fn swears_keep_their_first_letter_and_the_rest_is_starred() {
        let stems = english(&scratch("swears-stars"));
        assert_eq!(star(&stems, "fucking").as_deref(), Some("f***ing"));
        assert_eq!(star(&stems, "Shit,").as_deref(), Some("S***,"));
        assert_eq!(
            star(&stems, "motherfucker").as_deref(),
            Some("m*********er")
        );
        assert_eq!(star(&stems, "bullshit!").as_deref(), Some("bulls***!"));
        assert_eq!(star(&stems, "hello"), None);
    }

    #[test]
    fn a_language_with_no_list_has_no_swears_and_a_file_in_the_home_folder_replaces_the_built_in_list(
    ) {
        let home = scratch("swears-list");
        assert_eq!(stems(&home, "hi").unwrap(), None);
        std::fs::write(home.join(FILE), r#"{"en": ["Darn"]}"#).unwrap();
        assert_eq!(stems(&home, "en").unwrap(), Some(vec!["darn".to_string()]));
    }

    /// The test clip with its fourth word a swear.
    fn swearing(mode: SwearMode) -> (ClipFile, Censor) {
        let mut clip = made();
        clip.words[4].text = "fucking".into();
        clip.captions.swears = mode;
        // The built-in list: there is no list file where this looks.
        let censor = Censor::new(
            mode,
            english(&std::env::temp_dir().join("clipkit-test-no-settings-here")),
        );
        (clip, censor)
    }

    fn shown(clip: &ClipFile, index: usize) -> Option<String> {
        caption(&clip.words[index]).map(str::to_string)
    }

    #[test]
    fn as_said_leaves_the_captions_and_the_sound_alone() {
        let (clip, censor) = swearing(SwearMode::Show);
        assert_eq!(
            shown(&censor.caption_view(&clip), 4).as_deref(),
            Some("fucking")
        );
        assert!(censor.covered(&clip).is_empty());
    }

    #[test]
    fn starring_changes_the_captions_only() {
        let (clip, censor) = swearing(SwearMode::Star);
        let view = censor.caption_view(&clip);
        assert_eq!(shown(&view, 4).as_deref(), Some("f***ing"));
        assert_eq!(shown(&view, 3), shown(&clip, 3));
        assert_eq!(
            clip.words[4].text, "fucking",
            "the clip file keeps the word as it was said"
        );
        assert!(censor.covered(&clip).is_empty());
        // A title with a swear in it is starred too, and a caption a person wrote.
        let mut written = clip.clone();
        written.hook.lines = vec!["What the fuck".into()];
        written.hook.short = Some("Fuck that".into());
        written.words[4].fix = Some(Fix::Text {
            text: "Fucking".into(),
        });
        let view = censor.caption_view(&written);
        assert_eq!(
            (view.hook.lines[0].as_str(), shown(&view, 4).as_deref()),
            ("What the f***", Some("F***ing"))
        );
        assert_eq!(
            view.hook.short.as_deref(),
            Some("F*** that"),
            "the short title is starred as the lines are"
        );
        // The title a style wrote into the recipe (a gaming clip's title box, a second line under a title) is starred as it is drawn.
        let title = |recipe: serde_json::Value| {
            let mut styled = clip.clone();
            styled.recipe = Some(serde_json::from_value(recipe).unwrap());
            censor.caption_view(&styled).recipe.unwrap().title
        };
        assert_eq!(
            title(
                serde_json::json!({"name": "gaming_seam", "title": {"mode": "bar", "text": "Speed says fuck this game", "emoji": "skull"}})
            ),
            Some(crate::clips::Title::Bar {
                text: Some("Speed says f*** this game".into()),
                emoji: Some("skull".into()),
                highlight: None,
                look: None,
                place: None
            })
        );
        assert_eq!(
            title(
                serde_json::json!({"name": "x", "title": {"mode": "sub", "text": "what the fuck"}})
            ),
            Some(crate::clips::Title::Sub {
                text: "what the f***".into(),
                place: None
            })
        );
        assert_eq!(
            title(serde_json::json!({"name": "x", "title": {"mode": "bar"}})),
            Some(crate::clips::Title::Bar {
                text: None,
                emoji: None,
                highlight: None,
                look: None,
                place: None
            })
        );
        assert_eq!(
            (censor.shown("Fuck that"), censor.shown("clean words")),
            ("F*** that".to_string(), "clean words".to_string())
        );
        // As said: the title is left as it is.
        let (_, said) = swearing(SwearMode::Show);
        assert_eq!(said.shown("Fuck that"), "Fuck that");
    }

    #[test]
    fn muting_and_bleeping_star_the_captions_and_cover_exactly_the_words_time() {
        for mode in [SwearMode::StarMute, SwearMode::StarBleep] {
            let (clip, censor) = swearing(mode);
            assert_eq!(
                shown(&censor.caption_view(&clip), 4).as_deref(),
                Some("f***ing")
            );
            let word = &clip.words[4];
            let timeline = Timeline::new(&clip);
            let covered = censor.covered(&clip);
            assert_eq!(
                covered,
                [Span {
                    start: timeline.clip_time(word.start).unwrap(),
                    end: timeline.clip_time(word.end).unwrap()
                }]
            );
            assert_eq!(censor.cover(), mode.cover());
        }
        // A swear that was cut out of the clip is not in its sound.
        let (mut clip, censor) = swearing(SwearMode::StarMute);
        clip.words[4].start = 13.5;
        clip.words[4].end = 13.9;
        assert!(censor.covered(&clip).is_empty());
    }

    #[test]
    fn what_the_export_is_made_from_follows_the_mode() {
        let (clip, show) = swearing(SwearMode::Show);
        let (_, mute) = swearing(SwearMode::StarMute);
        let (_, bleep) = swearing(SwearMode::StarBleep);
        let prints = [
            show.fingerprint(&clip),
            mute.fingerprint(&clip),
            bleep.fingerprint(&clip),
        ];
        assert!(prints[0] != prints[1] && prints[1] != prints[2] && prints[0] != prints[2]);
    }

    #[test]
    fn a_censor_for_a_clip_reads_the_list_only_when_it_is_needed() {
        let home = scratch("swears-for-clip");
        let (mut clip, _) = swearing(SwearMode::Show);
        // As said needs no list, so a broken list file does not matter.
        std::fs::write(home.join(FILE), "not json").unwrap();
        assert!(Censor::for_clip(&home, &clip).unwrap().stems.is_empty());
        clip.captions.swears = SwearMode::Star;
        assert_eq!(
            Problem::of(&Censor::for_clip(&home, &clip).err().unwrap()).code,
            Code::BadInput
        );
        std::fs::remove_file(home.join(FILE)).unwrap();
        let censor = Censor::for_clip(&home, &clip).unwrap();
        assert_eq!(
            shown(&censor.caption_view(&clip), 4).as_deref(),
            Some("f***ing")
        );
    }
}
