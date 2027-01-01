//! `clipkit effects`: put effects on a clip, take them off, cut a stretch out, undo. Each is one edit of the clip file
//! (see `clips::Effect`), so a person's editor and the future chat editor make the same ones through the same calls on
//! [`ClipFile`]. Nothing here makes a video: `clipkit export` draws the effects.
//!
//! Effects are off until someone adds one, and a clip with none is exactly as it was.
//!
//! Times given here are seconds into the clip (its own clock, after the cuts) unless the caller says they are seconds of
//! the source video, which is how the clip file keeps them.

use std::path::{Path, PathBuf};

use anyhow::Result;
use serde_json::Value;

use crate::captions;
use crate::clips::{self, ClipFile, CutReason, Effect, EffectKind, Timeline};
use crate::intake::Manifest;
use crate::layouts;
use crate::paths;
use crate::problem::{Code, Problem};

/// What to do to the clips.
#[derive(Debug)]
pub enum Action<'a> {
    List,
    Add(Add<'a>),
    /// Take away the effect with this number, counted from 1 as the list shows it.
    Remove(usize),
    Clear,
    /// Give the whole clip this look (one of `clips::LOOKS`), or `None` to take its look away.
    Look(Option<&'a str>),
    /// Cut a stretch out of the clip.
    Cut {
        from: f64,
        to: f64,
        reason: CutReason,
    },
    /// Take back the last edit of the clip file, whatever made it.
    Undo,
    /// Replace every effect with those in a JSON file: a list of effects as the clip file holds them (source seconds).
    Apply(&'a Path),
}

#[derive(Debug)]
pub struct Add<'a> {
    pub kind: &'a str,
    pub from: Option<f64>,
    /// The kind's usual length when not given; the whole clip for those that cover it.
    pub to: Option<f64>,
    pub strength: Option<f64>,
    /// `name=value` settings: the value is JSON when it reads as JSON (`0.5`, `[0.5,0.3]`), text otherwise.
    pub params: &'a [String],
}

#[derive(Debug, Default)]
pub struct Options<'a> {
    /// Only the clip whose name starts with this.
    pub clip: Option<&'a str>,
    /// The times are seconds of the source video, not of the clip.
    pub source_clock: bool,
    /// Leave the pictures over the video as they are even when the edit made them stale, for an editor that looks at the clip with
    /// `preview` (which draws what it needs, small and fast). They are drawn the next time a video is made.
    pub lazy_captions: bool,
}

/// One effect of a clip, as listed to a person.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// Counted from 1, as `remove` takes it.
    pub number: usize,
    pub effect: Effect,
    /// Where it is on the clip's clock, clamped to what is kept; `None` when its stretch was cut out (or too little of it is left).
    pub from: Option<f64>,
    pub to: Option<f64>,
}

#[derive(Debug)]
pub struct Done {
    pub id: String,
    pub effects: Vec<Listed>,
    pub seconds: f64,
    /// The captions were drawn again, since the pictures over the video changed.
    pub redrawn: bool,
}

fn bad(message: impl Into<String>) -> anyhow::Error {
    Problem::new(Code::BadInput, message).into()
}

/// `name=value` -> the name and the value, as JSON when it is.
fn parse_param(text: &str) -> Result<(String, Value)> {
    let (name, value) = text
        .split_once('=')
        .filter(|(name, _)| !name.trim().is_empty())
        .ok_or_else(|| {
            bad(format!(
                "\"{text}\" is not a setting such as emoji=fire or focus=[0.5,0.3]."
            ))
        })?;
    let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_string()));
    Ok((name.trim().to_string(), value))
}

/// The stretch `from` to `to` of the clip's clock as seconds of the source video.
pub(crate) fn to_source(clip: &ClipFile, from: f64, to: f64) -> (f64, f64) {
    let timeline = Timeline::new(clip);
    // Kept to the millisecond, so that the clip file does not fill up with the noise of the sums.
    let millis = |seconds: f64| (seconds * 1000.0).round() / 1000.0;
    if !clip.in_source_order() {
        if let Some((start, end)) = source_stretch(&timeline, from, to) {
            return (millis(start), millis(end));
        }
    }
    // The end is looked up just inside the stretch, so that one that ends where a part ends does not run on into the next.
    (
        millis(timeline.source_time(from)),
        millis(timeline.source_time(to - 1e-6) + 1e-6),
    )
}

/// [`to_source`] for a clip that plays its parts in another order than the video has them, where one stretch of the video cannot always say a stretch of
/// the clip: the stretch from the first to the last moment of the video in it, when that plays as the same stretch of the clip (as the whole clip does);
/// else as far from `from` as the clip goes on forward in the video.
fn source_stretch(timeline: &Timeline, from: f64, to: f64) -> Option<(f64, f64)> {
    let pieces = timeline.source_pieces(from, to);
    let (start, end) = clips::extent(&pieces);
    let first = *pieces.first()?;
    if timeline.clip_span(start, end).is_some_and(|(a, b)| (a - from).abs() < 0.05 && (b - to).abs() < 0.05) {
        return Some((start, end));
    }
    let forward = pieces.windows(2).take_while(|pair| pair[1].start >= pair[0].end).count();
    Some((first.start, pieces[forward].end))
}

pub(crate) fn listing(clip: &ClipFile) -> Vec<Listed> {
    let timeline = Timeline::new(clip);
    clip.effects
        .iter()
        .enumerate()
        .map(|(index, effect)| {
            let span = timeline.clip_span(effect.start, effect.end);
            Listed {
                number: index + 1,
                effect: effect.clone(),
                from: span.map(|(from, _)| from),
                to: span.map(|(_, to)| to),
            }
        })
        .collect()
}

pub(crate) fn effect_from(clip: &ClipFile, add: &Add, source_clock: bool) -> Result<Effect> {
    let kind = EffectKind::parse(add.kind)?;
    let (clip_start, clip_end) = if source_clock {
        clip.extent()
    } else {
        (0.0, clip.seconds())
    };
    // A look or a progress bar with no times is on the whole clip; the others need a start, and last their usual time.
    let from = match (add.from, kind.usual_seconds()) {
        (Some(from), _) => from,
        (None, None) => clip_start,
        (None, Some(_)) => return Err(bad(format!("A {} needs a time to start at.", kind.name()))),
    };
    let to = add
        .to
        .or_else(|| kind.usual_seconds().map(|seconds| from + seconds))
        .unwrap_or(clip_end);
    let (start, end) = if source_clock {
        (from, to)
    } else {
        to_source(clip, from, to.min(clip.seconds()))
    };
    let mut effect = Effect::new(kind, start, end);
    if let Some(strength) = add.strength {
        effect.strength = strength;
    }
    for text in add.params {
        let (name, value) = parse_param(text)?;
        effect.params.insert(name, value);
    }
    if add.strength.is_none() {
        effect.draw_whole_table();
    }
    Ok(effect)
}

fn read_effects(file: &Path) -> Result<Vec<Effect>> {
    let value: Value = paths::read_json(file).ok_or_else(|| {
        bad(format!(
            "The file {} could not be read as JSON.",
            file.display()
        ))
    })?;
    let list = value.get("effects").cloned().unwrap_or(value);
    serde_json::from_value(list).map_err(|error| {
        Problem::new(
            Code::BadInput,
            format!(
                "The file {} does not hold a list of effects.",
                file.display()
            ),
        )
        .detail(error.to_string())
        .into()
    })
}

/// Does what `action` says to the clips of the video in `folder`. `on_done` hears of each clip as it is finished.
pub fn run(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    options: &Options,
    action: &Action,
    on_done: &mut dyn FnMut(&Done),
) -> Result<Vec<Done>> {
    let files = layouts::run::select_clips(layouts::run::clip_files(folder)?, options.clip)?;
    if matches!(
        action,
        Action::Add(_) | Action::Remove(_) | Action::Cut { .. } | Action::Apply(_) | Action::Undo
    ) && files.len() > 1
    {
        return Err(bad(
            "This needs one clip: say which with the start of its name.",
        ));
    }
    let wanted = match action {
        Action::Apply(file) => Some(read_effects(file)?),
        _ => None,
    };
    let fps = captions::fps_of(&manifest.info);
    let (mut done, mut stale) = (Vec::new(), Vec::new());
    for file in &files {
        let mut clip = clips::load(file)?;
        let before = clip.clone();
        match action {
            Action::List => {}
            Action::Add(add) => clip.add_effect(effect_from(&clip, add, options.source_clock)?)?,
            Action::Remove(number) => {
                clip.remove_effect(
                    number
                        .checked_sub(1)
                        .ok_or_else(|| bad("Effects are numbered from 1."))?,
                )?;
            }
            Action::Clear => {
                if !clip.effects.is_empty() {
                    clip.replace_effects(Vec::new())?;
                }
            }
            Action::Look(name) => clip.set_look(*name)?,
            Action::Cut { from, to, reason } => {
                let (start, end) = if options.source_clock {
                    (*from, *to)
                } else {
                    to_source(&clip, *from, (*to).min(clip.seconds()))
                };
                clip.cut_range(start, end, *reason)?;
            }
            Action::Undo => {
                if clip.undo()?.is_none() {
                    return Err(bad(format!("The clip {} has nothing to undo.", clip.id)));
                }
            }
            Action::Apply(_) => clip.replace_effects(wanted.clone().unwrap_or_default())?,
        }
        if clip != before {
            clips::save(file, &clip)?;
            tracing::info!(
                clip = clip.id,
                effects = clip.effects.len(),
                kept_parts = clip.kept.len(),
                "effects changed"
            );
        }
        // The pictures over the video come from the captions program, which draws emphasis and stickers and times every word by
        // the kept parts. They are drawn again when they were drawn from a clip that is not this one, whatever made the difference
        // (this edit, an undo, a clip file changed by hand): otherwise a later render would show what is no longer there. A clip
        // whose captions were not drawn yet needs nothing: the pipeline draws them when it gets there.
        let drawn = folder
            .join(captions::CAPTIONS_FOLDER)
            .join(&clip.id)
            .join("list.json")
            .is_file();
        if drawn
            && !options.lazy_captions
            && !matches!(action, Action::List)
            && !captions::current(folder, &clip, None, Some(fps))
        {
            stale.push(file.clone());
        }
        done.push((clip, file.clone()));
    }
    let redrawn = redraw(home, folder, manifest, &stale)?;
    let mut finished = Vec::new();
    for (clip, file) in done {
        let report = Done {
            id: clip.id.clone(),
            effects: listing(&clip),
            seconds: clip.seconds(),
            redrawn: redrawn && stale.contains(&file),
        };
        on_done(&report);
        finished.push(report);
    }
    Ok(finished)
}

/// The kind of video the picks were made for: "podcast" or "gaming".
pub(crate) fn content_type_of(folder: &Path) -> String {
    crate::speech::saved(folder)
        .and_then(|transcript| crate::picks::saved(folder, &transcript))
        .map_or_else(
            |_| "podcast".to_string(),
            |picks| picks.content_type().to_string(),
        )
}

/// Draws the captions of `files` again. Says whether it did.
pub(crate) fn redraw(
    home: &Path,
    folder: &Path,
    manifest: &Manifest,
    files: &[PathBuf],
) -> Result<bool> {
    if files.is_empty() {
        return Ok(false);
    }
    let content_type = content_type_of(folder);
    let options = captions::Options {
        content_type: &content_type,
        style: None,
        fps: Some(captions::fps_of(&manifest.info)),
        cancel: None,
    };
    captions::run(home, folder, files, &options, &mut |_| {})?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use serde_json::json;

    fn add<'a>(kind: &'a str, from: Option<f64>, to: Option<f64>, params: &'a [String]) -> Add<'a> {
        Add {
            kind,
            from,
            to,
            strength: None,
            params,
        }
    }

    #[test]
    fn times_given_on_the_clips_clock_are_kept_in_the_source_and_survive_a_cut() {
        let clip = made();
        // 2.4 seconds into the clip is 15.0 of the source (kept 9.88-10.42, 10.88-12.62, 14.88-16.12).
        let effect = effect_from(&clip, &add("zoom", Some(2.4), Some(3.0), &[]), false).unwrap();
        assert!(
            (effect.start - 15.0).abs() < 1e-9 && (effect.end - 15.6).abs() < 1e-6,
            "{effect:?}"
        );
        // The same moments as source seconds, as given.
        let same = effect_from(&clip, &add("zoom", Some(15.0), Some(15.6), &[]), true).unwrap();
        assert_eq!((same.start, same.end), (15.0, 15.6));
        // Only a start: the kind's usual length.
        let flash = effect_from(&clip, &add("flash", Some(2.4), None, &[]), false).unwrap();
        assert!((flash.seconds() - 0.3).abs() < 1e-6);
    }

    #[test]
    fn a_look_and_a_progress_bar_cover_the_whole_clip_without_a_time() {
        let clip = made();
        let look = effect_from(
            &clip,
            &add("look", None, None, &["name=warm".to_string()]),
            false,
        )
        .unwrap();
        assert_eq!((look.start, look.end), (9.88, 16.12));
        assert_eq!(look.text("name"), Some("warm"));
        let bar = effect_from(&clip, &add("progress_bar", None, None, &[]), false).unwrap();
        assert_eq!((bar.start, bar.end), (9.88, 16.12));
        assert!(effect_from(&clip, &add("zoom", None, None, &[]), false).is_err());
    }

    #[test]
    fn settings_are_json_when_they_are_and_text_when_they_are_not() {
        assert_eq!(
            parse_param("emoji=fire").unwrap(),
            ("emoji".to_string(), json!("fire"))
        );
        assert_eq!(
            parse_param("focus=[0.5, 0.3]").unwrap().1,
            json!([0.5, 0.3])
        );
        assert_eq!(parse_param("scale=1.4").unwrap().1, json!(1.4));
        assert!(parse_param("nothing").is_err() && parse_param("=x").is_err());
    }

    #[test]
    fn effects_come_from_a_file_as_a_list_or_under_a_name() {
        let folder = crate::process::scratch("effects-file-in");
        let list = json!([{"kind": "flash", "start": 11.0, "end": 11.3}]);
        std::fs::write(folder.join("a.json"), list.to_string()).unwrap();
        std::fs::write(folder.join("b.json"), json!({"effects": list}).to_string()).unwrap();
        for name in ["a.json", "b.json"] {
            let effects = read_effects(&folder.join(name)).unwrap();
            assert_eq!(
                (effects[0].kind, effects[0].strength),
                (EffectKind::Flash, 0.5)
            );
        }
        std::fs::write(folder.join("c.json"), "[{\"kind\": \"sparkle\"}]").unwrap();
        assert!(read_effects(&folder.join("c.json")).is_err());
    }

    fn manifest() -> Manifest {
        serde_json::from_value(json!({
            "info": {"key": "x", "kind": "link", "origin": "https://example.com/x", "title": "x", "channel": null, "duration": 100.0,
                     "width": 1920, "height": 1080, "fps": 25.0, "chapters": [], "has_captions": false, "language": null},
            "audio": null, "speech": "speech.wav", "sections": []
        }))
        .unwrap()
    }

    #[test]
    fn effects_are_added_listed_looked_cut_and_undone_on_the_clip_file() {
        let folder = crate::process::scratch("effects-run");
        std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER)).unwrap();
        let file = folder.join(clips::CLIPS_FOLDER).join("1-test.json");
        clips::save(&file, &made()).unwrap();
        let home = folder.join("home");
        let step = |action: Action, source_clock: bool| {
            run(
                &home,
                &folder,
                &manifest(),
                &Options {
                    clip: Some("1-"),
                    source_clock,
                    ..Default::default()
                },
                &action,
                &mut |_| {},
            )
            .unwrap()
        };
        let none: [String; 0] = [];
        let add = |kind, from, to| {
            Action::Add(Add {
                kind,
                from,
                to,
                strength: Some(0.8),
                params: &none,
            })
        };

        // Seconds into the clip: 2.4 is 15.0 of the source.
        let done = step(add("zoom", Some(2.4), Some(3.0)), false);
        assert_eq!(done[0].effects.len(), 1);
        let (from, to) = (
            done[0].effects[0].from.unwrap(),
            done[0].effects[0].to.unwrap(),
        );
        assert!(
            (from - 2.4).abs() < 1e-6 && (to - 3.0).abs() < 1e-6,
            "{from} {to}"
        );
        step(Action::Look(Some("warm")), false);
        assert_eq!(clips::load(&file).unwrap().effects.len(), 2);

        // A cut before the zoom moves it up on the clip's clock and keeps it on the same picture.
        let done = step(
            Action::Cut {
                from: 0.7,
                to: 1.2,
                reason: CutReason::Hand,
            },
            false,
        );
        let zoom = done[0]
            .effects
            .iter()
            .find(|listed| listed.effect.kind == EffectKind::Zoom)
            .unwrap();
        assert!((zoom.from.unwrap() - 1.9).abs() < 1e-6, "{:?}", zoom.from);
        assert_eq!(clips::load(&file).unwrap().kept.len(), 4);

        // Undo takes back the cut, then the look.
        step(Action::Undo, false);
        assert_eq!(clips::load(&file).unwrap().kept.len(), 3);
        step(Action::Undo, false);
        assert_eq!(clips::load(&file).unwrap().effects.len(), 1);
        step(Action::Remove(1), false);
        assert!(clips::load(&file).unwrap().effects.is_empty());
        // Undo takes back the removal, and then the zoom's adding, which brings the file back to how it was made.
        step(Action::Undo, false);
        assert_eq!(clips::load(&file).unwrap().effects.len(), 1);
        step(Action::Undo, false);
        assert_eq!(clips::load(&file).unwrap(), made());
        let error = run(
            &home,
            &folder,
            &manifest(),
            &Options {
                clip: Some("1-"),
                source_clock: false,
                ..Default::default()
            },
            &Action::Undo,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(Problem::of(&error).code, Code::BadInput);
    }

    const MARK: u64 = 999;

    /// Puts a mark in the clip's caption list, so that a later drawing shows itself by taking it away.
    fn mark(folder: &Path, clip: &ClipFile) {
        let list = folder
            .join(captions::CAPTIONS_FOLDER)
            .join(&clip.id)
            .join("list.json");
        let mut value: Value = paths::read_json(&list).unwrap();
        value["images"] = MARK.into();
        std::fs::write(list, value.to_string()).unwrap();
    }

    /// Whether the clip's caption list still has the mark, and whether the pictures are current for the clip.
    fn marked(folder: &Path, clip: &ClipFile) -> (bool, bool) {
        let list: Value = paths::read_json(
            &folder
                .join(captions::CAPTIONS_FOLDER)
                .join(&clip.id)
                .join("list.json"),
        )
        .unwrap();
        (
            list["images"].as_u64() == Some(MARK),
            captions::current(folder, clip, None, Some(25)),
        )
    }

    #[test]
    fn taking_emphasis_and_stickers_off_draws_the_captions_again_whatever_took_them_off() {
        if crate::tools::find("node").is_none()
            || !crate::tools::captions_dir().is_some_and(|dir| dir.join("node_modules").is_dir())
        {
            return;
        }
        let folder = crate::process::scratch("effects-redraw");
        let home = folder.join("home");
        std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER)).unwrap();
        let file = folder.join(clips::CLIPS_FOLDER).join("1-test.json");
        let plain = captions::tests::planned();
        let mut with = plain.clone();
        with.add_effect(Effect::new(EffectKind::Sticker, 11.0, 12.0).with("emoji", json!("fire")))
            .unwrap();
        let draw = |clip: &ClipFile| {
            clips::save(&file, clip).unwrap();
            captions::run(
                &home,
                &folder,
                &[file.clone()],
                &captions::Options {
                    content_type: "podcast",
                    style: None,
                    fps: Some(25),
                    cancel: None,
                },
                &mut |_| {},
            )
            .unwrap();
            mark(&folder, clip);
        };
        let step = |action: Action| {
            let done = run(
                &home,
                &folder,
                &manifest(),
                &Options {
                    clip: Some("1-"),
                    source_clock: true,
                    ..Default::default()
                },
                &action,
                &mut |_| {},
            )
            .unwrap();
            done[0].redrawn
        };

        // Every drawing says what it was drawn from.
        draw(&plain);
        assert_eq!(marked(&folder, &plain), (true, true));
        assert!(!marked(&folder, &with).1);

        // A sticker added: drawn again (the mark is gone, and the pictures are those of the clip with the sticker). Undone: again.
        let sticker = ["emoji=fire".to_string()];
        let add = Action::Add(Add {
            kind: "sticker",
            from: Some(11.0),
            to: Some(12.0),
            strength: None,
            params: &sticker,
        });
        assert!(step(add));
        let added = clips::load(&file).unwrap();
        assert_eq!(added.effects, with.effects);
        assert_eq!(marked(&folder, &added), (false, true));
        mark(&folder, &added);
        assert!(step(Action::Undo));
        assert_eq!(marked(&folder, &plain), (false, true));

        // Pictures of a clip with a sticker, and a clip file that has none any more (put back by hand, or by another program): clearing
        // the effects, though there are none to clear, finds that the pictures are not the clip's and draws them again.
        draw(&with);
        clips::save(&file, &plain).unwrap();
        assert_eq!(marked(&folder, &plain), (true, false));
        assert!(step(Action::Clear));
        assert_eq!(marked(&folder, &plain), (false, true));

        // Looking at the effects changes nothing, and pictures that are current are left alone.
        mark(&folder, &plain);
        assert!(!step(Action::List) && !step(Action::Clear));
        assert_eq!(marked(&folder, &plain), (true, true));
    }

    #[test]
    fn an_effect_a_cut_ran_into_is_listed_clamped_to_what_is_kept_and_cut_out_when_too_little_is_left(
    ) {
        let folder = crate::process::scratch("effects-clamp");
        std::fs::create_dir_all(folder.join(clips::CLIPS_FOLDER)).unwrap();
        let file = folder.join(clips::CLIPS_FOLDER).join("1-test.json");
        let mut clip = made();
        // Kept 9.88-10.42, 10.88-12.62 and 14.88-16.12.
        for (kind, start, end) in [
            (EffectKind::Zoom, 11.0, 13.5),
            (EffectKind::Look, 12.5, 14.0),
            (EffectKind::Flash, 13.0, 14.5),
            (EffectKind::Shake, 11.0, 11.4),
        ] {
            let effect = Effect::new(kind, start, end);
            clip.add_effect(if kind == EffectKind::Look {
                effect.with("name", json!("warm"))
            } else {
                effect
            })
            .unwrap();
        }
        clips::save(&file, &clip).unwrap();
        let listed = listing(&clips::load(&file).unwrap());
        let at = |kind: EffectKind| {
            let found = listed.iter().find(|one| one.effect.kind == kind).unwrap();
            (found.from, found.to)
        };
        let (from, to) = at(EffectKind::Zoom);
        // The zoom ends where the picture before the cut ends (12.62 is 2.28 seconds into the clip), and is not "cut out".
        assert!(
            (from.unwrap() - 0.66).abs() < 1e-9 && (to.unwrap() - 2.28).abs() < 1e-9,
            "{from:?} {to:?}"
        );
        // 0.12 seconds of the look is left, and nothing of the flash.
        assert_eq!(at(EffectKind::Look), (None, None));
        assert_eq!(at(EffectKind::Flash), (None, None));
        // A short one that no cut touched stays.
        assert!(at(EffectKind::Shake).0.is_some());
    }

    #[test]
    fn in_a_clip_put_in_another_order_a_stretch_of_the_clip_still_becomes_one_of_the_video_and_cuts_still_work() {
        // Kept, as they play: 14.88-16.12 (1.24 s), then 9.88-10.42 and 10.88-12.62.
        let mut clip = made();
        clip.kept.rotate_right(1);
        clip.cuts.rotate_right(1);
        // Inside one part it is that part's; the whole clip is the whole of what it uses; over the move back it stops where the video goes back.
        assert_eq!(to_source(&clip, 0.2, 1.0), (15.08, 15.88));
        assert_eq!(to_source(&clip, 0.0, clip.seconds()), (9.88, 16.12));
        assert_eq!(to_source(&clip, 0.5, 2.0), (15.38, 16.12));
        // A cut before the earliest part of the video (the join back) has room to move in, and nothing panics.
        clip.cut_range(9.88, 10.1, CutReason::Hand).unwrap();
        clip.cut_range(11.4, 11.8, CutReason::Hand).unwrap();
        assert_eq!(clip.kept.len(), 4);
        assert_eq!(clips::check(&clip).err().map(|problem| problem.to_string()), None);
    }
}
