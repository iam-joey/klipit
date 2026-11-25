//! Choosing a clip's music by its mood: which track (one of the moods' tracks, varied across the clips of a run), where in the track
//! the clip starts (so that the track's drop plays at the clip's peak line) and how loud the bed sits (by the mood).

use std::path::Path;

use super::beats::LISTEN_SECONDS;
use super::{analysis, Analysis, Library, Listed, Mood};
use crate::clips::{ClipFile, Music};

/// Where in a clip the peak is taken to be when picking found none: the study's reels peak about 30% in.
const USUAL_PEAK: f64 = 0.3;

/// The mood a clip's music is chosen for: what picking said, else the study's default.
pub fn mood_of(clip: &ClipFile) -> Mood {
    clip.scorecard
        .as_ref()
        .and_then(|card| card.mood)
        .unwrap_or(Mood::Inspiring)
}

/// A track that fits `mood`, other than those in `avoid` (the tracks the run has used already) while there are others; `seed` (the clip's
/// id) makes the choice stable for a clip and different between clips. Tracks of a private test library come first: a development
/// build names one to hear real songs. `None` when no track fits.
pub fn choose<'a>(
    library: &'a Library,
    mood: Mood,
    seed: &str,
    avoid: &[String],
) -> Option<&'a Listed> {
    let rank = |listed: &Listed| (!listed.track.is_private(), avoid.contains(&listed.track.id));
    let mut fitting: Vec<&Listed> = library
        .tracks
        .iter()
        .filter(|listed| listed.track.moods.contains(&mood))
        .collect();
    fitting.sort_by_key(|listed| rank(listed));
    let best = rank(fitting.first()?);
    let group: Vec<&Listed> = fitting
        .into_iter()
        .take_while(|listed| rank(listed) == best)
        .collect();
    let hash = seed.bytes().fold(2166136261u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16777619)
    });
    group.get(hash as usize % group.len()).copied()
}

/// Where in the track the clip starts so that the track's drop plays `peak` of the way through a clip `clip_seconds` long; the start of the
/// track when it has no drop or the drop comes before the peak could (the music cannot start before its start), and, for a track that was
/// listened to whole, never so late that the track ends before the clip does.
pub fn offset_for(found: &Analysis, clip_seconds: f64, peak: f64) -> f64 {
    let Some(drop) = found.drop else { return 0.0 };
    let latest = if found.seconds < LISTEN_SECONDS {
        (found.seconds - clip_seconds).max(0.0)
    } else {
        f64::INFINITY
    };
    (drop - peak * clip_seconds).clamp(0.0, latest)
}

/// The bed for `clip`, a track of `mood` (not one of `avoid` while another fits) started at the offset that lands its drop on the clip's
/// peak, at the mood's level. `None` when the library has no track for the mood. A track that cannot be listened to starts at its start.
pub fn bed_for(
    home: &Path,
    library: &Library,
    clip: &ClipFile,
    mood: Mood,
    avoid: &[String],
) -> Option<Music> {
    let listed = choose(library, mood, &clip.id, avoid)?;
    let mut music = Music::new(listed.track.id.clone());
    music.mood = Some(mood);
    music.level = mood.level();
    let peak = clip
        .scorecard
        .as_ref()
        .and_then(|card| card.peak_at)
        .map_or(USUAL_PEAK, f64::from);
    if let Ok(found) = analysis(home, &listed.path) {
        music.offset = offset_for(&found, clip.seconds(), peak);
    }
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
    fn a_track_fits_the_mood_the_private_songs_come_first_and_a_run_uses_each_before_repeating() {
        let library = library();
        assert_eq!(
            choose(&library, Mood::Emotional, "x", &[])
                .unwrap()
                .track
                .id,
            "c"
        );
        assert!(choose(&library, Mood::Serious, "x", &[]).is_none());
        // Of the hype tracks the private songs are chosen; each clip of a run gets one the run has not used while there is one.
        let mut used: Vec<String> = Vec::new();
        for clip in ["clip-1", "clip-2"] {
            let listed = choose(&library, Mood::Hype, clip, &used).unwrap();
            assert!(listed.track.is_private());
            assert!(!used.contains(&listed.track.id));
            used.push(listed.track.id.clone());
        }
        // Once every private song is used they come round again before a shipped track is.
        assert!(choose(&library, Mood::Hype, "clip-3", &used)
            .unwrap()
            .track
            .is_private());
        // Without them, the shipped tracks of the mood take turns the same way.
        let shipped = Library {
            tracks: library.shippable().cloned().collect(),
        };
        let first = choose(&shipped, Mood::Hype, "clip-1", &[]).unwrap();
        let second = choose(&shipped, Mood::Hype, "clip-2", &[first.track.id.clone()]).unwrap();
        assert_ne!(first.track.id, second.track.id);
        // The same clip gets the same track again.
        assert_eq!(
            choose(&library, Mood::Hype, "clip-1", &[]),
            choose(&library, Mood::Hype, "clip-1", &[])
        );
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
