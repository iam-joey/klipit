//! `clipkit music`: set a clip's music bed, clear it, or list what there is. Each change is one edit of the clip file
//! (see [`crate::clips::Music`]), so it can be undone like any other. Nothing here makes a video: `clipkit export` mixes it.

use std::path::Path;

use anyhow::Result;

use super::card::{self, Card};
use super::library::{analysis, Library};
use super::{select, Mood};
use crate::clips::{self, ClipFile, Music};
use crate::layouts;
use crate::problem::{Code, Problem};

/// What to do to the clip.
#[derive(Debug)]
pub enum Action<'a> {
    /// Show the clip's music, and the library.
    List,
    /// Put this track (a library id or a sound file) under the clip.
    Set(Set<'a>),
    Clear,
    /// Choose a song of the music folder for each clip by its mood (the given mood for all, or each clip's own): a song of that mood, the one the
    /// run has used least, else a song of the nearest mood the folder has; started where its drop meets the clip's peak, the bed at the mood's
    /// level for the video's language.
    Auto(Option<Mood>),
    /// Find the tempo and beats of a track (a library id or a sound file), and where they fall on the clip when it has music.
    Beats(&'a str),
}

#[derive(Debug, Default)]
pub struct Set<'a> {
    pub track: &'a str,
    /// Seconds into the track where the clip starts.
    pub offset: Option<f64>,
    /// dB against the voice while it speaks.
    pub level: Option<f64>,
    pub duck: Option<f64>,
    pub swell: Option<f64>,
    pub fade_in_ms: Option<u32>,
    pub fade_out_ms: Option<u32>,
    /// A track shorter than the clip ends with the track instead of starting over.
    pub no_loop: bool,
}

/// What a clip's music came to, for showing.
#[derive(Debug)]
pub struct Done {
    pub id: String,
    pub music: Option<Music>,
    /// The title of the track when it is one of the library's.
    pub title: Option<String>,
    /// What to tell the person to add in Instagram, when the clip's music is one of the catalog's songs.
    pub card: Option<Card>,
    /// Beats on the clip's clock, for `Action::Beats` on a clip that has music.
    pub beats: Vec<f64>,
    pub bpm: Option<f64>,
    /// Where the track's strongest section starts, in seconds into the track, for `Action::Beats`.
    pub drop: Option<f64>,
}

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

/// The clip's music with what `set` says changed. The same track again keeps the settings it had; another track starts from the defaults.
fn set(clip: &ClipFile, library: &Library, set: &Set) -> Result<Music> {
    let (track, _) = library.resolve(set.track)?;
    let mut music = match &clip.music {
        Some(old) if old.track == track => old.clone(),
        _ => Music::new(track),
    };
    music.offset = set.offset.unwrap_or(music.offset);
    music.level = set.level.unwrap_or(music.level);
    music.duck = set.duck.unwrap_or(music.duck);
    music.swell = set.swell.unwrap_or(music.swell);
    music.fade_in_ms = set.fade_in_ms.unwrap_or(music.fade_in_ms);
    music.fade_out_ms = set.fade_out_ms.unwrap_or(music.fade_out_ms);
    music.looped = music.looped && !set.no_loop;
    Ok(music)
}

/// Does what `action` says to the clips of the video in `folder` (the clip is the start of its name, or every clip).
/// `on_done` hears of each clip as it is finished.
pub fn run(
    home: &Path,
    folder: &Path,
    clip: Option<&str>,
    action: &Action,
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    let library = Library::open(home)?;
    let files = layouts::run::select_clips(layouts::run::clip_files(folder)?, clip)?;
    if matches!(action, Action::Set(_)) && files.len() > 1 {
        return Err(bad(
            "Setting music needs one clip: say which with the start of its name.",
        ));
    }
    let found = match action {
        Action::Beats(choice) => Some(analysis(home, &library.file(choice)?)?),
        _ => None,
    };
    let mut done = Vec::new();
    let mut used: Vec<String> = Vec::new();
    for file in &files {
        let mut clip = clips::load(file)?;
        let before = clip.clone();
        match action {
            Action::Set(wanted) => clip.set_music(set(&clip, &library, wanted)?)?,
            Action::Clear => {
                clip.clear_music()?;
            }
            Action::Auto(wanted) => {
                let mood = wanted.unwrap_or_else(|| select::mood_of(&clip));
                let music =
                    select::bed_for(home, &library, &clip, mood, &used).ok_or_else(|| {
                        Problem::new(Code::BadInput, "There is no song to choose from: no music folder is set, or it has no songs.")
                            .fix("Choose a music folder with songs in Settings.")
                    })?;
                used.extend(music.used());
                clip.set_music(music)?;
            }
            Action::List | Action::Beats(_) => {}
        }
        if clip != before {
            clips::save(file, &clip)?;
            tracing::info!(clip = clip.id, music = ?clip.music, "music changed");
        }
        let report = Done {
            id: clip.id.clone(),
            title: clip
                .music
                .as_ref()
                .and_then(|music| library.find(&music.track))
                .map(|listed| listed.track.title.clone()),
            card: card::for_clip(home, &clip),
            beats: match (&found, &clip.music) {
                (Some(found), Some(music)) => super::beats_on_clip(found, music, clip.seconds()),
                _ => Vec::new(),
            },
            bpm: found.as_ref().map(|found| found.bpm),
            drop: found.as_ref().and_then(|found| found.drop),
            music: clip.music,
        };
        on_done(&report);
        done.push(report);
    }
    Ok(done)
}
