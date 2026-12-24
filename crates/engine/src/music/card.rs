//! The music card of a clip: which song to add in Instagram, a backup, where to start the song, and how loud to set it. Clipkit exports
//! the clip clean (its voice only) when asked, and Instagram's own music picker adds the song, so the card is what a person needs to do that.
//!
//! It is worked out from the clip's music setting (the song of the person's music folder, where in it the clip starts, the bed level) and the
//! clip (its length and the peak line), so it follows every edit: another song from the chat gives another card.

use std::path::Path;

use serde::Serialize;

use super::select::peak_of;
use super::{analysis, Library, Listed, Mood};
use crate::clips::ClipFile;

/// A song to add, with where to start it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    pub title: String,
    pub artist: String,
    /// Where to start it in Instagram's picker, as m:ss.
    pub start: String,
    /// The same in seconds from the start of the song.
    pub start_seconds: f64,
    /// False: the start is where it is in the person's own file, so it is only close when Instagram has another cut of the song.
    pub exact: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Card {
    pub song: Pick,
    /// Another song of the mood, for an account that does not have the first (a business account's library is smaller).
    pub backup: Option<Pick>,
    /// Where in the clip its strongest line is (the song's big moment is put there), as m:ss.
    pub peak: String,
    /// How to start the song, in a sentence: where, and that its big moment lands on the strongest line (or, said plainly, where it lands when
    /// it cannot).
    pub start_line: String,
    /// How loud to set the music in Instagram, in percent; the clip's own audio stays at 100.
    pub volume: u32,
    /// The card as plain text, for the Copy button and the text file in the export folder.
    pub text: String,
}

pub use crate::clock::clock;

/// Instagram's music volume (percent, in steps of 5) that sits about as far under the voice as `bed_db` does. The voice stays at 100%, and
/// the slider is taken to be linear in amplitude; this is a rough guide, and the person's ears have the last word.
pub fn volume_percent(bed_db: f64) -> u32 {
    let percent = 100.0 * 10f64.powf(bed_db / 20.0);
    ((percent / 5.0).round() as u32 * 5).clamp(5, 100)
}

fn pick(song: &Listed, start: f64) -> Pick {
    Pick {
        title: song.track.title.clone(),
        artist: song.track.artist.clone().unwrap_or_default(),
        start: clock(start),
        start_seconds: start,
        exact: false,
    }
}

/// The card of `clip`; `None` when it has no music, or its music is not a song of the person's music folder.
pub fn for_clip(home: &Path, clip: &ClipFile) -> Option<Card> {
    let music = clip.music.as_ref()?;
    let library = Library::open(home).ok()?;
    let song = library
        .mine()
        .find(|listed| listed.track.id == music.track)?;
    let mood = music
        .mood
        .or_else(|| song.track.moods.first().copied())
        .unwrap_or(Mood::Inspiring);
    // The video starts with the lead when the clip opens with its best moment, so the song starts that much earlier than the clip's first moment and the
    // strongest line is that much later in the video (it is the line in the clip, not the copy of it in the lead).
    let lead = clip.lead_seconds();
    let (peak_seconds, seconds) = (peak_of(clip) * clip.seconds() + lead, clip.seconds());
    let drop = analysis(home, &song.path).ok().and_then(|found| found.drop);
    let song_pick = pick(song, (music.offset - lead).max(0.0));
    let backup = super::select::backup_for(&library, song, mood, &clip.id).map(|other| {
        let found = analysis(home, &other.path).ok();
        let start = found.map_or(0.0, |found| {
            super::select::offset_for(&found, seconds, peak_of(clip))
        });
        pick(other, (start - lead).max(0.0))
    });
    let peak = clock(peak_seconds);
    let volume = volume_percent(music.level);
    let start_line = start_line(&song_pick, drop, peak_seconds);
    let text = text(&song_pick, backup.as_ref(), &start_line, volume);
    Some(Card {
        song: song_pick,
        backup,
        peak,
        start_line,
        volume,
        text,
    })
}

fn name(pick: &Pick) -> String {
    if pick.artist.is_empty() {
        pick.title.clone()
    } else {
        format!("{} - {}", pick.title, pick.artist)
    }
}

fn start_line(song_pick: &Pick, drop: Option<f64>, peak: f64) -> String {
    let (about, start) = (
        if song_pick.exact { "" } else { "about " },
        &song_pick.start,
    );
    // Where in the clip the song's big moment plays when it is started there. Within a second of the peak is "on" it; a song cannot start
    // before its start (or so late that it ends before the clip), so its big moment can be too early or too late, which is said plainly.
    let lands = drop.map(|drop| drop - song_pick.start_seconds);
    match lands {
        None => format!("Start the song at {about}{start}."),
        Some(lands) if (lands - peak).abs() <= 1.0 => format!(
            "Start the song at {about}{start}, so its big moment lands on your strongest line ({} into the clip).",
            clock(peak)
        ),
        Some(lands) => format!(
            "Start the song at {about}{start}. Its big moment then lands at {} into the clip, {} your strongest line ({}).",
            clock(lands),
            if lands < peak { "before" } else { "after" },
            clock(peak)
        ),
    }
}

fn text(song_pick: &Pick, backup: Option<&Pick>, start_line: &str, volume: u32) -> String {
    let mut lines = vec![format!("Song: {}", name(song_pick))];
    if let Some(backup) = backup {
        lines.push(format!(
            "Backup: {} (start at {})",
            name(backup),
            backup.start
        ));
    }
    lines.push(start_line.to_string());
    lines.push(format!(
        "Music volume: about {volume}%. Keep the original audio at 100%."
    ));
    lines.join("\n")
}

#[cfg(all(test, feature = "private-music"))]
mod tests {
    use super::*;
    use crate::clips::Music;
    use crate::music::testing::own_songs;
    use crate::process::scratch;

    fn clip_with(song: &str, peak: f32, level: f64, offset: f64) -> ClipFile {
        let mut clip = crate::clips::tests::made();
        clip.scorecard.as_mut().unwrap().peak_at = Some(peak);
        let mut music = Music::new(song);
        music.mood = Some(Mood::Hype);
        music.level = level;
        music.offset = offset;
        clip.set_music(music).unwrap();
        clip
    }

    #[test]
    fn the_volume_in_instagram_follows_the_beds_level_in_steps_of_five() {
        assert_eq!(volume_percent(0.0), 100);
        assert_eq!(volume_percent(-6.0), 50);
        assert_eq!(volume_percent(-7.0), 45);
        assert_eq!(volume_percent(-9.0), 35);
        assert_eq!(volume_percent(-10.0), 30);
        assert_eq!(volume_percent(-11.0), 30);
        assert_eq!(volume_percent(-40.0), 5);
        assert_eq!(volume_percent(3.0), 100);
    }

    #[test]
    fn a_big_moment_that_cannot_reach_the_strongest_line_is_said_plainly() {
        let pick = |start: f64| Pick {
            title: "T".into(),
            artist: "A".into(),
            start: clock(start),
            start_seconds: start,
            exact: true,
        };
        // No drop: just the start.
        assert_eq!(
            start_line(&pick(3.0), None, 10.0),
            "Start the song at 0:03."
        );
        // The drop at 5 s cannot be later than the song's start: it plays at 5 s of a clip whose strongest line is at 34 s.
        let early = start_line(&pick(0.0), Some(5.0), 34.0);
        assert!(early.contains("Start the song at 0:00. Its big moment then lands at 0:05 into the clip, before your strongest line (0:34)."), "{early}");
        // Placed on the line (within a second), it is said to land on it.
        let on = start_line(&pick(0.0), Some(5.0), 5.4);
        assert!(on.contains("so its big moment lands on your strongest line (0:05 into the clip)"));
        // A drop that would come after the line (the song ends too soon to start earlier).
        let late = start_line(&pick(20.0), Some(40.0), 10.0);
        assert!(
            late.contains("lands at 0:20 into the clip, after your strongest line (0:10)."),
            "{late}"
        );
        // A start that is only close to where Instagram has it is "about".
        let mut near = pick(65.0);
        near.exact = false;
        assert!(start_line(&near, None, 1.0).contains("at about 1:05"));
    }

    #[test]
    fn the_card_names_the_folders_song_a_backup_the_start_and_the_volume_in_plain_words() {
        let home = scratch("card-home");
        own_songs(
            &home,
            "card-folder",
            &[
                ("one", "First Song", Some("Ann"), "hype"),
                ("two", "Second Song", Some("Ann"), "hype"),
                ("three", "Third Song", Some("Bo"), "hype"),
                ("slow", "Slow One", None, "chill"),
            ],
        );
        let card = for_clip(&home, &clip_with("one", 0.5, -7.0, 12.0)).unwrap();
        assert_eq!(
            (
                card.song.title.as_str(),
                card.song.artist.as_str(),
                card.song.start.as_str()
            ),
            ("First Song", "Ann", "0:12")
        );
        // The backup is another song of the mood by another artist.
        assert_eq!(card.backup.as_ref().unwrap().title, "Third Song");
        assert_eq!(card.volume, 45);
        assert!(card
            .text
            .starts_with("Song: First Song - Ann\nBackup: Third Song - Bo (start at "));
        assert!(card
            .text
            .ends_with("Music volume: about 45%. Keep the original audio at 100%."));
        assert_eq!(card.text.lines().count(), 4);
        // A song with no artist is named by its title; a folder with no other song for it has no backup.
        let alone = for_clip(&home, &clip_with("slow", 0.3, -6.0, 0.0)).unwrap();
        assert!(alone.text.starts_with("Song: Slow One\n"));
        // Nothing else is chill, so the backup comes from the nearest moods, and then any song.
        assert!(["First Song", "Second Song", "Third Song"]
            .contains(&alone.backup.as_ref().unwrap().title.as_str()));
    }

    #[test]
    fn a_clip_that_opens_with_its_best_moment_starts_its_song_that_much_earlier_and_has_its_strongest_line_that_much_later(
    ) {
        let home = scratch("card-lead-home");
        own_songs(
            &home,
            "card-lead",
            &[
                ("one", "First Song", Some("Ann"), "hype"),
                ("two", "Second Song", Some("Bo"), "hype"),
            ],
        );
        let mut clip = clip_with("one", 0.5, -7.0, 12.0);
        clip.kept = vec![crate::clips::Span {
            start: 10.0,
            end: 30.0,
        }];
        clip.cuts.clear();
        clip.parts[0].start = 10.0;
        let plain = for_clip(&home, &clip).unwrap();
        assert_eq!(
            (plain.song.start.as_str(), plain.peak.as_str()),
            ("0:12", "0:10")
        );
        clip.recipe = Some(
            serde_json::from_value(serde_json::json!({"name": "x", "best_first": true})).unwrap(),
        );
        clip.best_moment = Some(crate::clips::BestMoment {
            start: 20.0,
            end: 26.0,
            by: crate::clips::MomentBy::Manual,
        });
        let leading = for_clip(&home, &clip).unwrap();
        // The video starts 6 s before the clip: the song starts at 6 s and the strongest line (10 s into the clip) is at 16 s of the video.
        assert_eq!(
            (
                leading.song.start.as_str(),
                leading.song.start_seconds,
                leading.peak.as_str()
            ),
            ("0:06", 6.0, "0:16")
        );
        // A song that is to start less than the lead into the song starts at its beginning.
        clip.music.as_mut().unwrap().offset = 1.0;
        assert_eq!(for_clip(&home, &clip).unwrap().song.start_seconds, 0.0);
        // Without the switch the card is what it was.
        clip.recipe.as_mut().unwrap().best_first = false;
        clip.music.as_mut().unwrap().offset = 12.0;
        assert_eq!(for_clip(&home, &clip).unwrap(), plain);
    }

    #[test]
    fn a_clip_with_no_music_or_music_that_is_not_a_song_of_the_folder_has_no_card() {
        let home = scratch("card-none-home");
        own_songs(&home, "card-none", &[("one", "First Song", None, "hype")]);
        let mut clip = crate::clips::tests::made();
        assert!(for_clip(&home, &clip).is_none());
        clip.set_music(Music::new("/some/song.m4a")).unwrap();
        assert!(for_clip(&home, &clip).is_none());
        // With no music folder there is no song to name.
        assert!(for_clip(&scratch("card-nohome"), &clip_with("one", 0.3, -6.0, 0.0)).is_none());
        assert_eq!(clock(61.4), "1:01");
    }
}
