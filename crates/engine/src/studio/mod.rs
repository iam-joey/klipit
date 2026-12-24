//! Style Studio: choosing how a clip looks from a list, for a podcast or a gaming video: six sections a person goes through (frame, captions, title,
//! background and colour, music, ending and logo), and two that the ready-made looks set and a clip keeps (the cards, the moves).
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

pub mod art;
mod catalog;
mod choice;
pub mod copy;
mod look;

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

pub use catalog::{
    catalog, Background, Catalog, EndCard, Group, Kind, Mapping, NumberSpec, Opt, Section, Status,
    Style,
};
pub use choice::{Blocked, Built, Keep, Pick, StyleChoice, KEEP};
pub use look::{
    frame_for_video, look_for_video, picture_for_video, preview_copy_for_video, Frame, GamingTitle,
    Look, Picture, PictureFound, Planned,
};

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
    Served {
        catalog: catalog(),
        kind: kind.to_string(),
        picks: StyleChoice::picks(kind),
    }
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
            logo: self.built.card_logo.clone(),
            watermark: self.built.watermark.clone(),
            mark_text: self.built.mark_text.clone(),
            ..Customise::default()
        };
        // A gaming clip's title box is made of the words of its title and a sticker for its emoji, as the clip was made.
        if self.built.gaming && matches!(self.built.preset.title, Some(clips::Title::Bar { .. })) {
            let own = crate::gaming::style::for_clip("", clip).1;
            (custom.title, custom.emoji, custom.untitled) = (own.title, own.emoji, own.untitled);
        }
        // What the choice leaves alone is each clip's own: its opening, what happens at its big moments, what its cuts do.
        let recipe = self.built.keep.on(
            recipes::recipe_of(&self.built.preset, &self.openings, &custom)?,
            clip.recipe.as_ref(),
        );
        let mut changed = recipes::apply_recorded(
            clip,
            &self.built.preset,
            recipe,
            None,
            &self.used,
            Some(self.choice.clone()),
            &self.built.keep.effects(),
        )?;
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
// What two kinds of option needed besides the list, when they were added:
//
// * A frame for a shot with one person (the tall and square windows): a name in `clips::Framing` (and what it is, `Framing::window`), its layout in
//   `layouts::plan::single_layout`, the zones it plans with (`layouts::settings::Tuning`, read by its layout), and what it does not go with in `choice.rs`
//   (`conflict_in`, `with_pick`). `look.rs` plans every option of the `frame` group by itself (`plans_of`), and the window's preview and the export draw it from
//   the plan, with no code of their own.
// * A way of showing a shot with several people (side by side, the grid of four): a name in `clips::Group`, a layout in `layouts::kinds` (the cells and the
//   limits of a cut-out are shared: `two_up::cells_fit`), its case in `layouts::plan::grouped`, its pieces in `export::plan::pieces_of`, and an option in the
//   group for that many people (`frame2`, `frame3`, `frame4`) with `two`, `three` or `four` in its `maps_to`. What it does not go with is said in
//   `choice.rs` (`conflict_in`: a logo where a headline sits above cut-out people, captions anywhere but below with side by side), and mirrored in the mock
//   engine (`apps/desktop/src/bridge/mockStudio.ts`). The window asks for the plan of a mix it has not got (`look_for_video` with `keys`). Which of those groups a clip is offered comes from
//   the clip (`Look::groups` and `Look::blocked`), and a shot whose people are too small to cut out shows whole and is counted (`Planned::uncut`).
// * A place for the captions: a name in `clips::CaptionPlace` and a row in `PLACES` (`packages/captions/src/animations.ts`), with the same name. A caption
//   look is a file in `packages/captions/styles`, and a title look a name in `clips::TitleLook` and a row in `TITLE_LOOKS` (the same file as `PLACES`).
// * A way for the caption words to arrive: a name in `clips::CaptionAnim` and a row in `ANIMATIONS` (the same file as `PLACES`), with the same name.
// * An emphasis (what happens at the clip's big moments): a name in `clips::Emph`, the effects it makes in `recipes::emphasis_effects`, and the same effects in
//   the window's copy (`emphasisEffects` in `apps/desktop/src/lib/studio.ts`), which the guard file checks against the engine. What it does not go with is said
//   in `choice.rs` (`conflict_in`).
// * A move at the cuts: a name in `clips::Cuts`. One drawn on the picture (the dissolve, the slide, the dip) is filters in `export/cuts.rs`, which also says
//   where a clip's cuts are (`frames_of`: the source jumps or the shot changes; a zoom punch is no cut), and the same in the window's copy (`cutTimes`,
//   `cutMoveAt`, `slideArea` in `apps/desktop/src/lib/studioFrame.ts`, drawn by `drawCutMove` in the preview), which the guard file holds to the engine's list
//   (`tests::guard_cuts`: add a clip there for a new rule); one drawn with the captions (the light leak) is a scene item in `packages/captions`, and `Cuts::with_captions` says which it is. A move that needs
//   the frames on both sides of a cut says how many in `cuts::reach`, so that a draft's piece before the cut runs on until the move is over.
// * An ending card: its lengths in the option's `end_card` (`catalog::EndCard`: how long, the handle's fade in and out, the picture's fade before it,
//   `text_look` for the handle's letters, a name in `clips::CardLook` and a row in `packages/captions/src/endcard.ts`), which become `recipe.ending`; the
//   window's copy is `cardShows` and `fadeOutAt`. The window tells the cards apart by kind (the look, whether the fades are set), then by the nearest length
//   (`choiceOfClip`): a new card needs a kind of its own or a length far from the others'.
//   A card says what is on it (`card`: the handle or the logo) in the ending's option and how it comes in (`end_card`) in the option of another group
//   (`cardIn`), which counts only when the ending has a card.
// * A place for the title: a name in `clips::TitlePlace` and a row in `TITLE_PLACES` (`packages/captions/src/animations.ts`), with the same name; the option
//   says it in `title_place`, and the option with none ("Automatic") leaves the title where it always was, so that no clip is drawn again for it. Where the
//   title is drawn, off the faces and off captions planned on the picture, is `titleAt` in `packages/captions/src/scene.ts`; the captions move clear of it in
//   `captionZone`. The place is part of `recipe.title`, which the captions' fingerprint holds whole (`captions::drawn_from`).
// * A watermark and its place: what it is (`watermark`: the logo or the handle) and where (`watermark_place`) are options of two groups; a name in
//   `clips::MarkPlace` and a row in `MARK_PLACES` (`packages/captions/src/moves.ts`). The top right corner is where it always was and is not written. A
//   watermark with a place keeps clear of the title, the captions, the faces and the follow badge (`markSpot`); what it does not go with at all is said in
//   `choice.rs` (`conflict_in`: the news banner and a title at the top of a frame that has it there).
// * A group that matters only with another choice (where the title sits, how the card comes in, where the watermark is) says so in `when`: the screen shows
//   it only then. A section the screen does not offer as a step (`offered: false`: the cards, which are picked as templates, and the moves) is still chosen
//   by the ready-made looks and kept as a clip has it.
// * A group the screen does not offer can be left as each clip has it: the choice says `KEEP` for it (the opening, the big moments, the cuts), and the
//   recipe and the effects of that part are the clip's own (`Keep::on`, `Keep::effects`). The screen sends it for "Apply to all clips" when no template
//   was picked, and for a clip whose own is not an option of the list (`choiceOfClip`).
// * A choice saved before a group was split is read as the one that looks the same in `StyleChoice::deserialize` (`from_before_marks`), and the same in the
//   window (`fromBeforeMarks` in `apps/desktop/src/lib/studio.ts`) for the choice a clip file has recorded.
//
// * A look that needs to know which pixels are the speaker (words behind the speaker, a line round them): the clip's matte is `crate::matte`, made once for
//   a clip and kept in the video's `mattes` folder; `matte::of` is the one place that reads it. The next such look must do four things. (1) Say so in
//   `Recipe::draws_with_matte` (and its mirror `drawsWithMatte` in `apps/desktop/src/lib/studio.ts`; the guard file holds the two together): the matte is
//   then made for it (`make.rs` with the job's cancel and a "Cutting out the speaker" note, the captions step for every other caller), is in every
//   fingerprint (`captions::stamp_of`, `Held::print` in the export's and the draft's), and the screen's stills are drawn with the frame's matte. (2) Lay
//   itself under the speaker in the export (`export::plan`: a kind of `Laid` if it needs the matte in another shape, laid out by `standing` from the same
//   crops as the picture, `crops_at`), and the same in the stills (`stills.ts`). (3) Add its mapping's key to `STILL_KEYS` if a still can show it, and
//   block what it cannot be drawn with in `conflict_in` (several pictures, a round window, rounded corners), mirrored in the mock engine. (4) Say in
//   plain words under its group what the moving preview cannot show and what happens where nobody can be cut out (`cutoutNotes`).
//   A place that puts the captions behind the speaker is a row of `PLACES` with `behind` (the captions program then writes those pictures as a list of
//   their own, `behind` in `list.json`, and places the words as the row's `otherwise` says where the matte is poor, a whole camera shot at a time).
// * A background that is a picture of the app's own (the drawn head): the picture in `studio/art`, built in and put in the home folder when chosen
//   (`art::file`), a name in `catalog::Background` and its case in `StyleChoice::behind`. One made for a frame says so in `conflict_in` and `with_pick`, and
//   the frame keeps its own room at the sides in `Framing::inset`.
//
// To switch a kind of video on or off: `enabled` on its entry in `kinds`. The kind of the video is handed to `StyleChoice::check`, `build`, `blocked` and `picks`,
// to `look_for_video` and to `served` (the restyle job reads it from the library; the window asks for the list of the kind of the video it is opened for), so there is
// nothing else to change. An option that is for one kind only has that kind alone in `applies`; one that is another thing on a podcast video says so in `podcast`.

#[cfg(test)]
mod tests;
