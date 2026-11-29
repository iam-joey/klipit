//! `clipkit sounds`: plan each clip's sounds into its clip file, apply the controls, and write the mixed
//! sound track of each clip for listening to. The export (a later phase) calls [`super::mix`] itself.

use std::path::{Path, PathBuf};

use anyhow::Result;

use super::controls;
use super::library::Library;
use super::mix::{mix, source_audio, Mixed};
use super::place::{plan, starts};
use super::rules::Rules;
use crate::clips::{self, Censor, ClipFile, CueSource, Timeline};
use crate::intake::Manifest;
use crate::layouts;
use crate::problem::{Code, Problem};

/// What to do besides planning the sounds.
#[derive(Debug, Default)]
pub struct Options<'a> {
    /// Only the clip whose id starts with this; all of them when not given.
    pub clip: Option<&'a str>,
    /// Only the clips with these ids, when not empty.
    pub only: &'a [String],
    /// Turn the sounds on or off for the export.
    pub on: Option<bool>,
    /// The one volume for all sounds.
    pub volume: Option<f64>,
    /// Add one sound, by name, this many seconds into the clip. Needs `clip`, and the cues are left as they are otherwise.
    pub add: Option<(String, f64)>,
    /// Take away the sound with this number. Needs `clip`.
    pub remove: Option<usize>,
    /// Write each clip's sound track into this folder, for listening.
    pub mix: Option<MixTo<'a>>,
}

#[derive(Debug, Clone, Copy)]
pub struct MixTo<'a> {
    pub folder: &'a Path,
    /// The voice alone, as the export would be with the sounds off.
    pub plain: bool,
    /// A .wav file, not a .m4a.
    pub wav: bool,
}

/// One sound of a clip, as listed to a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// Counted from 1, as `remove` takes it.
    pub number: usize,
    pub name: String,
    pub by: CueSource,
    pub volume: f64,
    /// When it starts playing, in seconds into the clip; `None` when its moment was cut out.
    pub start: Option<f64>,
}

#[derive(Debug)]
pub struct Done {
    pub id: String,
    pub on: bool,
    pub volume: f64,
    pub cues: Vec<Listed>,
    /// How long the clip is, in seconds: its own, as its cues' places are. A track mixed for a clip that opens with its best moment is that moment's length longer.
    pub seconds: f64,
    /// The sound track that was written, and how loud it came out.
    pub mixed: Option<(PathBuf, Mixed)>,
}

fn listing(clip: &ClipFile, library: &Library) -> Vec<Listed> {
    let timeline = Timeline::new(clip);
    clip.sounds
        .cues
        .iter()
        .enumerate()
        .map(|(index, cue)| Listed {
            number: index + 1,
            name: cue.name.clone(),
            by: cue.by,
            volume: cue.volume,
            start: starts(cue, library, &timeline),
        })
        .collect()
}

/// Does what `options` say to the clip files of the video in `folder`. `on_done` hears of each clip as it is finished.
pub fn run(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    options: &Options,
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    if (options.add.is_some() || options.remove.is_some()) && options.clip.is_none() {
        return Err(Problem::new(
            Code::BadInput,
            "Adding or taking away a sound needs to know which clip.",
        )
        .fix("Say which with --clip, giving the start of its name.")
        .into());
    }
    let (library, rules) = (Library::open(home)?, Rules::load(home)?);
    let audio = source_audio(folder, manifest);
    let mut files = layouts::run::select_clips(layouts::run::clip_files(folder)?, options.clip)?;
    if !options.only.is_empty() {
        files.retain(|file| {
            file.file_stem()
                .is_some_and(|id| options.only.iter().any(|only| id == only.as_str()))
        });
    }
    let mut done = Vec::new();
    for file in &files {
        let mut clip = clips::load(file)?;
        let before = clip.clone();
        if options.add.is_none() && options.remove.is_none() {
            clip.sounds.cues = plan(&clip, &library, &rules);
        }
        if let Some((name, seconds)) = &options.add {
            controls::add(&mut clip, &library, name, *seconds)?;
        }
        if let Some(number) = options.remove {
            controls::remove(&mut clip, number)?;
        }
        if let Some(on) = options.on {
            controls::set_on(&mut clip, on)?;
        }
        if let Some(volume) = options.volume {
            controls::set_volume(&mut clip, volume)?;
        }
        if clip != before {
            clips::save(file, &clip)?;
        }
        let mixed = match options.mix {
            Some(to) => {
                let file = to.folder.join(format!(
                    "{}{}.{}",
                    clip.id,
                    if to.plain { ".voice" } else { "" },
                    if to.wav { "wav" } else { "m4a" }
                ));
                let mut heard = clip.clone();
                if to.plain {
                    heard.sounds.cues.clear();
                    heard.music = None;
                }
                let result = mix(
                    &heard,
                    &library,
                    &audio,
                    &file,
                    &Censor::for_clip(home, &clip)?,
                )?;
                Some((file, result))
            }
            None => None,
        };
        let finished = Done {
            id: clip.id.clone(),
            on: clip.sounds.on,
            volume: clip.sounds.volume,
            cues: listing(&clip, &library),
            seconds: clip.seconds(),
            mixed,
        };
        on_done(&finished);
        done.push(finished);
    }
    Ok(done)
}
