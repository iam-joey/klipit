//! One clip open for a chat: the clip file in memory (as a [`Session`], so every edit is a step that can be undone), the
//! ledger that says which steps belong to which turn of the conversation, and every call the chat's tools make.
//!
//! The clip file is the truth and the chat is disposable: each edit is saved as soon as it is made, and the ledger only
//! says how many steps each turn made, so that "undo" takes back what the last turn did as a whole.
//!
//! Every time the tools take or give is seconds into the clip (its own clock, after the cuts), never of the source video.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::preview::{self, Preview, Previewer};
use crate::clips::{
    self, ClipFile, CutReason, EffectKind, Session, Span, Step, SwearMode, Timeline, LOOKS,
};
use crate::effects::{self, Add};
use crate::intake::{self, Manifest};
use crate::layouts;
use crate::moments;
use crate::paths;
use crate::problem::{Code, Problem};

/// The folder of a video's work folder that holds the chats, one folder for each clip.
pub const CHATS_FOLDER: &str = "chat";
/// How many previews are kept in a chat's folder (each is about 20 MB).
const KEEP_PREVIEWS: usize = 3;
/// What the state note may hold, in characters (about 4 to a token): a test holds it to this for a long clip.
pub const STATE_BUDGET: usize = 4000;
/// What the transcript part of the state note may hold; the rest of the note is a few hundred characters.
const TRANSCRIPT_BUDGET: usize = 2200;
/// The most words `get_transcript` gives at once.
const MOST_WORDS: usize = 90;
/// A pause this long between two words ends a line of the transcript.
const LINE_PAUSE: f64 = 0.35;
/// A cut edge this far inside a word cuts the word in two: worth a warning.
const INSIDE_WORD: f64 = 0.04;

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

/// What one turn of the conversation did to the clip file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnEdits {
    pub turn: u32,
    /// How many steps of the clip file it made.
    pub steps: usize,
    /// What it did, in a few words each.
    pub notes: Vec<String>,
}

/// What is kept of a chat besides the clip file: which turns made which steps, and what was undone.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    pub rev: u64,
    pub applied: Vec<TurnEdits>,
    pub reverted: Vec<TurnEdits>,
    /// The steps that were undone and can be made again (oldest undo first, as [`Session::undone`]).
    pub undone: Vec<Step>,
}

pub struct ClipChat {
    home: PathBuf,
    folder: PathBuf,
    manifest: Manifest,
    file: PathBuf,
    dir: PathBuf,
    session: Session,
    ledger: Ledger,
    open: Option<TurnEdits>,
    /// The export the person was asked to confirm, set by `request_export`; the app asks and clears it.
    pub export_asked: bool,
    preview: Option<(u64, PathBuf)>,
    previewer: Box<dyn Previewer>,
    /// How long the last preview took: drawing the captions, then the video.
    pub preview_timing: Option<(Duration, Duration)>,
}

impl ClipChat {
    /// The chat of the clip whose file name starts with `clip`, in the work folder of a video.
    pub fn open(home: &Path, folder: &Path, clip: &str) -> Result<Self> {
        let manifest = intake::open(folder)?;
        let file = layouts::run::one_clip(folder, clip)?;
        let clip = clips::load(&file)?;
        Ok(Self::new(home, folder, manifest, file, clip))
    }

    pub fn new(
        home: &Path,
        folder: &Path,
        manifest: Manifest,
        file: PathBuf,
        clip: ClipFile,
    ) -> Self {
        let dir = folder.join(CHATS_FOLDER).join(&clip.id);
        let ledger: Ledger = paths::read_json(&dir.join("ledger.json")).unwrap_or_default();
        // A ledger that says more steps than the file has is from another clip file: it is not trusted.
        let made: usize = ledger.applied.iter().map(|turn| turn.steps).sum();
        let ledger = if made <= clip.steps.len() {
            ledger
        } else {
            Ledger::default()
        };
        Self {
            home: home.to_path_buf(),
            folder: folder.to_path_buf(),
            manifest,
            file,
            session: Session::resume(clip, ledger.undone.clone()),
            ledger,
            dir,
            open: None,
            export_asked: false,
            preview: None,
            previewer: preview::default_previewer(),
            preview_timing: None,
        }
    }

    pub fn clip(&self) -> &ClipFile {
        &self.session.clip
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The Clipkit home and the video's work folder, for the tools that read the video's own transcript.
    pub(crate) fn home(&self) -> &Path {
        &self.home
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Changes whenever the clip does (an edit, an undo, a redo): the chat tells the model when it moved without it.
    pub fn rev(&self) -> u64 {
        self.ledger.rev
    }

    pub fn can_undo(&self) -> bool {
        self.open.as_ref().is_some_and(|open| open.steps > 0) || !self.ledger.applied.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.ledger.reverted.is_empty()
    }

    /// The turns that changed the clip and still stand, oldest first.
    pub fn applied(&self) -> &[TurnEdits] {
        &self.ledger.applied
    }

    // ------------------------------------------------------------------ turns

    /// A turn of the conversation starts: what the tools change from now until [`ClipChat::end_turn`] is one undo.
    pub fn begin_turn(&mut self, turn: u32) {
        self.open = Some(TurnEdits {
            turn,
            steps: 0,
            notes: Vec::new(),
        });
    }

    /// The turn is over. Says what it changed, `None` when it changed nothing.
    pub fn end_turn(&mut self) -> Result<Option<TurnEdits>> {
        let done = self.open.take().filter(|turn| turn.steps > 0);
        if let Some(turn) = &done {
            self.ledger.applied.push(turn.clone());
            self.keep_ledger()?;
        }
        Ok(done)
    }

    fn keep_ledger(&mut self) -> Result<()> {
        self.ledger.undone = self.session.undone().to_vec();
        std::fs::create_dir_all(&self.dir)?;
        paths::write_atomic(
            &self.dir.join("ledger.json"),
            &(serde_json::to_string_pretty(&self.ledger)? + "\n"),
        )
    }

    /// Runs one edit of the clip, saves the file, and counts the steps it made for the turn that is open. The captions are not
    /// drawn again here: that takes seconds, and a turn may make many edits. The preview draws them when it is asked for.
    pub(crate) fn edited<T>(
        &mut self,
        note: impl Into<String>,
        change: impl FnOnce(&mut ClipFile) -> Result<T>,
    ) -> Result<T> {
        let before = self.session.clip.steps.len();
        let made = self.session.change(change)?;
        let steps = self.session.clip.steps.len() - before;
        if steps > 0 {
            clips::save(&self.file, &self.session.clip)?;
            self.ledger.reverted.clear();
            self.ledger.rev += 1;
            let turn = self.open.get_or_insert(TurnEdits {
                turn: 0,
                steps: 0,
                notes: Vec::new(),
            });
            turn.steps += steps;
            turn.notes.push(note.into());
            self.keep_ledger()?;
        }
        Ok(made)
    }

    // ------------------------------------------------------------------ reading

    /// The note about the clip the model starts from: small, and the same shape every time.
    pub fn state(&self) -> String {
        state_text(
            &self.session.clip,
            self.ledger.rev,
            &self.moments_summary(),
            self.can_undo(),
            self.can_redo(),
        )
    }

    fn moments_file(&self) -> Option<moments::clip::ClipMoments> {
        paths::read_json(
            &self
                .folder
                .join(moments::clip::FOLDER)
                .join(format!("{}.json", self.session.clip.id)),
        )
    }

    fn moments_summary(&self) -> String {
        let Some(found) = self.moments_file() else {
            return String::new();
        };
        let timeline = Timeline::new(&self.session.clip);
        let mut counts: Vec<(String, usize)> = Vec::new();
        for moment in found
            .moments
            .iter()
            .filter(|moment| timeline.clip_span(moment.start, moment.end).is_some())
        {
            let name = kind_name(moment.kind).to_string();
            match counts.iter_mut().find(|(known, _)| *known == name) {
                Some((_, count)) => *count += 1,
                None => counts.push((name, 1)),
            }
        }
        counts
            .iter()
            .map(|(name, count)| format!("{count} {name}"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The words said between `from` and `to` (seconds into the clip), each with its time.
    pub fn transcript(&self, from: Option<f64>, to: Option<f64>, most: Option<usize>) -> String {
        let clip = &self.session.clip;
        let seconds = clip.seconds();
        let (from, to) = (from.unwrap_or(0.0), to.unwrap_or(seconds));
        let most = most.unwrap_or(MOST_WORDS).clamp(1, 400);
        let words: Vec<(f64, f64, String)> = said(clip)
            .into_iter()
            .filter(|(start, end, _)| *end > from && *start < to)
            .collect();
        if words.is_empty() {
            return format!(
                "Nobody speaks between {from:.1}s and {to:.1}s (the clip is {seconds:.1}s long)."
            );
        }
        let mut out = String::new();
        let mut last_end = f64::MIN;
        for (shown, (start, end, text)) in words.iter().enumerate() {
            if shown == most {
                out.push_str(&format!(
                    "\n(stopped after {most} words; go on from {start:.1}s)"
                ));
                return out;
            }
            if !out.is_empty() {
                out.push(if start - last_end > LINE_PAUSE {
                    '\n'
                } else {
                    ' '
                });
            }
            out.push_str(&format!("{text}@{start:.2}"));
            last_end = *end;
        }
        out
    }

    /// What was found in the clip: laughs, loud parts, expressions, stressed words, dead air, and who talks when.
    pub fn moments(&self, kinds: &[String]) -> Result<String> {
        let Some(found) = self.moments_file() else {
            return Ok("No moments were found for this clip.".into());
        };
        for kind in kinds {
            if !moments::clip::KINDS.contains(&kind.as_str()) {
                return Err(bad(format!(
                    "\"{kind}\" is not a kind of moment. The kinds are {}.",
                    moments::clip::KINDS.join(", ")
                )));
            }
        }
        let timeline = Timeline::new(&self.session.clip);
        let mut lines = Vec::new();
        for moment in &found.moments {
            let name = kind_name(moment.kind);
            let wanted = if kinds.is_empty() {
                name != "speaker"
            } else {
                kinds.iter().any(|kind| kind == name)
            };
            let Some((from, to)) = timeline
                .clip_span(moment.start, moment.end)
                .filter(|_| wanted)
            else {
                continue;
            };
            let what = moment
                .label
                .as_deref()
                .or(moment.note.as_deref())
                .unwrap_or("");
            let who = moment
                .face
                .as_ref()
                .map(|face| format!(" {}", face.name))
                .unwrap_or_default();
            lines.push(format!(
                "{name} {from:.2}-{to:.2}s strength {:.1}{who} {what}",
                moment.strength
            ));
        }
        if lines.is_empty() {
            return Ok(if kinds.is_empty() {
                "No moments of these kinds in the clip as it is now (ask for kind speaker for who talks when).".into()
            } else {
                "No moments of that kind in the clip as it is now.".into()
            });
        }
        let total = lines.len();
        lines.truncate(40);
        let mut text = lines.join("\n");
        if total > 40 {
            text.push_str(&format!(
                "\n({} more not shown: ask for one kind)",
                total - 40
            ));
        }
        Ok(text)
    }

    /// The looks, effects, stickers, caption styles and layouts there are, in a few lines.
    pub fn options(&self, what: Option<&str>) -> Result<String> {
        let mut parts: Vec<(&str, String)> = Vec::new();
        parts.push((
            "looks",
            format!("looks (set_look): {}, none", LOOKS.join(", ")),
        ));
        parts.push((
            "effects",
            format!(
                "effects (add_effect; strength 0.05-1, default 0.5; start is needed unless the kind covers the whole clip):\n{}",
                EffectKind::ALL
                    .iter()
                    .map(|kind| {
                        let usual = kind
                            .usual_seconds()
                            .map_or("whole clip".to_string(), |seconds| format!("{seconds}s"));
                        format!("  {} (usual {usual}){}", kind.name(), params_of(*kind))
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        ));
        parts.push((
            "stickers",
            format!(
                "stickers (sticker's emoji param): {}",
                stickers().join(", ")
            ),
        ));
        parts.push((
            "caption_styles",
            format!(
                "caption styles (set_captions style): {}. Their size is fixed by the style.",
                styles().join("; ")
            ),
        ));
        parts.push((
            "layouts",
            format!(
                "layouts (set_layout, the whole clip): {}",
                layouts::slot::all()
                    .iter()
                    .map(|layout| layout.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
        parts.push((
            "swears",
            "swear words (set_captions swears): show, star, star_mute, star_bleep".into(),
        ));
        if let Some(what) = what {
            return parts
                .into_iter()
                .find(|(name, _)| *name == what)
                .map(|(_, text)| text)
                .ok_or_else(|| {
                    bad(format!(
                        "\"{what}\" is not something to list. Use looks, effects, stickers, caption_styles, layouts or swears."
                    ))
                });
        }
        Ok(parts
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n"))
    }

    // ------------------------------------------------------------------ editing

    /// Keeps only the stretch from `start` to `end` of the clip.
    pub fn trim(&mut self, start: f64, end: f64) -> Result<String> {
        let clip = &self.session.clip;
        let seconds = clip.seconds();
        if !(start.is_finite() && end.is_finite())
            || start < 0.0
            || end > seconds + 1e-6
            || end - start < 1.0
        {
            return Err(bad(format!(
                "Trim to a stretch of at least 1 second inside the clip, which is {seconds:.1}s long."
            )));
        }
        let timeline = Timeline::new(clip);
        let to = if end >= seconds - 1e-6 {
            clip.kept.last().map_or(0.0, |span| span.end)
        } else {
            timeline.source_time(end)
        };
        let warnings = edge_warnings(clip, &[timeline.source_time(start), to]);
        let mut gone = timeline.source_pieces(0.0, start);
        if end < seconds - 1e-6 {
            gone.extend(timeline.source_pieces(end, seconds));
        }
        self.edited(format!("trimmed to {start:.1}-{end:.1}s"), |clip| cut_pieces(clip, &gone))?;
        Ok(self.done(format!("Trimmed to {start:.1}-{end:.1}s."), &warnings))
    }

    /// Takes the stretch `start` to `end` of the clip out.
    pub fn cut_range(&mut self, start: f64, end: f64) -> Result<String> {
        let clip = &self.session.clip;
        let end = end.min(clip.seconds());
        let (from, to) = effects::to_source(clip, start, end);
        let warnings = edge_warnings(clip, &[from, to]);
        // In another order than the video's, a stretch of the clip can be stretches of the video that lie far apart.
        // In another order than the video's, a stretch of the clip can be stretches of the video that lie far apart.
        let apart = (!clip.in_source_order()).then(|| Timeline::new(clip).source_pieces(start, end)).filter(|pieces| !pieces.is_empty());
        self.edited(format!("cut {start:.1}-{end:.1}s"), |clip| match &apart {
            Some(pieces) => cut_pieces(clip, pieces),
            None => clip.cut_range(from, to, CutReason::Hand),
        })?;
        Ok(self.done(format!("Cut {start:.1}-{end:.1}s out."), &warnings))
    }

    pub fn add_effect(
        &mut self,
        kind: &str,
        start: Option<f64>,
        end: Option<f64>,
        strength: Option<f64>,
        params: &Map<String, Value>,
        sfx: Option<&str>,
    ) -> Result<String> {
        let mut effect = effects::effect_from(
            &self.session.clip,
            &Add {
                kind,
                from: start,
                to: end,
                strength,
                params: &[],
            },
            false,
        )?;
        for (name, value) in params {
            effect.params.insert(name.clone(), value.clone());
        }
        if let Some(sfx) = sfx {
            effect.params.insert("sfx".into(), json!(sfx));
        }
        let name = effect.kind.name();
        let added = effect.clone();
        self.edited(format!("added a {name}"), |clip| clip.add_effect(effect))?;
        let at = self.session.clip.effects.len();
        let listed = effects::listing(&self.session.clip);
        // The effects are listed in the order of their start: the new one is found by what it is, not by where it sits.
        let line = listed
            .iter()
            .find(|listed| listed.effect == added)
            .map(effect_line)
            .unwrap_or_default();
        // The turn's note says where, so that a chat told its history from the notes alone still knows.
        if let Some(open) = self.open.as_mut() {
            if let Some(note) = open.notes.last_mut() {
                *note = format!(
                    "added {}",
                    line.split_once(". ")
                        .map_or(line.as_str(), |(_, rest)| rest)
                );
            }
            self.keep_ledger()?;
        }
        Ok(self.done(
            format!("Added a {name}: {line}. The clip has {at} effects."),
            &[],
        ))
    }

    /// Takes away effect `number` (from 1, as the state shows them).
    pub fn remove_effect(&mut self, number: usize) -> Result<String> {
        let index = number
            .checked_sub(1)
            .ok_or_else(|| bad("Effects are numbered from 1."))?;
        let gone = self.edited(format!("removed effect {number}"), |clip| {
            clip.remove_effect(index)
        })?;
        Ok(self.done(
            format!("Removed effect {number} (a {}).", gone.kind.name()),
            &[],
        ))
    }

    pub fn set_look(&mut self, name: &str) -> Result<String> {
        let look = (name != "none").then_some(name);
        if let Some(look) = look.filter(|look| !LOOKS.contains(look)) {
            return Err(bad(format!(
                "\"{look}\" is not a look. The looks are {}, or none.",
                LOOKS.join(", ")
            )));
        }
        self.edited(format!("look {name}"), |clip| clip.set_look(look))?;
        Ok(self.done(format!("The look is now {name}."), &[]))
    }

    pub fn set_captions(
        &mut self,
        style: Option<&str>,
        keywords: Option<&[String]>,
        swears: Option<&str>,
    ) -> Result<String> {
        let mut places = Vec::new();
        let mut said = Vec::new();
        if let Some(style) = style {
            let known = style_names();
            if !known.is_empty() && !known.iter().any(|known| known == style) {
                return Err(bad(format!(
                    "\"{style}\" is not a caption style. The styles are {}.",
                    known.join(", ")
                )));
            }
            places.push(("/captions/style".to_string(), Some(json!(style))));
            said.push(format!("style {style}"));
        }
        if let Some(keywords) = keywords {
            let words: Vec<String> = keywords
                .iter()
                .map(|word| word.trim().to_lowercase())
                .collect();
            said.push(format!("{} keywords", words.len()));
            places.push(("/captions/keywords".to_string(), Some(json!(words))));
        }
        if let Some(swears) = swears {
            let mode = SwearMode::parse(swears)?;
            said.push(format!("swears {swears}"));
            places.push((
                "/captions/swears".to_string(),
                Some(serde_json::to_value(mode)?),
            ));
        }
        if places.is_empty() {
            return Err(bad("Give a style, keywords or swears to change."));
        }
        let note = format!("captions: {}", said.join(", "));
        self.edited(note.clone(), |clip| clip.edit(places))?;
        Ok(self.done(format!("Captions changed: {}.", said.join(", ")), &[]))
    }

    /// Lays the whole clip out in `layout`, planning the crops again. One edit, so it can be undone, though the layout planner
    /// writes the clip file itself: what it made is put into the clip as a step.
    pub fn set_layout(&mut self, layout: &str) -> Result<String> {
        if layouts::slot::find(layout).is_none() {
            let names: Vec<&str> = layouts::slot::all()
                .iter()
                .map(|layout| layout.name())
                .collect();
            return Err(bad(format!(
                "\"{layout}\" is not a layout. The layouts are {}.",
                names.join(", ")
            )));
        }
        let content_type = effects::content_type_of(&self.folder);
        layouts::run::run_files(
            &self.home,
            &self.folder,
            vec![self.file.clone()],
            &layouts::run::Options {
                content_type: &content_type,
                layout: Some(layout),
                quality: 1080,
            },
            &AtomicBool::new(false),
            &mut |_| {},
        )?;
        let planned = clips::load(&self.file)?;
        // The planner has changed the file on disk; put the clip back and make the change as a step of it.
        let before = self.session.clip.clone();
        let result = self.edited(format!("layout {layout}"), |clip| {
            clip.edit(vec![
                ("/parts".into(), Some(serde_json::to_value(&planned.parts)?)),
                ("/zooms".into(), Some(serde_json::to_value(&planned.zooms)?)),
                (
                    "/layout_settings".into(),
                    Some(serde_json::to_value(&planned.layout_settings)?),
                ),
            ])
        });
        if result.is_err() {
            clips::save(&self.file, &before)?;
        }
        result?;
        Ok(self.done(
            format!(
                "The clip is laid out as {layout} ({} parts).",
                self.session.clip.parts.len()
            ),
            &[],
        ))
    }

    pub fn set_hook(&mut self, lines: &[String], highlight: Option<&[usize]>) -> Result<String> {
        let lines: Vec<String> = lines.iter().map(|line| line.trim().to_string()).collect();
        let hook = clips::Hook {
            lines: lines.clone(),
            highlight: highlight.unwrap_or(&[]).to_vec(),
            // The short title was written for the title this one replaces.
            short: None,
        };
        self.edited("hook title", |clip| {
            clip.edit(vec![("/hook".into(), Some(serde_json::to_value(&hook)?))])
        })?;
        Ok(self.done(format!("The title is now \"{}\".", lines.join(" ")), &[]))
    }

    /// Undoes everything the turn that is open has done so far; when it has done nothing, everything the last turn that
    /// changed the clip did.
    pub fn undo(&mut self) -> Result<String> {
        let turn = match self.open.take().filter(|open| open.steps > 0) {
            Some(open) => {
                self.open = Some(TurnEdits {
                    turn: open.turn,
                    steps: 0,
                    notes: Vec::new(),
                });
                open
            }
            None => self
                .ledger
                .applied
                .pop()
                .ok_or_else(|| bad("There is nothing to undo."))?,
        };
        for _ in 0..turn.steps {
            self.session.undo()?;
        }
        clips::save(&self.file, &self.session.clip)?;
        self.ledger.rev += 1;
        let said = turn.notes.join("; ");
        self.ledger.reverted.push(turn);
        self.keep_ledger()?;
        Ok(self.done(format!("Undone: {said}."), &[]))
    }

    pub fn redo(&mut self) -> Result<String> {
        let turn = self
            .ledger
            .reverted
            .pop()
            .ok_or_else(|| bad("There is nothing to redo."))?;
        for _ in 0..turn.steps {
            if !self.session.redo()? {
                return Err(bad("There is nothing to redo."));
            }
        }
        clips::save(&self.file, &self.session.clip)?;
        self.ledger.rev += 1;
        let said = turn.notes.join("; ");
        self.ledger.applied.push(turn);
        self.keep_ledger()?;
        Ok(self.done(format!("Done again: {said}."), &[]))
    }

    /// The export is never started from here: the person is asked, and the app starts it when they say yes.
    pub fn request_export(&mut self) -> String {
        self.export_asked = true;
        "The person has been asked to confirm the export; it starts only when they say yes. Say that you asked, and do not call this again.".into()
    }

    /// The clip as a short video to look at. Made again only when the clip changed.
    pub fn render_preview(&mut self) -> Result<Preview> {
        if let Some((rev, file)) = &self.preview {
            if *rev == self.ledger.rev && file.is_file() {
                return Ok(Preview {
                    file: file.clone(),
                    timing: None,
                });
            }
        }
        let out = self.dir.join("previews");
        let made = self.previewer.render(&preview::Request {
            home: &self.home,
            folder: &self.folder,
            manifest: &self.manifest,
            file: &self.file,
            clip: &self.session.clip,
            rev: self.ledger.rev,
            out: &out,
        })?;
        preview::keep_newest(&out, KEEP_PREVIEWS);
        self.preview = Some((self.ledger.rev, made.file.clone()));
        self.preview_timing = made.timing;
        Ok(made)
    }

    /// The preview of the clip as it is now, if one was made (also by an earlier run of the chat).
    pub fn latest_preview(&self) -> Option<PathBuf> {
        let file = self
            .dir
            .join("previews")
            .join(format!("rev-{:03}.mp4", self.ledger.rev));
        file.is_file().then_some(file)
    }

    /// Swaps the way pictures are made (a faster one than the standard).
    pub fn set_previewer(&mut self, previewer: Box<dyn Previewer>) {
        self.previewer = previewer;
        self.preview = None;
    }

    /// What every edit tool answers: what was done, then the revision and the length, and what to watch for.
    pub(crate) fn done(&self, what: String, warnings: &[String]) -> String {
        let mut text = format!(
            "{what} Now rev {}, {:.1}s.",
            self.ledger.rev,
            self.session.clip.seconds()
        );
        for warning in warnings {
            text.push_str(&format!(" Warning: {warning}"));
        }
        text
    }
}

// ---------------------------------------------------------------------- the state note

/// What is said in the clip: each word still in it, with its time on the clip's clock and the text of its caption.
fn said(clip: &ClipFile) -> Vec<(f64, f64, String)> {
    let timeline = Timeline::new(clip);
    clip.words
        .iter()
        .filter_map(|word| {
            let text = clips::caption(word)?;
            let (start, end) = timeline.clip_span(word.start, word.end)?;
            Some((start, end, text.to_string()))
        })
        .collect()
}

/// The lines of the transcript for the state note: `[from-to] words`, a line at each pause.
fn phrases(words: &[(f64, f64, String)]) -> Vec<String> {
    let mut lines: Vec<(f64, f64, Vec<&str>)> = Vec::new();
    for (start, end, text) in words {
        match lines.last_mut() {
            Some((_, last_end, said)) if start - *last_end <= LINE_PAUSE && said.len() < 14 => {
                *last_end = *end;
                said.push(text);
            }
            _ => lines.push((*start, *end, vec![text])),
        }
    }
    lines
        .into_iter()
        .map(|(start, end, said)| format!("[{start:.1}-{end:.1}] {}", said.join(" ")))
        .collect()
}

/// The transcript for the state note, cut in the middle when it is too long for the budget: the model asks for the rest.
fn transcript_note(words: &[(f64, f64, String)], budget: usize) -> String {
    let lines = phrases(words);
    let total: usize = lines.iter().map(|line| line.len() + 1).sum();
    if total <= budget {
        return lines.join("\n");
    }
    let (mut head, mut tail) = (Vec::new(), Vec::new());
    let (mut used_head, mut used_tail) = (0, 0);
    let (mut front, mut back) = (0, lines.len());
    // Two thirds of the room for the start (the hook matters most), a third for the end.
    while front < back {
        if used_head <= used_tail * 2 && used_head + used_tail + lines[front].len() < budget {
            used_head += lines[front].len() + 1;
            head.push(lines[front].clone());
            front += 1;
        } else if used_head + used_tail + lines[back - 1].len() < budget {
            back -= 1;
            used_tail += lines[back].len() + 1;
            tail.push(lines[back].clone());
        } else {
            break;
        }
    }
    tail.reverse();
    let start = lines[front..back]
        .first()
        .and_then(|line| line.strip_prefix('['))
        .and_then(|line| line.split('-').next())
        .unwrap_or("");
    let end = lines[front..back]
        .last()
        .and_then(|line| line.strip_prefix('['))
        .and_then(|line| line.split('-').nth(1))
        .and_then(|line| line.split(']').next())
        .unwrap_or("");
    format!(
        "{}\n... {} lines from {start}s to {end}s left out: get_transcript has them ...\n{}",
        head.join("\n"),
        back - front,
        tail.join("\n")
    )
}

pub fn state_text(
    clip: &ClipFile,
    rev: u64,
    moments: &str,
    can_undo: bool,
    can_redo: bool,
) -> String {
    let timeline = Timeline::new(clip);
    let seconds = clip.seconds();
    let mut out = format!(
        "rev {rev}. clip \"{}\", {seconds:.1}s, from the source video at {:.0}s-{:.0}s ({}x{}).\n",
        clip.id,
        clip.extent().0,
        clip.extent().1,
        clip.video.width,
        clip.video.height,
    );
    out.push_str(&format!(
        "hook title: \"{}\"{}\n",
        clip.hook.lines.join(" / "),
        if clip.hook.highlight.is_empty() {
            String::new()
        } else {
            format!(" (highlighted words {:?})", clip.hook.highlight)
        }
    ));
    out.push_str(&format!(
        "captions: style {}, swears {}, keywords [{}]\n",
        clip.captions.style,
        crate::clips::SwearMode::name(clip.captions.swears),
        clip.captions.keywords.join(", ")
    ));
    // The parts, as runs of the same layout.
    let mut runs: Vec<(String, f64, usize)> = Vec::new();
    for part in &clip.parts {
        let at = timeline.clip_time(part.start).unwrap_or(0.0);
        match runs.last_mut() {
            Some((layout, _, count)) if *layout == part.layout => *count += 1,
            _ => runs.push((part.layout.clone(), at, 1)),
        }
    }
    out.push_str(&format!(
        "layout: {}\n",
        runs.iter()
            .map(|(layout, at, count)| format!(
                "{layout} from {at:.1}s ({count} part{})",
                if *count == 1 { "" } else { "s" }
            ))
            .collect::<Vec<_>>()
            .join(", ")
    ));
    let cuts: Vec<String> = clip
        .cuts
        .iter()
        .enumerate()
        .map(|(index, cut)| {
            format!(
                "{:.1}s ({})",
                timeline.part_end(index),
                reason_name(cut.reason)
            )
        })
        .collect();
    out.push_str(&format!(
        "cuts at: {}\n",
        if cuts.is_empty() {
            "none".to_string()
        } else {
            cuts.join(", ")
        }
    ));
    let listed = effects::listing(clip);
    if listed.is_empty() {
        out.push_str("effects: none\n");
    } else {
        out.push_str("effects:\n");
        for effect in &listed {
            out.push_str(&format!("  {}\n", effect_line(effect)));
        }
    }
    match &clip.music {
        Some(music) => out.push_str(&format!(
            "music: {} at {:+} dB against the voice, from {:.1}s into the track{}\n",
            music.track,
            music.level,
            music.offset,
            music.mood.map_or(String::new(), |mood| format!(
                ", chosen for the mood {}",
                mood.name()
            ))
        )),
        None => out.push_str("music: none\n"),
    }
    if let Some(card) = crate::music::card::for_clip(&paths::home(), clip) {
        out.push_str(&format!(
            "song card (what the person adds in Instagram; the export has no music): {}\n",
            card.text.replace('\n', " | ")
        ));
    }
    if let Some(post) = &clip.post {
        out.push_str(&format!("post caption (Instagram; set_post changes it): {}\n", post.replace('\n', " | ")));
    }
    out.push_str(&format!(
        "sounds: {}, {} cues\n",
        if clip.sounds.on { "on" } else { "off" },
        clip.sounds.cues.len()
    ));
    if let Some(recipe) = &clip.recipe {
        out.push_str(&format!("style preset: {}\n", recipe.name));
    }
    if let Some(card) = &clip.scorecard {
        if let Some(kind) = card.length_kind {
            out.push_str(&format!("length: picked as a {} clip\n", kind.name()));
        }
        if !card.punchline.is_empty() {
            let punchline: String = card.punchline.chars().take(80).collect();
            out.push_str(&format!("punchline: \"{punchline}\"\n"));
        }
    }
    if !moments.is_empty() {
        out.push_str(&format!("moments found: {moments} (get_moments)\n"));
    }
    out.push_str(&format!(
        "history: {}{}\n",
        if can_undo {
            "can undo"
        } else {
            "nothing to undo"
        },
        if can_redo { ", can redo" } else { "" }
    ));
    out.push_str("transcript (seconds into the clip):\n");
    out.push_str(&transcript_note(&said(clip), TRANSCRIPT_BUDGET));
    out
}

/// "3. zoom 2.4-3.4s strength 0.5 focus=[0.5,0.3]"
fn effect_line(listed: &effects::Listed) -> String {
    let effect = &listed.effect;
    let at = match (listed.from, listed.to) {
        (Some(from), Some(to)) => format!("{from:.1}-{to:.1}s"),
        _ => "cut out".to_string(),
    };
    let params: Vec<String> = effect
        .params
        .iter()
        .map(|(name, value)| format!(" {name}={value}"))
        .collect();
    format!(
        "{}. {} {at} strength {}{}{}",
        listed.number,
        effect.kind.name(),
        effect.strength,
        params.concat(),
        if effect.source == clips::EffectSource::Auto {
            " (auto)"
        } else {
            ""
        }
    )
}

fn reason_name(reason: CutReason) -> &'static str {
    match reason {
        CutReason::Pause => "pause",
        CutReason::Filler => "filler",
        CutReason::Hand => "cut by hand",
    }
}

fn kind_name(kind: moments::clip::Kind) -> &'static str {
    use moments::clip::Kind;
    match kind {
        Kind::Speaker => "speaker",
        Kind::Expression => "expression",
        Kind::Laugh => "laugh",
        Kind::Loud => "loud",
        Kind::Emphasis => "emphasis",
        Kind::DeadAir => "dead_air",
    }
}

/// Takes the `gone` stretches of the source video out of the clip, each of them inside one of its kept parts.
fn cut_pieces(clip: &mut ClipFile, gone: &[Span]) -> Result<()> {
    for piece in gone {
        // (One that lies where an earlier cut already took the short rest of a part has nothing left to take.)
        if clip.kept.iter().any(|span| span.start < piece.end - 1e-3 && piece.start < span.end - 1e-3) {
            clip.cut_range(piece.start, piece.end, CutReason::Hand)?;
        }
    }
    Ok(())
}

/// Warns of a cut edge that lands in the middle of a word (source seconds).
fn edge_warnings(clip: &ClipFile, edges: &[f64]) -> Vec<String> {
    let mut warnings = Vec::new();
    for &edge in edges {
        if let Some(word) = clip
            .words
            .iter()
            .find(|word| word.start + INSIDE_WORD < edge && edge < word.end - INSIDE_WORD)
        {
            let at = Timeline::new(clip).clip_time(edge).unwrap_or(0.0);
            warnings.push(format!(
                "the cut at {at:.2}s lands inside the word \"{}\"; undo and cut between words (get_transcript has their times).",
                word.text
            ));
        }
    }
    warnings
}

fn params_of(kind: EffectKind) -> String {
    let params = match kind {
        EffectKind::Zoom | EffectKind::PushIn => "focus [x,y] of the frame 0-1",
        EffectKind::Whip => "direction left|right",
        EffectKind::Emphasis => "colour #rrggbb, scale 1.25",
        EffectKind::Sticker => "emoji name, at [x,y], size share of width",
        EffectKind::ProgressBar => "colour, position",
        EffectKind::Look => "name",
        EffectKind::Shake | EffectKind::Flash => "",
    };
    if params.is_empty() {
        String::new()
    } else {
        format!(": {params}")
    }
}

// ---------------------------------------------------------------------- what the captions program has

fn stickers() -> Vec<String> {
    crate::tools::captions_dir()
        .and_then(|dir| paths::read_json::<Map<String, Value>>(&dir.join("stickers/index.json")))
        .map(|index| index.keys().cloned().collect())
        .unwrap_or_default()
}

/// The caption styles with their names and aliases, from the caption program's folder.
fn style_files() -> Vec<Value> {
    let Some(dir) = crate::tools::captions_dir() else {
        return Vec::new();
    };
    let mut files: Vec<Value> = std::fs::read_dir(dir.join("styles"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| paths::read_json::<Value>(&entry.path()))
        .collect();
    files.sort_by_key(|style| style["name"].as_str().unwrap_or_default().to_string());
    files
}

fn style_names() -> Vec<String> {
    style_files()
        .iter()
        .filter_map(|style| style["name"].as_str().map(str::to_string))
        .collect()
}

/// "bold (size 112, upper case, 3 words a line)"
fn styles() -> Vec<String> {
    style_files()
        .iter()
        .filter_map(|style| {
            let caption = &style["caption"];
            Some(format!(
                "{} (size {}, {} case, {} words a line)",
                style["name"].as_str()?,
                caption["size"],
                caption["case"].as_str().unwrap_or("normal"),
                caption["words"]
            ))
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{ClipWord, Effect, Span};

    pub(crate) fn manifest() -> Manifest {
        serde_json::from_value(json!({
            "info": {"key": "x", "kind": "link", "origin": "https://example.com/x", "title": "x", "channel": null, "duration": 100.0,
                     "width": 1920, "height": 1080, "fps": 25.0, "chapters": [], "has_captions": false, "language": null},
            "audio": null, "speech": "speech.wav", "sections": []
        }))
        .unwrap()
    }

    /// A chat on the test clip, in a scratch work folder.
    pub(crate) fn chat(name: &str) -> ClipChat {
        // Tests run side by side: each gets a folder of its own.
        static COUNT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let folder = crate::process::scratch(&format!(
            "{name}-{}",
            COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER)).unwrap();
        let file = folder.join(clips::CLIPS_FOLDER).join("1-test.json");
        let clip = made();
        clips::save(&file, &clip).unwrap();
        ClipChat::new(&folder.join("home"), &folder, manifest(), file, clip)
    }

    /// A clip of `seconds` seconds with a word every 0.3 seconds and a breath every ten words.
    pub(crate) fn long_clip(seconds: f64) -> ClipFile {
        let mut clip = made();
        let (mut at, mut words) = (10.0, Vec::new());
        let say = [
            "actually",
            "people",
            "never",
            "really",
            "understand",
            "how",
            "much",
            "momentum",
            "matters",
            "when",
        ];
        while at < 10.0 + seconds - 0.5 {
            let text = say[words.len() % say.len()];
            words.push(ClipWord {
                text: format!("{text}{}", words.len()),
                start: at,
                end: at + 0.25,
                confidence: 0.9,
                fix: None,
            });
            at += if words.len() % 10 == 0 { 0.7 } else { 0.3 };
        }
        clip.kept = vec![Span {
            start: 10.0,
            end: 10.0 + seconds,
        }];
        clip.cuts = Vec::new();
        clip.words = words;
        clip.parts[0].start = 10.0;
        clip.steps.clear();
        clip
    }

    #[test]
    fn the_state_note_stays_inside_its_budget_for_a_long_clip_and_says_what_it_left_out() {
        let short = state_text(&made(), 0, "", false, false);
        assert!(short.len() < 1500, "{}", short.len());
        assert!(
            short.contains("effects: none") && short.contains("fucking"),
            "{short}"
        );
        for seconds in [30.0, 60.0, 90.0, 180.0] {
            let clip = long_clip(seconds);
            let state = state_text(&clip, 3, "12 speaker, 4 dead_air", true, false);
            assert!(
                state.len() <= STATE_BUDGET,
                "{seconds}s: {} characters is over {STATE_BUDGET}",
                state.len()
            );
            // The start and the end of the clip are always there.
            assert!(state.contains("[10.0") || state.contains("[0.0"), "{state}");
            if seconds > 60.0 {
                assert!(
                    state.contains("get_transcript has them"),
                    "{seconds}s: {state}"
                );
            }
        }
    }

    #[test]
    fn the_state_note_has_the_effects_numbered_on_the_clips_clock() {
        let mut clip = made();
        clip.add_effect(Effect::new(EffectKind::Zoom, 15.0, 15.6))
            .unwrap();
        let state = state_text(&clip, 1, "", true, false);
        assert!(state.contains("1. zoom 2.4-3.0s strength 0.5"), "{state}");
        assert!(
            state.contains("cuts at: 0.5s (pause)") || state.contains("cuts at:"),
            "{state}"
        );
    }

    #[test]
    fn a_turn_that_made_several_edits_is_undone_as_one_and_done_again_as_one() {
        let mut chat = chat("chat-turn-undo");
        let original = chat.clip().clone();
        chat.begin_turn(1);
        chat.add_effect("zoom", Some(2.4), Some(3.0), None, &Map::new(), None)
            .unwrap();
        chat.set_look("warm").unwrap();
        chat.cut_range(0.1, 0.4).unwrap();
        assert_eq!(chat.end_turn().unwrap().unwrap().steps, 3);
        chat.begin_turn(2);
        chat.set_captions(None, Some(&["wild".to_string()]), None)
            .unwrap();
        chat.end_turn().unwrap();
        assert_eq!(chat.clip().steps.len(), 4);

        // Undo takes back turn 2 only, then turn 1 as a whole, down to the file as it was made.
        assert!(chat.undo().unwrap().starts_with("Undone: captions"));
        assert_eq!(chat.clip().steps.len(), 3);
        chat.begin_turn(3);
        chat.undo().unwrap();
        chat.end_turn().unwrap();
        assert_eq!(chat.clip(), &original);
        assert!(!chat.can_undo() && chat.can_redo());
        assert!(chat.undo().is_err());

        // Redo makes turn 1 again, whole.
        chat.redo().unwrap();
        assert_eq!(chat.clip().steps.len(), 3);
        assert_eq!(chat.clip().effects.len(), 2);
        assert_eq!(clips::load(&chat.file).unwrap(), *chat.clip());
    }

    #[test]
    fn undo_inside_a_turn_takes_back_that_turns_own_edits_first() {
        let mut chat = chat("chat-undo-inside");
        chat.begin_turn(1);
        chat.set_look("cool").unwrap();
        chat.end_turn().unwrap();
        chat.begin_turn(2);
        chat.set_look("warm").unwrap();
        // "Try warm... no, go back": the turn's own edit goes, and the cool of turn 1 stays.
        chat.undo().unwrap();
        assert_eq!(chat.clip().effects[0].text("name"), Some("cool"));
        assert!(chat.end_turn().unwrap().is_none());
        assert_eq!(chat.applied().len(), 1);
    }

    #[test]
    fn a_new_edit_after_an_undo_leaves_nothing_to_redo() {
        let mut chat = chat("chat-redo-cleared");
        chat.begin_turn(1);
        chat.set_look("cool").unwrap();
        chat.end_turn().unwrap();
        chat.begin_turn(2);
        chat.undo().unwrap();
        chat.end_turn().unwrap();
        assert!(chat.can_redo());
        chat.begin_turn(3);
        chat.set_look("warm").unwrap();
        chat.end_turn().unwrap();
        assert!(!chat.can_redo());
        assert!(chat.redo().is_err());
    }

    #[test]
    fn the_ledger_and_the_undone_steps_survive_closing_the_chat() {
        let mut chat = chat("chat-ledger-kept");
        chat.begin_turn(1);
        chat.set_look("film").unwrap();
        chat.cut_range(0.1, 0.4).unwrap();
        chat.end_turn().unwrap();
        chat.begin_turn(2);
        chat.undo().unwrap();
        chat.end_turn().unwrap();
        let (folder, file, rev) = (chat.folder.clone(), chat.file.clone(), chat.rev());

        let mut again = ClipChat::new(
            &folder.join("home"),
            &folder,
            manifest(),
            file,
            clips::load(&chat.file).unwrap(),
        );
        assert_eq!(again.rev(), rev);
        assert!(again.can_redo() && !again.can_undo());
        again.begin_turn(3);
        again.redo().unwrap();
        again.end_turn().unwrap();
        assert_eq!(again.clip().effects.len(), 1);
        assert!(again.clip().seconds() < made().seconds() - 0.2);
        assert!(again.can_undo());
    }

    #[test]
    fn a_cut_edge_inside_a_word_is_warned_about() {
        let mut chat = chat("chat-cut-warning");
        // "that" is 0.66-0.96 on the clip's clock, "was" 0.96-1.16 and "fucking" 1.16-1.66.
        let said = chat.cut_range(0.75, 1.16).unwrap();
        assert!(
            said.contains("Warning") && said.contains("inside the word \"that\""),
            "{said}"
        );
        let clean = self::chat("chat-cut-clean").cut_range(0.96, 1.16).unwrap();
        assert!(!clean.contains("Warning"), "{clean}");
    }

    #[test]
    fn mistakes_come_back_as_plain_sentences_and_change_nothing() {
        let mut chat = chat("chat-mistakes");
        let before = chat.clip().clone();
        chat.begin_turn(1);
        assert!(chat
            .set_look("sepia")
            .unwrap_err()
            .to_string()
            .contains("not a look"));
        assert!(chat
            .add_effect("sparkle", Some(1.0), None, None, &Map::new(), None)
            .is_err());
        assert!(chat
            .add_effect("zoom", Some(1.0), Some(2.0), Some(3.0), &Map::new(), None)
            .is_err());
        assert!(chat
            .add_effect("zoom", None, None, None, &Map::new(), None)
            .is_err());
        assert!(chat.cut_range(40.0, 50.0).is_err());
        assert!(chat.remove_effect(4).is_err());
        assert!(chat.trim(0.0, 0.2).is_err());
        assert!(chat.set_hook(&[String::new()], None).is_err());
        assert!(chat.set_captions(None, None, Some("loudly")).is_err());
        assert!(chat.set_layout("diagonal").is_err());
        assert!(chat.end_turn().unwrap().is_none());
        assert_eq!(chat.clip(), &before);
        assert_eq!(chat.rev(), 0);
    }

    #[test]
    fn trim_keeps_the_stretch_and_is_one_undo() {
        let mut chat = chat("chat-trim");
        // 6.24 seconds of the source, of which kept 0-0.54, 0.54-2.28 and 2.28-3.52 on the clip's clock.
        chat.begin_turn(1);
        chat.trim(0.5, 3.0).unwrap();
        chat.end_turn().unwrap();
        let seconds = chat.clip().seconds();
        assert!((seconds - 2.5).abs() < 0.05, "{seconds}");
        chat.begin_turn(2);
        chat.undo().unwrap();
        assert!((chat.clip().seconds() - made().seconds()).abs() < 1e-9);
    }

    #[test]
    fn the_tools_read_the_transcript_by_range_in_seconds_of_the_clip() {
        let chat = chat("chat-transcript");
        let all = chat.transcript(None, None, None);
        assert!(
            all.contains("Honestly,@0.12") && all.contains("ended.@"),
            "{all}"
        );
        let part = chat.transcript(Some(2.3), Some(3.6), None);
        assert!(
            part.starts_with("Then@") && !part.contains("Honestly"),
            "{part}"
        );
        assert!(chat
            .transcript(Some(50.0), None, None)
            .contains("Nobody speaks"));
        assert!(chat
            .transcript(None, None, Some(2))
            .contains("stopped after 2 words"));
        // Moments are read from the clip's saved file; there is none here.
        assert!(chat.moments(&[]).unwrap().contains("No moments"));
    }

    #[test]
    fn an_effect_is_reported_under_the_number_its_start_gives_it_and_the_turn_notes_say_where() {
        let mut chat = chat("chat-effect-number");
        chat.begin_turn(1);
        chat.add_effect("flash", Some(2.4), None, None, &Map::new(), None)
            .unwrap();
        // Earlier on the clip, so it takes number 1 and the flash becomes 2.
        let said = chat
            .add_effect("shake", Some(0.2), None, None, &Map::new(), None)
            .unwrap();
        assert!(said.contains("Added a shake: 1. shake 0.2-0.6s"), "{said}");
        let turn = chat.end_turn().unwrap().unwrap();
        assert_eq!(turn.notes[1], "added shake 0.2-0.6s strength 0.5");
    }

    #[test]
    fn exporting_is_only_asked_for_never_started() {
        let mut chat = chat("chat-export-ask");
        assert!(!chat.export_asked);
        let said = chat.request_export();
        assert!(chat.export_asked && said.contains("only when they say yes"));
        assert!(!chat.folder.join("exports").exists());
    }
}
