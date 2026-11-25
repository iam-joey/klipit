//! Who talks at a moment of a clip, as a face in the scanned picture: what the cover is made from when the clip is of a group.

use std::collections::BTreeMap;

use super::active::{self, Said, Who};
use super::scan::Scan;
use super::settings::Settings;
use super::slot::Area;
use super::tracks::{self, Person};
use crate::clips::ClipFile;
use crate::speech::speakers::{self, Voice};

/// The face of whoever talks at a moment, in pixels of the scanned picture, and the voice that talks, when the speech service told it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Talker {
    pub face: Area,
    pub voice: Option<u32>,
}

/// The talker at each of `times` (seconds of the source video); `None` where the picture does not show one person talking (no face,
/// or the whole group, or two who go back and forth).
pub fn at(
    clip: &ClipFile,
    scan: &Scan,
    voices: &[Voice],
    settings: &Settings,
    times: &[f64],
) -> Vec<Option<Talker>> {
    let said: Vec<Said> = active::said(&clip.words, voices);
    let mut shots: BTreeMap<usize, (Vec<Person>, Vec<active::Beat>)> = BTreeMap::new();
    times
        .iter()
        .map(|&time| {
            let shot = scan.shot_at(time);
            let (people, beats) = shots.entry(shot).or_insert_with(|| {
                let (from, to) = scan.shot_span(shot);
                let people = tracks::people(scan, from, to, &settings.people);
                let beats = active::beats(&people, &said, (from, to), &settings.speaker);
                (people, beats)
            });
            let beat = beats
                .iter()
                .find(|beat| beat.start <= time && time < beat.end)?;
            let Who::One(person) = beat.who else {
                return None;
            };
            let point = people.get(person)?.usual(time - 0.5, time + 0.5)?;
            let (x, y, width, height) = point.bounds();
            Some(Talker {
                face: Area::new(x, y, width, height),
                voice: speakers::voice_at(voices, time),
            })
        })
        .collect()
}
