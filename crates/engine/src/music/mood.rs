//! The moods a clip's music is chosen by: a small fixed set the picker tags each clip with and each track of the library is tagged
//! with. The set and the levels come from the reel study (its report: `report/music-moods.md`): love and sadness
//! use different music from the rest, and the bed sits lower under serious and emotional lines.

use serde::{Deserialize, Serialize};

/// What a clip feels like, which is what its music should fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mood {
    /// Angry, shocked, a call to action, discipline and money: drift phonk, Brazilian funk, hard hip-hop.
    Hype,
    /// Motivation and success, a rising point: uplifting pop, dance and hip-hop, cinematic builds. The study's default.
    Inspiring,
    /// Love, loss, a personal confession: soft piano, slow R&B, slowed ballads.
    Emotional,
    /// Politics, health, history, a hard story: strings, drones, a slow low pulse.
    Serious,
    /// A calm explanation or reflection: lo-fi, boom-bap, ambient.
    Chill,
    /// A joke, banter, a fail: light, bouncy, playful.
    Funny,
}

impl Mood {
    pub const ALL: [Mood; 6] = [
        Mood::Hype,
        Mood::Inspiring,
        Mood::Emotional,
        Mood::Serious,
        Mood::Chill,
        Mood::Funny,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Mood::Hype => "hype",
            Mood::Inspiring => "inspiring",
            Mood::Emotional => "emotional",
            Mood::Serious => "serious",
            Mood::Chill => "chill",
            Mood::Funny => "funny",
        }
    }

    pub fn parse(word: &str) -> Option<Mood> {
        let word = word.trim().to_lowercase();
        Mood::ALL.into_iter().find(|mood| mood.name() == word)
    }

    /// How loud the bed sits against the voice while it speaks, in dB: the usual -6 for hype and funny, lower under a line that must
    /// be heard and felt (the study's beds sit at about -10 under serious topics and -7 to -8 under calm and emotional ones).
    pub fn level(self) -> f64 {
        match self {
            Mood::Hype | Mood::Funny => -6.0,
            Mood::Inspiring => -7.0,
            Mood::Chill => -9.0,
            Mood::Emotional => -10.0,
            Mood::Serious => -11.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mood_reads_by_name_and_hype_is_the_loudest_bed_and_serious_the_quietest() {
        for mood in Mood::ALL {
            assert_eq!(Mood::parse(mood.name()), Some(mood));
            assert_eq!(
                serde_json::to_string(&mood).unwrap(),
                format!("\"{}\"", mood.name())
            );
        }
        assert_eq!(Mood::parse(" Hype "), Some(Mood::Hype));
        assert_eq!(Mood::parse("sad"), None);
        assert!(Mood::ALL
            .iter()
            .all(|mood| Mood::Hype.level() >= mood.level()));
        assert!(Mood::ALL
            .iter()
            .all(|mood| Mood::Serious.level() <= mood.level()));
        assert_eq!(Mood::Hype.level(), -6.0);
    }
}
