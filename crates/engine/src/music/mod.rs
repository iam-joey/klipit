//! The music bed: a track under the clip's voice, ducked by the voice, with its beats known.
//!
//! 1. [`Library`]: the songs of the person's music folder (the only ones chosen for a clip) and the beds known by id, each with its title,
//!    mood family, tempo, licence and source; any sound file can be used as a track too.
//! 2. [`analysis`]: the beats of a track, found once and kept by what the file holds. [`align`] and [`snap`] move
//!    moments (the cuts, for a style that cuts on the beat) onto them.
//! 3. [`make`]: at export, the bed is cut from the track, set against the finished voice and pulled down by it; the sound
//!    module adds it to the voice before the loudness is set (see `sounds::mix`).
//!
//! 4. [`card`]: a clean export is the voice alone, and the clip's card names the song to add in Instagram (the folder's song), a backup,
//!    where to start it so its drop meets the clip's peak, and how loud.
//!
//! A clip has no music until [`run`] (`clipkit music`), a style or the editor sets some ([`crate::clips::Music`]), and never has any when no
//! music folder is set.

mod beats;
mod bed;
pub mod card;
mod dsp;
mod levels;
mod library;
mod mood;
pub mod run;
pub mod select;
#[cfg(feature = "private-music")]
pub mod songs;
#[cfg(feature = "private-music")]
pub mod suggested;

pub use beats::{align, analyse, nearest, snap, Analysis};
pub use bed::{gains, make, pieces, speech, Bed, Piece};
pub use dsp::{decode, RATE};
pub use library::{analysis, Library, Listed, Track, FAMILIES};
pub use mood::Mood;

use crate::clips::Music;
use std::path::{Path, PathBuf};

/// What the music folder holds, for Settings.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FolderStatus {
    /// The folder in use, `None` when none is set.
    pub folder: Option<PathBuf>,
    /// Whether the folder is there.
    pub found: bool,
    pub songs: usize,
    /// How many songs fit each mood (a song can fit several), all six moods listed.
    pub by_mood: Vec<(String, usize)>,
}

/// The music folder in use and how many songs it holds, in all and for each mood.
pub fn folder_status(home: &Path) -> anyhow::Result<FolderStatus> {
    let folder = Library::music_folder(home).map(|(folder, _)| folder);
    let library = Library::open(home)?;
    Ok(FolderStatus {
        found: folder.as_ref().is_some_and(|folder| folder.is_dir()),
        songs: library.mine().count(),
        by_mood: Mood::ALL
            .iter()
            .map(|mood| {
                (
                    mood.name().to_string(),
                    library
                        .mine()
                        .filter(|listed| listed.track.moods.contains(mood))
                        .count(),
                )
            })
            .collect(),
        folder,
    })
}

/// The beats of `analysis` on the clip's own clock (seconds into the clip), as the bed plays them: from the offset on,
/// and again from the start of the track each time a looped track starts over.
pub fn beats_on_clip(analysis: &Analysis, music: &Music, clip_seconds: f64) -> Vec<f64> {
    pieces(music.offset, analysis.seconds, clip_seconds, music.looped)
        .into_iter()
        .flat_map(|piece| {
            analysis
                .beats
                .iter()
                .filter(move |beat| {
                    (piece.from_track..piece.from_track + piece.seconds).contains(beat)
                })
                .map(move |beat| beat - piece.from_track + piece.on_clip)
        })
        .collect()
}

#[cfg(all(test, feature = "private-music"))]
mod tests {
    use super::*;

    #[test]
    fn the_folder_status_counts_the_songs_and_each_moods() {
        let home = crate::process::scratch("music-status");
        let none = folder_status(&home).unwrap();
        assert_eq!(
            (none.folder.clone(), none.found, none.songs),
            (None, false, 0)
        );
        testing::own_songs(
            &home,
            "music-status-songs",
            &[
                ("a", "A", None, "hype"),
                ("b", "B", None, "hype"),
                ("c", "C", None, "chill"),
            ],
        );
        let status = folder_status(&home).unwrap();
        assert!(status.found && status.songs == 3);
        assert_eq!(status.by_mood.len(), 6);
        assert!(
            status.by_mood.contains(&("hype".to_string(), 2))
                && status.by_mood.contains(&("serious".to_string(), 0))
        );
    }

    #[test]
    fn beats_are_put_on_the_clips_clock_from_the_offset_and_again_where_the_track_starts_over() {
        let found = Analysis {
            bpm: 120.0,
            beats: vec![0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5],
            seconds: 4.0,
            drop: None,
        };
        let mut music = Music::new("x");
        music.offset = 2.0;
        // From 2.0 s: 2.0, 2.5, 3.0, 3.5 land at 0, 0.5, 1.0, 1.5; the track ends 2 s into the clip and starts over, so its beat at 0.5 s is at 2.5.
        let beats = beats_on_clip(&found, &music, 3.0);
        assert_eq!(beats, vec![0.0, 0.5, 1.0, 1.5, 2.5]);
        music.looped = false;
        assert_eq!(beats_on_clip(&found, &music, 3.0), vec![0.0, 0.5, 1.0, 1.5]);
    }
}

#[cfg(all(test, feature = "private-music"))]
pub(crate) mod testing {
    use std::path::{Path, PathBuf};

    use crate::process::scratch;

    /// [`own_songs`] for songs with any number of moods: (id, title, artist, moods).
    pub fn own_library(
        home: &Path,
        label: &str,
        songs: &[(&str, &str, Option<&str>, &[&str])],
    ) -> PathBuf {
        let folder = scratch(label);
        let tracks: Vec<_> = songs
            .iter()
            .map(|(id, title, artist, moods)| {
                std::fs::write(folder.join(format!("{id}.m4a")), b"not really sound").unwrap();
                serde_json::json!({"id": id, "title": title, "artist": artist, "family": "hip-hop", "moods": moods,
                    "bpm": null, "licence": "own", "source": "test", "file": format!("{id}.m4a")})
            })
            .collect();
        std::fs::write(
            folder.join("tracks.json"),
            serde_json::json!({ "tracks": tracks }).to_string(),
        )
        .unwrap();
        std::fs::write(
            home.join("settings.json"),
            serde_json::json!({ "music_folder": folder }).to_string(),
        )
        .unwrap();
        folder
    }

    /// Makes a music folder of `songs` (id, title, artist, mood; the file is `<id>.m4a`, not real sound) and sets it as the music folder in the
    /// settings of `home`. Returns the folder.
    pub fn own_songs(
        home: &Path,
        label: &str,
        songs: &[(&str, &str, Option<&str>, &str)],
    ) -> PathBuf {
        let folder = scratch(label);
        let tracks: Vec<_> = songs
            .iter()
            .map(|(id, title, artist, mood)| {
                std::fs::write(folder.join(format!("{id}.m4a")), b"not really sound").unwrap();
                serde_json::json!({"id": id, "title": title, "artist": artist, "family": "hip-hop", "moods": [mood],
                    "bpm": null, "licence": "own", "source": "test", "file": format!("{id}.m4a")})
            })
            .collect();
        std::fs::write(
            folder.join("tracks.json"),
            serde_json::json!({ "tracks": tracks }).to_string(),
        )
        .unwrap();
        std::fs::write(
            home.join("settings.json"),
            serde_json::json!({ "music_folder": folder }).to_string(),
        )
        .unwrap();
        folder
    }
}
