//! The music bed: a track under the clip's voice, ducked by the voice, with its beats known.
//!
//! 1. [`Library`]: the tracks that ship with the app and the person's own, each with its title, mood family, tempo,
//!    licence and source; any sound file can be used as a track too.
//! 2. [`analysis`]: the beats of a track, found once and kept by what the file holds. [`align`] and [`snap`] move
//!    moments (the cuts, for a style that cuts on the beat) onto them.
//! 3. [`make`]: at export, the bed is cut from the track, set against the finished voice and pulled down by it; the sound
//!    module adds it to the voice before the loudness is set (see `sounds::mix`).
//!
//! 4. [`songs`] and [`card`]: Clipkit does not export commercial songs. A final export is the voice alone, and the clip's card names the song
//!    to add in Instagram (from the catalog), a backup, where to start it so its drop meets the clip's peak, and how loud; the bed above
//!    is only in previews, to hear the feel.
//!
//! A clip has no music until [`run`] (`clipkit music`) or the editor sets some ([`crate::clips::Music`]).

mod beats;
mod bed;
mod dsp;
mod library;
mod mood;
pub mod card;
pub mod run;
pub mod select;
pub mod songs;
pub mod suggested;

pub use beats::{align, analyse, nearest, snap, Analysis};
pub use bed::{gains, make, pieces, speech, Bed, Piece};
pub use dsp::{decode, RATE};
pub use library::{analysis, Library, Listed, Track, FAMILIES};
pub use mood::Mood;

use crate::clips::Music;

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

#[cfg(test)]
mod tests {
    use super::*;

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
