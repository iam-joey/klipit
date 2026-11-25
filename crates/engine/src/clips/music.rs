//! The music bed of a clip: one track under the voice, off until someone sets it.
//!
//! The clip file only says which track and how it sits (see [`Music`]); the music module makes the sound of it at
//! export. Setting, changing and clearing it are one recorded edit each, so they undo like every other edit.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::ClipFile;
use crate::music::Mood;
use crate::problem::{Code, Problem};

/// Where the bed sits against the voice while the voice speaks, in dB: clearly under it (the study's median bed).
pub const LEVEL: f64 = -6.0;
/// How far the bed rests above its speech level in the short pauses between phrases, in dB (the study's swell).
pub const DUCK: f64 = 3.0;
/// How much further the bed rises in a stretch with no voice for over half a second, in dB.
pub const SWELL: f64 = 2.0;
pub const FADE_IN_MS: u32 = 300;
pub const FADE_OUT_MS: u32 = 1200;
/// The range each setting may take.
pub const LEVELS: std::ops::RangeInclusive<f64> = -40.0..=6.0;
pub const DUCKS: std::ops::RangeInclusive<f64> = 0.0..=18.0;
pub const SWELLS: std::ops::RangeInclusive<f64> = 0.0..=12.0;
pub const FADES_MS: std::ops::RangeInclusive<u32> = 0..=10_000;

fn level() -> f64 {
    LEVEL
}
fn duck() -> f64 {
    DUCK
}
fn swell() -> f64 {
    SWELL
}
fn fade_in() -> u32 {
    FADE_IN_MS
}
fn fade_out() -> u32 {
    FADE_OUT_MS
}
fn yes() -> bool {
    true
}

/// A track under the clip's voice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Music {
    /// A track of the music library by its id, or the full path of any sound file the person picked.
    pub track: String,
    /// Where in the track the clip's first moment plays, in seconds.
    #[serde(default)]
    pub offset: f64,
    /// How loud the bed is against the voice while the voice speaks, in dB: -6 is clearly under it, 0 as loud.
    #[serde(default = "level")]
    pub level: f64,
    /// The ducking: how far the voice pulls the bed down from where it rests when nobody speaks, in dB.
    #[serde(default = "duck")]
    pub duck: f64,
    /// How much more the bed rises when the voice has stopped for over half a second (the ending, a long pause), in dB.
    #[serde(default = "swell")]
    pub swell: f64,
    #[serde(default = "fade_in")]
    pub fade_in_ms: u32,
    #[serde(default = "fade_out")]
    pub fade_out_ms: u32,
    /// A track shorter than the clip starts over (with a short crossfade); otherwise the bed ends with the track.
    #[serde(default = "yes", rename = "loop")]
    pub looped: bool,
    /// The mood the track was chosen for, so that asking for another song stays in it. `None` when the person picked the track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mood: Option<Mood>,
    /// The id of the song (`music::songs`) the clip's card tells the person to add in Instagram, when it is not the track itself: the
    /// track is then a stand-in that lets the preview play something of the same mood. `None`: the track is the song.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub song: Option<String>,
}

impl Music {
    pub fn new(track: impl Into<String>) -> Self {
        Self {
            track: track.into(),
            offset: 0.0,
            level: LEVEL,
            duck: DUCK,
            swell: SWELL,
            fade_in_ms: FADE_IN_MS,
            fade_out_ms: FADE_OUT_MS,
            looped: true,
            mood: None,
            song: None,
        }
    }

    /// The id of the song the clip's card names: the song set, else the track (a song of the catalog whose audio is the track).
    pub fn song_id(&self) -> &str {
        self.song.as_deref().unwrap_or(&self.track)
    }

    /// What a run of clips has used of the music so far (the track and the song), so that the next clip is given another.
    pub fn used(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(self.track.clone()).chain(self.song.clone())
    }

    /// What is wrong with the settings, if anything.
    pub fn fault(&self) -> Option<String> {
        if self.track.trim().is_empty() {
            return Some("the music has no track".into());
        }
        let range = |name: &str, value: f64, range: &std::ops::RangeInclusive<f64>| {
            (!value.is_finite() || !range.contains(&value)).then(|| {
                format!(
                    "the music {name} must be from {} to {} dB",
                    range.start(),
                    range.end()
                )
            })
        };
        if !self.offset.is_finite() || self.offset < 0.0 {
            return Some("the music offset must be zero or more seconds".into());
        }
        range("level", self.level, &LEVELS)
            .or_else(|| range("duck", self.duck, &DUCKS))
            .or_else(|| range("swell", self.swell, &SWELLS))
            .or_else(|| {
                (!FADES_MS.contains(&self.fade_in_ms) || !FADES_MS.contains(&self.fade_out_ms))
                    .then(|| "the music fades must be from 0 to 10000 ms".into())
            })
    }
}

impl ClipFile {
    /// Puts `music` under the clip (replacing what was there), as one edit that can be undone.
    pub fn set_music(&mut self, music: Music) -> Result<()> {
        if let Some(reason) = music.fault() {
            return Err(Problem::new(Code::BadInput, format!("{reason}.")).into());
        }
        if self.music.as_ref() == Some(&music) {
            return Ok(());
        }
        self.edit(vec![("/music".into(), Some(json!(music)))])
    }

    /// Takes the music away. Says whether there was any.
    pub fn clear_music(&mut self) -> Result<bool> {
        if self.music.is_none() {
            return Ok(false);
        }
        self.edit(vec![("/music".into(), None)])?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::super::{load, save};
    use super::*;
    use crate::process::scratch;

    #[test]
    fn a_clip_has_no_music_until_it_is_set_and_the_file_says_nothing_about_it() {
        let clip = made();
        assert!(clip.music.is_none());
        assert!(!serde_json::to_string(&clip).unwrap().contains("music"));
    }

    #[test]
    fn music_is_set_changed_and_cleared_as_edits_that_undo() {
        let folder = scratch("music-undo");
        let (path, mut clip) = (folder.join("clip.json"), made());
        save(&path, &clip).unwrap();
        let before = std::fs::read_to_string(&path).unwrap();

        clip.set_music(Music::new("slow-bed")).unwrap();
        let mut louder = Music::new("slow-bed");
        louder.level = 0.0;
        louder.offset = 12.5;
        clip.set_music(louder.clone()).unwrap();
        assert_eq!(clip.music, Some(louder));
        // The same again is no edit.
        clip.set_music(clip.music.clone().unwrap()).unwrap();
        assert_eq!(clip.steps.len(), 2);
        // It is saved and read back.
        save(&path, &clip).unwrap();
        assert_eq!(load(&path).unwrap().music, clip.music);

        assert!(clip.clear_music().unwrap() && !clip.clear_music().unwrap());
        assert!(clip.music.is_none());
        for _ in 0..3 {
            clip.undo().unwrap();
        }
        assert!(clip.undo().unwrap().is_none());
        save(&path, &clip).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn settings_out_of_range_are_refused_and_nothing_changes() {
        let mut clip = made();
        for bad in [
            |music: &mut Music| music.level = 12.0,
            |music: &mut Music| music.level = f64::NAN,
            |music: &mut Music| music.duck = -1.0,
            |music: &mut Music| music.swell = 30.0,
            |music: &mut Music| music.offset = -2.0,
            |music: &mut Music| music.fade_out_ms = 60_000,
            |music: &mut Music| music.track = " ".into(),
        ] {
            let mut music = Music::new("slow-bed");
            bad(&mut music);
            assert!(clip.set_music(music).is_err());
        }
        assert!(clip.music.is_none() && clip.steps.is_empty());
    }

    #[test]
    fn a_clip_file_that_leaves_settings_out_gets_the_defaults() {
        let music: Music = serde_json::from_str(r#"{"track": "x"}"#).unwrap();
        assert_eq!(music, Music::new("x"));
        assert_eq!((music.level, music.duck, music.looped), (-6.0, 3.0, true));
    }
}
