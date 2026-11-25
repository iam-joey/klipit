//! Choosing a clip's music by its mood: which song (one of the mood's songs of the catalog, varied across the clips of a run) the
//! card tells the person to add in Instagram, which track the preview plays (the song's own audio where this Mac has it, else a
//! shipped bed of the mood), where in it the clip starts (so that the drop plays at the clip's peak line) and how loud the bed sits.

use std::path::Path;

use super::beats::LISTEN_SECONDS;
use super::songs::{self, Song};
use super::{analysis, Analysis, Library, Listed, Mood};
use crate::clips::{ClipFile, Music};

/// Where in a clip the peak is taken to be when picking found none: the study's reels peak about 30% in.
const USUAL_PEAK: f64 = 0.3;

/// How far into the clip its peak (strongest line) is, from 0 to 1: what picking said, else the study's usual.
pub fn peak_of(clip: &ClipFile) -> f64 {
    clip.scorecard
        .as_ref()
        .and_then(|card| card.peak_at)
        .map_or(USUAL_PEAK, f64::from)
}

/// The mood a clip's music is chosen for: what picking said, else the study's default.
pub fn mood_of(clip: &ClipFile) -> Mood {
    clip.scorecard
        .as_ref()
        .and_then(|card| card.mood)
        .unwrap_or(Mood::Inspiring)
}

/// A track that fits `mood`, other than those in `avoid` (the tracks the run has used already) while there are others; `seed` (the clip's
/// id) makes the choice stable for a clip and different between clips. `None` when no track fits.
pub fn choose<'a>(
    library: &'a Library,
    mood: Mood,
    seed: &str,
    avoid: &[String],
) -> Option<&'a Listed> {
    let fitting = library
        .tracks
        .iter()
        .filter(|listed| listed.track.moods.contains(&mood))
        .collect();
    pick_unused(fitting, |listed| avoid.contains(&listed.track.id), seed)
}

/// One of `fitting` that is not `used` while there is another; `seed` (the clip's id) makes the choice stable for a clip and different
/// between clips.
pub(super) fn pick_unused<T: Copy>(fitting: Vec<T>, used: impl Fn(&T) -> bool, seed: &str) -> Option<T> {
    let fresh: Vec<T> = fitting.iter().copied().filter(|item| !used(item)).collect();
    let group = if fresh.is_empty() { fitting } else { fresh };
    let hash = seed.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    group.get(hash as usize % group.len().max(1)).copied()
}

/// Where in a track the clip starts so that the track's `drop` plays `peak` of the way through a clip `clip_seconds` long; the start of the
/// track when it has no drop or the drop comes before the peak could (the music cannot start before its start), and, for a track whose
/// length is known (`track_seconds`), never so late that the track ends before the clip does.
pub fn start_in(drop: Option<f64>, track_seconds: Option<f64>, clip_seconds: f64, peak: f64) -> f64 {
    let Some(drop) = drop else { return 0.0 };
    let latest = track_seconds.map_or(f64::INFINITY, |seconds| (seconds - clip_seconds).max(0.0));
    (drop - peak * clip_seconds).clamp(0.0, latest)
}

/// [`start_in`] for a track that was listened to: only the first LISTEN_SECONDS of a longer one are, which says nothing of its length.
pub fn offset_for(found: &Analysis, clip_seconds: f64, peak: f64) -> f64 {
    let length = (found.seconds < LISTEN_SECONDS).then_some(found.seconds);
    start_in(found.drop, length, clip_seconds, peak)
}

/// The bed for `clip`: a song of `mood` (not one of `avoid` while another fits), with something to play it by.
/// `None` when the catalog has no song for the mood.
pub fn bed_for(
    home: &Path,
    library: &Library,
    clip: &ClipFile,
    mood: Mood,
    avoid: &[String],
) -> Option<Music> {
    let song = songs::choose(mood, &clip.id, avoid)?;
    bed_with_song(home, library, clip, song, mood, avoid)
}

/// The bed for `clip` with `song`: the song's own audio when this Mac has it (a library track with its id), started where its drop
/// meets the clip's peak; otherwise a shipped bed of the mood, started by its own drop. At the mood's level either way.
pub fn bed_with_song(
    home: &Path,
    library: &Library,
    clip: &ClipFile,
    song: &Song,
    mood: Mood,
    avoid: &[String],
) -> Option<Music> {
    let (peak, seconds) = (peak_of(clip), clip.seconds());
    let mut music = match library.find(&song.id) {
        Some(_) => {
            let mut music = Music::new(song.id.clone());
            music.offset = start_in(song.drop, song.length, seconds, peak);
            music
        }
        None => {
            let shipped = Library {
                tracks: library.shippable().cloned().collect(),
            };
            let listed = choose(&shipped, mood, &clip.id, avoid)?;
            let mut music = Music::new(listed.track.id.clone());
            if let Ok(found) = analysis(home, &listed.path) {
                music.offset = offset_for(&found, seconds, peak);
            }
            music.song = Some(song.id.clone());
            music
        }
    };
    music.mood = Some(mood);
    music.level = mood.level();
    Some(music)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::library::PRIVATE_TEST;
    use crate::music::Track;
    use std::path::PathBuf;

    fn track(id: &str, moods: &[Mood], licence: &str) -> Listed {
        Listed {
            track: Track {
                id: id.into(),
                title: id.into(),
                family: "hip-hop".into(),
                moods: moods.to_vec(),
                bpm: None,
                licence: licence.into(),
                source: "test".into(),
                file: format!("{id}.m4a"),
            },
            path: PathBuf::from(format!("{id}.m4a")),
        }
    }

    fn library() -> Library {
        Library {
            tracks: vec![
                track("a", &[Mood::Hype], "CC0 1.0"),
                track("b", &[Mood::Hype, Mood::Funny], "CC0 1.0"),
                track("c", &[Mood::Emotional], "CC0 1.0"),
                track("song-1", &[Mood::Hype], PRIVATE_TEST),
                track("song-2", &[Mood::Hype], PRIVATE_TEST),
            ],
        }
    }

    #[test]
    fn a_track_fits_the_mood_and_a_run_uses_each_before_repeating() {
        let library = library();
        assert_eq!(
            choose(&library, Mood::Emotional, "x", &[])
                .unwrap()
                .track
                .id,
            "c"
        );
        assert!(choose(&library, Mood::Serious, "x", &[]).is_none());
        let mut used: Vec<String> = Vec::new();
        for clip in ["clip-1", "clip-2"] {
            let listed = choose(&library, Mood::Hype, clip, &used).unwrap();
            assert!(!used.contains(&listed.track.id));
            used.push(listed.track.id.clone());
        }
        // Once every track of the mood is used they come round again.
        for clip in ["clip-3", "clip-4"] {
            let listed = choose(&library, Mood::Hype, clip, &used).unwrap();
            assert!(listed.track.moods.contains(&Mood::Hype));
            used.push(listed.track.id.clone());
        }
        // The same clip gets the same track again.
        assert_eq!(
            choose(&library, Mood::Hype, "clip-1", &[]),
            choose(&library, Mood::Hype, "clip-1", &[])
        );
    }

    #[test]
    fn a_song_without_audio_here_is_played_by_a_shipped_bed_and_one_with_audio_by_itself_at_its_start() {
        let home = std::path::Path::new("/no/such/home");
        let song = songs::find("locrian-dominant-aloboi").unwrap();
        let mut clip = crate::clips::tests::made();
        clip.scorecard.as_mut().unwrap().peak_at = Some(0.5);
        let (peak, seconds) = (peak_of(&clip), clip.seconds());
        // The song's audio is in the library: it plays it, started so that its drop lands on the peak.
        let mut with_audio = library();
        with_audio.tracks.push(track(&song.id, &[Mood::Hype], PRIVATE_TEST));
        let music = bed_with_song(home, &with_audio, &clip, song, Mood::Hype, &[]).unwrap();
        assert_eq!((music.track.as_str(), music.song.as_deref()), (song.id.as_str(), None));
        assert_eq!(music.offset, start_in(song.drop, song.length, seconds, peak));
        // Without it, a shipped bed of the mood stands in and the song stays named; a private track is never the stand-in.
        let music = bed_with_song(home, &library(), &clip, song, Mood::Hype, &[]).unwrap();
        assert!(["a", "b"].contains(&music.track.as_str()));
        assert_eq!(music.song.as_deref(), Some(song.id.as_str()));
        assert_eq!((music.mood, music.level), (Some(Mood::Hype), -6.0));
        // No bed for the mood: no music (the preview has nothing to play).
        assert!(bed_with_song(home, &library(), &clip, song, Mood::Serious, &[]).is_none());
    }

    #[test]
    fn the_start_puts_the_drop_at_the_peak_without_starting_before_the_track_or_running_past_its_end(
    ) {
        let found = |drop, seconds| Analysis {
            bpm: 120.0,
            beats: vec![],
            seconds,
            drop,
        };
        // A 40 s clip that peaks 30% in (12 s): the drop at 40 s plays at 12 s, so the clip starts 28 s in.
        assert_eq!(offset_for(&found(Some(40.0), 100.0), 40.0, 0.3), 28.0);
        // A drop earlier than the peak cannot be put there: the track starts at its start.
        assert_eq!(offset_for(&found(Some(5.0), 100.0), 40.0, 0.3), 0.0);
        // No drop: the start of the track. A track listened to whole that would end before the clip does: the latest start that fills the clip.
        assert_eq!(offset_for(&found(None, 100.0), 40.0, 0.3), 0.0);
        assert_eq!(offset_for(&found(Some(98.0), 100.0), 40.0, 0.3), 60.0);
        // Only the first LISTEN_SECONDS of a longer track are listened to: it goes on past what was heard, so the start is not held back.
        assert_eq!(
            offset_for(&found(Some(118.0), LISTEN_SECONDS), 40.0, 0.3),
            106.0
        );
    }
}
