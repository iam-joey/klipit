//! Style Studio: choosing how a clip looks from a list, in six sections (frame, captions, templates, background and colour, music, moves), for a podcast or a gaming video.
//!
//! * [`catalog`] is the list as data (`catalog.json`): sections, groups and options with their plain labels, whether each is `ready` or
//!   `to_build`, how a ready one becomes an engine setting (`maps_to`), which kinds of video it is for, its reference reels, and the
//!   ready-made styles. The desktop app reads the same file through the bridge.
//! * [`StyleChoice`] is one value for a clip: an option for each group, plus the music's numbers. It is checked in one place
//!   ([`StyleChoice::check`]), which refuses a choice that is not built yet in plain words, and is made into engine settings in one place
//!   ([`StyleChoice::build`]): a style preset (see `recipes`) and a layout. Nothing here draws anything: the clip files get the recipe,
//!   caption style, effects and music a preset gives, and the pipeline plans, draws and renders as it always does.
//! * Three ways in, all through paths that were already there: new videos (`make::Options::studio`, from `FindOptions::studio`), a clip
//!   or all the clips of a video made again (`adjust::Restyle::studio`, the restyle job), and "my style", a choice saved as the person's own
//!   default for new videos (`my-style.json` in the Clipkit home folder).
//!
//! The studio screen draws its preview in the window from the clip itself; [`look_for_video`] gives it the clip, where its picture is and how
//! each layout of the list places it (`look.rs`). The clip file is not written. A picture the window cannot play gets a small copy (`copy.rs`).
//!
//! A person who never opens the studio has no choice anywhere, and everything is as it was.
//!
//! To add an option: build it in the engine, then flip it in `catalog.json` (`status` to `ready`, a `maps_to` for it); see the end of this file.

mod catalog;
mod choice;
pub mod copy;
mod look;

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

pub use catalog::{
    catalog, Background, Catalog, EndCard, Group, Kind, Mapping, NumberSpec, Opt,
    Section, Status, Style,
};
pub use choice::{Blocked, Built, Pick, StyleChoice};
pub use look::{look_for_video, picture_for_video, preview_copy_for_video, GamingTitle, Look, Picture, PictureFound, Planned};

use crate::clips::{self, ClipFile, Opening};
use crate::paths;
use crate::recipes::{self, Customise};

/// The list as the window is given it for a kind of video: the list itself, and what picking each ready option of `kind` brings along (a card goes with the Centred frame...).
#[derive(Debug, serde::Serialize)]
pub struct Served<'a> {
    #[serde(flatten)]
    catalog: &'a Catalog,
    /// The kind of video the list is served for: the window shows the options that apply to it, with its names.
    kind: String,
    picks: Vec<Pick>,
}

pub fn served(kind: &str) -> Served<'static> {
    Served { catalog: catalog(), kind: kind.to_string(), picks: StyleChoice::picks(kind) }
}

/// The saved style, in the Clipkit home folder.
const MY_STYLE_FILE: &str = "my-style.json";

/// The style the person saved as their own, if they did and it can still be made: it is used for new videos.
pub fn my_style(home: &Path) -> Option<StyleChoice> {
    let saved: StyleChoice = paths::read_json(&home.join(MY_STYLE_FILE))?;
    match saved.check("podcast") {
        Ok(()) => Some(saved),
        Err(error) => {
            tracing::warn!(error = %error, "the saved style cannot be used, so new videos get the usual one");
            None
        }
    }
}

/// Keeps `choice` as the person's own style for new videos. A choice that cannot be made is refused and the earlier one stays.
pub fn save_my_style(home: &Path, choice: &StyleChoice) -> Result<StyleChoice> {
    choice.check("podcast")?;
    paths::write_atomic(
        &home.join(MY_STYLE_FILE),
        &serde_json::to_string_pretty(choice)?,
    )?;
    Ok(choice.clone())
}

/// Forgets the saved style: new videos get the usual one again.
pub fn clear_my_style(home: &Path) -> Result<()> {
    match std::fs::remove_file(home.join(MY_STYLE_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Puts a built style on clips one by one: what a style preset puts on a clip, as one edit that undoes with the rest, and the music taken off
/// when the style says no music. The layout is not planned here (`Built::layout` is for whoever plans).
pub struct Styler {
    built: Built,
    /// The choice `built` was made from, recorded on each clip it is put on.
    choice: serde_json::Value,
    openings: BTreeMap<String, Opening>,
    /// The tracks the clips styled so far have, so that the music chosen for the next one is another.
    used: Vec<String>,
}

impl Styler {
    pub fn new(home: &Path, built: Built, choice: &StyleChoice) -> Result<Self> {
        Ok(Self {
            built,
            choice: serde_json::to_value(choice)?,
            openings: recipes::openings(home)?,
            used: Vec::new(),
        })
    }

    /// The same style on one more clip. Says whether the clip changed (a clip that has it already is left alone, with no step).
    pub fn put_on(&mut self, clip: &mut ClipFile) -> Result<bool> {
        let mut custom = Customise {
            handle: self.built.handle.clone(),
            watermark: self.built.watermark.clone(),
            ..Customise::default()
        };
        // A gaming clip's title box is made of the words of its title and a sticker for its emoji, as the clip was made.
        if self.built.gaming && matches!(self.built.preset.title, Some(clips::Title::Bar { .. })) {
            let own = crate::gaming::style::for_clip("", clip).1;
            (custom.title, custom.emoji) = (own.title, own.emoji);
        }
        let recipe = recipes::recipe_of(&self.built.preset, &self.openings, &custom)?;
        let mut changed = recipes::apply_recorded(clip, &self.built.preset, recipe, None, &self.used, Some(self.choice.clone()))?;
        if self.built.clear_music {
            changed |= clip.clear_music()?;
        }
        self.used
            .extend(clip.music.iter().flat_map(clips::Music::used));
        Ok(changed)
    }
}

// How to add or switch on an option
//
// 1. Build it in the engine (a layout, a caption style, an effect, ...) in its own job.
// 2. In `catalog.json`: set the option's `status` to "ready" and give it a `maps_to`, using the fields of `catalog::Mapping`. If it needs a
//    field that does not exist yet, add the field to `Mapping` and read it in `StyleChoice::build` (`choice.rs`).
// 3. Update the table in `tests::the_audit_says_what_is_ready`: the option moves from the to-build list to the ready list. That test also
//    checks that every ready option makes a preset the engine accepts, so a wrong layout or look name fails there.
// 4. Extend `tests::a_ready_option_is_what_its_existing_setting_makes` with the option's equivalent existing setting.
//
// To switch a kind of video on or off: `enabled` on its entry in `kinds`. The kind of the video is handed to `StyleChoice::check`, `build`, `blocked` and `picks`,
// to `look_for_video` and to `served` (the restyle job reads it from the library; the window asks for the list of the kind of the video it is opened for), so there is
// nothing else to change. An option that is for one kind only has that kind alone in `applies`; one that is another thing on a podcast video says so in `podcast`.

#[cfg(test)]
mod tests;
