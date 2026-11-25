//! The music card of a clip: which song to add in Instagram, a backup, where to start the song, and how loud to set it. Clipkit exports
//! the clip clean (its voice only) and Instagram's own music picker adds the licensed song, so the card is what a person needs to do that.
//!
//! It is worked out from the clip's music setting (the song, the mood, the bed level) and the clip (its length and the peak line), so it
//! follows every edit: another song from the chat gives another card.

use serde::Serialize;

use super::select::{peak_of, start_in};
use super::songs::{self, Song};
use super::Mood;
use crate::clips::ClipFile;

/// A song to add, with where to start it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    pub title: String,
    pub artist: String,
    /// Whether it is the slowed version (Instagram lists those as separate songs).
    pub slowed: bool,
    /// Where to start it in Instagram's picker, as m:ss.
    pub start: String,
    /// The same in seconds from the start of the song.
    pub start_seconds: f64,
    /// False when the start is only close: it was measured on another cut of the song than the one Instagram has.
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

/// `m:ss`, to the nearest second.
pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// Instagram's music volume (percent, in steps of 5) that sits about as far under the voice as `bed_db` does. The voice stays at 100%, and
/// the slider is taken to be linear in amplitude; this is a rough guide, and the person's ears have the last word.
pub fn volume_percent(bed_db: f64) -> u32 {
    let percent = 100.0 * 10f64.powf(bed_db / 20.0);
    ((percent / 5.0).round() as u32 * 5).clamp(5, 100)
}

fn pick(song: &Song, clip: &ClipFile) -> Pick {
    let start = start_in(song.drop, song.length, clip.seconds(), peak_of(clip));
    Pick {
        title: song.title.clone(),
        artist: song.artist.clone(),
        slowed: song.version == "slowed",
        start: clock(start),
        start_seconds: start,
        exact: song.exact,
    }
}

/// The card of `clip`; `None` when it has no music, or its music is not one of the catalog's songs (a sound file the person picked).
pub fn for_clip(clip: &ClipFile) -> Option<Card> {
    let music = clip.music.as_ref()?;
    let song = songs::find(music.song_id())?;
    let mood = music
        .mood
        .or_else(|| song.moods.first().copied())
        .unwrap_or(Mood::Inspiring);
    let (song_pick, backup) = (
        pick(song, clip),
        songs::backup(song, mood).map(|other| pick(other, clip)),
    );
    let peak_seconds = peak_of(clip) * clip.seconds();
    let peak = clock(peak_seconds);
    let volume = volume_percent(music.level);
    let start_line = start_line(&song_pick, song, peak_seconds);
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
    format!(
        "{} - {}{}",
        pick.title,
        pick.artist,
        if pick.slowed && !pick.title.to_lowercase().contains("slow") {
            " (slowed version)"
        } else {
            ""
        }
    )
}

fn start_line(song_pick: &Pick, song: &Song, peak: f64) -> String {
    let (about, start) = (if song_pick.exact { "" } else { "about " }, &song_pick.start);
    // Where in the clip the song's big moment plays when it is started there. Within a second of the peak is "on" it; a song cannot start
    // before its start (or so late that it ends before the clip), so its big moment can be too early or too late, which is said plainly.
    let lands = song.drop.map(|drop| drop - song_pick.start_seconds);
    match lands {
        None => format!("Start the song at {start}."),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::Music;

    fn clip_with(song: &str, peak: f32, level: f64) -> ClipFile {
        let mut clip = crate::clips::tests::made();
        clip.scorecard.as_mut().unwrap().peak_at = Some(peak);
        let mut music = Music::new("a-bed-that-is-not-the-song");
        music.song = Some(song.into());
        music.mood = Some(Mood::Hype);
        music.level = level;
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
    fn the_start_puts_the_songs_drop_on_the_peak_line_and_is_never_before_the_song() {
        let song = songs::find("locrian-dominant-aloboi").unwrap();
        let drop = song.drop.unwrap();
        let seconds = clip_with(&song.id, 0.5, -6.0).seconds();
        let card = for_clip(&clip_with(&song.id, 0.9, -6.0)).unwrap();
        assert!((card.song.start_seconds - (drop - 0.9 * seconds)).abs() < 1e-4);
        // A song whose drop comes earlier than the peak could be reached (it cannot start before its start): it starts at its start.
        let early = songs::find("sao-paulo-weeknd-anitta").unwrap();
        assert!(early.drop.unwrap() < 0.9 * seconds);
        assert_eq!(for_clip(&clip_with(&early.id, 0.9, -6.0)).unwrap().song.start_seconds, 0.0);
    }

    #[test]
    fn a_big_moment_that_cannot_reach_the_strongest_line_is_said_plainly() {
        let mut song = songs::find("locrian-dominant-aloboi").unwrap().clone();
        let pick = |song: &Song, start: f64| Pick { title: song.title.clone(), artist: song.artist.clone(), slowed: true, start: clock(start), start_seconds: start, exact: true };
        // The drop at 5 s cannot be later than the song's start: it plays at 5 s of a clip whose strongest line is at 34 s.
        song.drop = Some(5.0);
        let early = start_line(&pick(&song, 0.0), &song, 34.0);
        assert!(early.contains("Start the song at 0:00. Its big moment then lands at 0:05 into the clip, before your strongest line (0:34)."), "{early}");
        // Placed on the line (within a second), it is said to land on it.
        let on = start_line(&pick(&song, 0.0), &song, 5.4);
        assert!(on.contains("so its big moment lands on your strongest line (0:05 into the clip)"));
        // A drop that would come after the line (the song ends too soon to start earlier).
        song.drop = Some(40.0);
        let late = start_line(&pick(&song, 20.0), &song, 10.0);
        assert!(late.contains("lands at 0:20 into the clip, after your strongest line (0:10)."), "{late}");
    }

    #[test]
    fn the_card_names_the_song_a_backup_the_start_and_the_volume_in_plain_words() {
        let card = for_clip(&clip_with("locrian-dominant-aloboi", 0.5, -7.0)).unwrap();
        assert_eq!(card.song.title, "Locrian Dominant (Slowed)");
        assert!(card.song.slowed);
        let backup = card.backup.as_ref().unwrap();
        assert!(backup.artist != card.song.artist);
        assert_eq!(card.volume, 45);
        assert!(card.text.starts_with("Song: Locrian Dominant (Slowed) - Aloboi\nBackup: "));
        assert!(card.text.contains("Start the song at "));
        assert!(card.text.ends_with("Music volume: about 45%. Keep the original audio at 100%."));
        assert_eq!(card.text.lines().count(), 4);
        // A song that stays level has no big moment to place: just the start. A start measured on another cut is only "about".
        let level = for_clip(&clip_with("akuran-180db-super-slowed", 0.3, -6.0)).unwrap();
        assert!(level.text.contains("Start the song at 0:00.") && !level.text.contains("big moment"));
        let near = for_clip(&clip_with("bloody-brazil-slowed", 0.3, -6.0)).unwrap();
        assert!(!near.song.exact && near.text.contains("at about "));
    }

    #[test]
    fn a_clip_with_no_music_or_a_sound_file_of_the_persons_own_has_no_card() {
        let mut clip = crate::clips::tests::made();
        assert!(for_clip(&clip).is_none());
        clip.set_music(Music::new("/some/song.m4a")).unwrap();
        assert!(for_clip(&clip).is_none());
        assert_eq!(clock(61.4), "1:01");
    }
}
