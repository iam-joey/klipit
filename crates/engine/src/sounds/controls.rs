//! The controls over a clip's sounds: on or off, one volume for all of them, and adding or taking away a single sound.
//! Each is one recorded edit of the clip file, so the editor can undo it.

use anyhow::Result;
use serde_json::json;

use super::library::Library;
use super::place::starts;
use crate::clips::{ClipFile, CueSource, SoundCue, Timeline};
use crate::problem::{Code, Problem};

/// The loudest the one volume may be set: twice the labelled levels.
pub const LOUDEST: f64 = 2.0;

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

/// Turns the sounds on or off for the export.
pub fn set_on(clip: &mut ClipFile, on: bool) -> Result<()> {
    clip.edit(vec![("/sounds/on".into(), Some(json!(on)))])
}

/// Sets the one volume for all the clip's sounds: 1 is as the library labels them.
pub fn set_volume(clip: &mut ClipFile, volume: f64) -> Result<()> {
    if !(0.0..=LOUDEST).contains(&volume) {
        return Err(bad(format!(
            "The sound volume must be from 0 to {LOUDEST}, where 1 is as the library labels it."
        )));
    }
    clip.edit(vec![("/sounds/volume".into(), Some(json!(volume)))])
}

/// Puts one sound of `library` on the clip, `seconds` into the clip. Returns the cue, which is a person's own:
/// planning the sounds again keeps it.
pub fn add(clip: &mut ClipFile, library: &Library, name: &str, seconds: f64) -> Result<SoundCue> {
    library.get(name)?;
    if !(0.0..=clip.seconds()).contains(&seconds) {
        return Err(bad(format!(
            "A sound can go from 0 to {:.1} seconds into this clip, not at {seconds}.",
            clip.seconds()
        )));
    }
    let timeline = Timeline::new(clip);
    let cue = SoundCue::new(timeline.source_time(seconds), name, CueSource::Manual);
    let mut cues = clip.sounds.cues.clone();
    cues.push(cue.clone());
    cues.sort_by(|a, b| {
        starts(a, library, &timeline)
            .unwrap_or(a.at)
            .total_cmp(&starts(b, library, &timeline).unwrap_or(b.at))
    });
    clip.edit(vec![("/sounds/cues".into(), Some(json!(cues)))])?;
    Ok(cue)
}

/// Takes away the sound with this number (counted from 1, in the order the clip lists them).
pub fn remove(clip: &mut ClipFile, number: usize) -> Result<SoundCue> {
    let count = clip.sounds.cues.len();
    if number == 0 || number > count {
        return Err(bad(format!(
            "This clip has {count} sound{}, so there is no sound number {number}.",
            if count == 1 { "" } else { "s" }
        )));
    }
    let mut cues = clip.sounds.cues.clone();
    let gone = cues.remove(number - 1);
    clip.edit(vec![("/sounds/cues".into(), Some(json!(cues)))])?;
    Ok(gone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;

    #[test]
    fn sounds_are_off_until_turned_on_and_the_volume_is_one_number() {
        let mut clip = made();
        assert!(!clip.sounds.on && clip.sounds.volume == 1.0);
        set_on(&mut clip, true).unwrap();
        set_volume(&mut clip, 0.5).unwrap();
        assert!(clip.sounds.on && clip.sounds.volume == 0.5);
        assert!(set_volume(&mut clip, 3.0).is_err() && set_volume(&mut clip, -1.0).is_err());
        // Each is a step that can be undone.
        assert_eq!(clip.steps.len(), 2);
        clip.undo().unwrap();
        assert_eq!(clip.sounds.volume, 1.0);
    }

    #[test]
    fn a_single_sound_is_added_where_it_plays_and_taken_away_by_its_number() {
        let (mut clip, library) = (made(), Library::starter().unwrap());
        // 0.66 s into the clip is 11.0 s of the source video: the kept parts are 9.88-10.42 and 10.88-12.62.
        add(&mut clip, &library, "ding", 0.66).unwrap();
        add(&mut clip, &library, "pop", 0.1).unwrap();
        assert_eq!(
            clip.sounds
                .cues
                .iter()
                .map(|cue| cue.name.as_str())
                .collect::<Vec<_>>(),
            ["pop", "ding"]
        );
        assert!(
            (clip.sounds.cues[1].at - 11.0).abs() < 1e-9
                && clip.sounds.cues[1].by == CueSource::Manual
        );
        assert_eq!(remove(&mut clip, 1).unwrap().name, "pop");
        assert_eq!(clip.sounds.cues.len(), 1);
        assert!(remove(&mut clip, 2).is_err() && remove(&mut clip, 0).is_err());
        assert!(
            add(&mut clip, &library, "kaboom", 1.0).is_err()
                && add(&mut clip, &library, "pop", 99.0).is_err()
        );
    }
}
