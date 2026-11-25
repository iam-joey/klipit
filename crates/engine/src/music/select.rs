//! Choosing a clip's music by its mood: one of the songs in the person's music folder (varied across the clips of a run), where in it the
//! clip starts (so that the song's drop plays at the clip's peak line) and how loud the bed sits. Nothing else is ever chosen: with no
//! music folder, or a folder with no song, a clip has no music.

use std::path::Path;

use super::beats::LISTEN_SECONDS;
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

/// A song of the music folder that fits `mood` (any of them when none does), other than those in `avoid` (the songs the run has used already)
/// while there are others; `seed` (the clip's id) makes the choice stable for a clip and different between clips. `None` when the folder
/// has no song.
pub fn choose<'a>(
    library: &'a Library,
    mood: Mood,
    seed: &str,
    avoid: &[String],
) -> Option<&'a Listed> {
    let mut fitting: Vec<&Listed> = library
        .mine()
        .filter(|listed| listed.track.moods.contains(&mood))
        .collect();
    if fitting.is_empty() {
        fitting = library.mine().collect();
    }
    pick_unused(fitting, |listed| avoid.contains(&listed.track.id), seed)
}

/// One of `fitting` that is not `used` while there is another; `seed` (the clip's id) makes the choice stable for a clip and different
/// between clips.
fn pick_unused<T: Copy>(fitting: Vec<T>, used: impl Fn(&T) -> bool, seed: &str) -> Option<T> {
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

/// The bed for `clip`: a song of the music folder that fits `mood` (not one of `avoid` while another fits), started where its drop meets the
/// clip's peak, at the mood's level. `None` when there is no song to choose from.
pub fn bed_for(
    home: &Path,
    library: &Library,
    clip: &ClipFile,
    mood: Mood,
    avoid: &[String],
) -> Option<Music> {
    let listed = choose(library, mood, &clip.id, avoid)?;
    Some(bed_with(home, listed, clip, mood))
}

/// The bed for `clip` with this song: started where its drop meets the clip's peak, at the mood's level.
pub fn bed_with(home: &Path, listed: &Listed, clip: &ClipFile, mood: Mood) -> Music {
    let mut music = Music::new(listed.track.id.clone());
    if let Ok(found) = analysis(home, &listed.path) {
        music.offset = offset_for(&found, clip.seconds(), peak_of(clip));
    }
    music.mood = Some(mood);
    music.level = mood.level();
    music
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::music::testing::own_songs;
    use crate::music::Track;
    use crate::process::scratch;
    use std::path::PathBuf;

    fn track(id: &str, moods: &[Mood], mine: bool) -> Listed {
        Listed {
            track: Track {
                id: id.into(),
                title: id.into(),
                artist: None,
                family: "hip-hop".into(),
                moods: moods.to_vec(),
                bpm: None,
                licence: "CC0 1.0".into(),
                source: "test".into(),
                file: format!("{id}.m4a"),
            },
            path: PathBuf::from(format!("{id}.m4a")),
            mine,
        }
    }

    fn library() -> Library {
        Library {
            tracks: vec![
                // The shipped beds are known by id but never chosen.
                track("bed-a", &[Mood::Hype, Mood::Serious], false),
                track("bed-b", &[Mood::Funny], false),
                track("a", &[Mood::Hype], true),
                track("b", &[Mood::Hype, Mood::Inspiring], true),
                track("c", &[Mood::Emotional], true),
            ],
        }
    }

    #[test]
    fn a_song_of_the_folder_fits_the_mood_and_a_run_uses_each_before_repeating() {
        let library = library();
        assert_eq!(choose(&library, Mood::Emotional, "x", &[]).unwrap().track.id, "c");
        let mut used: Vec<String> = Vec::new();
        for clip in ["clip-1", "clip-2"] {
            let listed = choose(&library, Mood::Hype, clip, &used).unwrap();
            assert!(!used.contains(&listed.track.id));
            used.push(listed.track.id.clone());
        }
        // Once every song of the mood is used they come round again.
        for clip in ["clip-3", "clip-4"] {
            let listed = choose(&library, Mood::Hype, clip, &used).unwrap();
            assert!(listed.track.moods.contains(&Mood::Hype));
            used.push(listed.track.id.clone());
        }
        // The same clip gets the same song again.
        assert_eq!(choose(&library, Mood::Hype, "clip-1", &[]), choose(&library, Mood::Hype, "clip-1", &[]));
    }

    #[test]
    fn only_the_folders_songs_are_chosen_a_mood_with_none_takes_any_of_them_and_no_songs_is_no_music() {
        let library = library();
        for mood in Mood::ALL {
            for clip in 0..20 {
                assert!(choose(&library, mood, &format!("clip-{clip}"), &[]).unwrap().mine);
            }
        }
        // Serious and funny fit only beds: a song of the folder stands in.
        assert!(["a", "b", "c"].contains(&choose(&library, Mood::Funny, "x", &[]).unwrap().track.id.as_str()));
        // No folder: nothing to choose, so a clip has no music.
        let beds = Library { tracks: vec![track("bed-a", &[Mood::Hype], false)] };
        assert!(choose(&beds, Mood::Hype, "x", &[]).is_none());
        let home = scratch("select-nofolder");
        let clip = crate::clips::tests::made();
        assert!(bed_for(&home, &beds, &clip, Mood::Hype, &[]).is_none());
    }

    #[test]
    fn a_bed_is_a_song_at_the_moods_level_and_the_card_names_it() {
        let home = scratch("select-home");
        own_songs(&home, "select-songs", &[("a", "Song A", Some("Ann"), "hype"), ("b", "Song B", Some("Bo"), "hype")]);
        let library = Library::open(&home).unwrap();
        let clip = crate::clips::tests::made();
        let music = bed_for(&home, &library, &clip, Mood::Hype, &[]).unwrap();
        assert!(["a", "b"].contains(&music.track.as_str()));
        assert_eq!((music.mood, music.level, music.song.clone()), (Some(Mood::Hype), -6.0, None));
        // The next clip of the run gets the other song.
        let next = bed_for(&home, &library, &clip, Mood::Hype, &[music.track.clone()]).unwrap();
        assert_ne!(next.track, music.track);
        let mut with_music = clip.clone();
        with_music.set_music(music.clone()).unwrap();
        let card = crate::music::card::for_clip(&home, &with_music).unwrap();
        assert!(card.song.title.starts_with("Song "));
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
