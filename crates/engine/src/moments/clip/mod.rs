//! The moments of one clip: a timeline of what happens in it, for the later phases (automatic effects, cutting dead air,
//! music, the chat editor) to work from.
//!
//! Each moment has a start and an end (seconds of the source video, like everything in a clip file), a kind, how strong it
//! is from 0 to 1, and when it is about one person's face, which one and where it is. The kinds:
//!
//! - `speaker`: who talks when, from the layouts' speaker finder;
//! - `expression`: a face that smiles, is surprised, raises its eyebrows or moves its head a lot ([`expression`]);
//! - `laugh` and `loud`: bursts of laughter, and sound much louder than the talk ([`sound`]);
//! - `emphasis`: stressed words and phrases ([`words`]);
//! - `dead_air`: pauses with nothing said, and fillers ([`words`]).
//!
//! Faces are not looked at again: the outline of each face is saved with the layouts' scan of the clip, which is read here
//! (and made, if it is not there yet). The sound is read from the speech copy of the video. Nothing asks a model anything.
//! The moments are saved in `clip-moments/<clip>.json` in the video's work folder and made again only when what they
//! are made from changes.

mod expression;
pub mod run;
mod series;
mod settings;
mod sound;
mod talk;
mod words;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::clips::{ClipFile, Rules, Span};
use crate::layouts::blend::Blend;
use crate::layouts::look::Look;
use crate::layouts::plan::{position_name, FACECAM_LAYOUT};
use crate::layouts::scan::Scan;
use crate::layouts::settings as layout_settings;
use crate::layouts::speaker::Spoken;
use crate::layouts::tracks::{self, Person, Point};
use crate::paths;
use crate::speech::plain;
use settings::Settings;
use sound::Loudness;
use words::{Marks, Said};

/// The folder of a video's work folder that holds the moment files of its clips.
pub const FOLDER: &str = "clip-moments";
/// The format of the file. A file with a higher number was made by a newer Clipkit and is made again.
pub const VERSION: u32 = 1;
/// Raised whenever the way moments are found changes, so that files made the old way are made again.
const METHOD: u32 = 1;
/// A moment this close outside a kept part of the clip still counts as inside it.
const EDGE: f64 = 0.05;
/// Seconds either side of a word that count as the word when asking whether a stretch is speech.
const WORD_SLACK: f64 = 0.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Speaker,
    Expression,
    Laugh,
    Loud,
    Emphasis,
    DeadAir,
}

/// The kinds, as they are written in the moments file.
pub const KINDS: [&str; 6] = [
    "speaker",
    "expression",
    "laugh",
    "loud",
    "emphasis",
    "dead_air",
];

/// The face a moment is about.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaceRef {
    /// Which of the people in the shot, counted from 0 from the left.
    pub person: usize,
    /// How many people there are in the shot.
    pub people: usize,
    /// "left", "right" or "middle" with two or three people, else "person 3" and so on.
    pub name: String,
    /// The middle of the face and its height, as shares of the picture's width and height.
    pub x: f32,
    pub y: f32,
    pub size: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// Seconds of the source video. Both are in a kept part of the clip; a moment that runs across a cut has the cut inside it
    /// (see [`crate::clips::Timeline`] for the clip's own clock).
    pub start: f64,
    pub end: f64,
    pub kind: Kind,
    /// From 0 to 1.
    pub strength: f32,
    /// What kind of expression, or of dead air: "smile", "surprise", "eyebrows up", "head movement"; "silence", "no talk", "filler".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub face: Option<FaceRef>,
    /// Why, in plain words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipMoments {
    pub version: u32,
    pub clip: String,
    /// A code (16 hexadecimal digits) that changes whenever anything the moments are made from does. They are made again when it does.
    pub made_from: String,
    /// In the order they start.
    pub moments: Vec<Moment>,
}

/// What the moments of a clip are found from.
pub struct Inputs<'a> {
    pub home: &'a Path,
    pub clip: &'a ClipFile,
    /// The layouts' scan of the clip, with the faces in it.
    pub scan: &'a Scan,
    /// The speech copy of the video's sound.
    pub speech: &'a Path,
    /// "podcast" or "gaming": it picks the word list.
    pub content_type: &'a str,
}

/// The moments of a clip, read from `folder` when they were made from the same things, and otherwise found and saved there.
pub fn find(folder: &Path, inputs: &Inputs) -> Result<(PathBuf, ClipMoments)> {
    let began = Instant::now();
    let clip = inputs.clip;
    let settings = Settings::load(inputs.home)?;
    let rules = Rules::load(inputs.home, &clip.video.language, inputs.content_type)?;
    let exclamations = crate::moments::settings::phrases(
        inputs.home,
        &clip.video.language,
        Some(inputs.content_type),
    )?
    .unwrap_or_default();
    let made_from = format!(
        "{:016x}",
        crate::intake::fnv1a(
            json!([
                METHOD,
                inputs.scan.key,
                clip.kept,
                clip.words,
                clip.scorecard.as_ref().map(|card| &card.punchlines),
                clip.captions.keywords,
                settings,
                exclamations,
                rules.fillers,
                rules.settings.longest_pause,
            ])
            .to_string()
            .as_bytes(),
        )
    );
    let file = folder.join(FOLDER).join(format!("{}.json", clip.id));
    if let Some(saved) = paths::read_json::<ClipMoments>(&file)
        .filter(|saved| saved.version == VERSION && saved.made_from == made_from)
    {
        return Ok((file, saved));
    }
    let layout = layout_settings::Settings::load(inputs.home)?;
    let marks = Marks {
        exclamations,
        punchlines: clip
            .scorecard
            .iter()
            .flat_map(|card| &card.punchlines)
            .map(|punchline| (punchline.start, punchline.end))
            .collect(),
        keywords: clip
            .captions
            .keywords
            .iter()
            .map(|word| plain(word))
            .collect(),
    };
    let (from, to) = clip.extent();
    let mut found: Vec<Moment> = Vec::new();

    let heard = Instant::now();
    let loudness = Loudness::read(inputs.speech, from, to)?;
    let levels = loudness.levels();
    let sound_secs = crate::logging::secs(heard.elapsed());
    let said = said_words(clip);
    let spoken = |start: f64, end: f64| spoken_share(&clip.words, start, end);
    let laughs = loudness.laughter(levels, &spoken, &settings.sound.laugh);
    let louds = loudness.loud(levels, &settings.sound.loud);
    // Bursts that are not sure enough alone are kept to be joined to a smiling face.
    let maybe = loudness.laughter(
        levels,
        &spoken,
        &settings.sound.laugh.with_a_face(&settings.sound.with_face),
    );
    for &(start, end, strength) in &louds {
        let peak = loudness
            .peak(start, end)
            .map_or(0.0, |peak| peak - levels.talk);
        found.push(plain_moment(
            Kind::Loud,
            start,
            end,
            strength,
            None,
            Some(format!("up to {peak:.0} dB louder than the usual talk")),
        ));
    }
    for stress in words::emphasis(&said, &loudness, &marks, &settings.emphasis) {
        found.push(plain_moment(
            Kind::Emphasis,
            stress.start,
            stress.end,
            stress.strength,
            None,
            Some(stress.reasons.join(", ")),
        ));
    }
    let overlaps_sound = |start: f64, end: f64| {
        laughs
            .iter()
            .chain(&louds)
            .any(|&(from, to, _)| start < to && end > from)
    };
    for dead in words::dead_air(
        &said,
        &loudness,
        levels,
        &|text| rules.is_filler(text),
        &settings.dead_air,
    ) {
        // Where the sound goes on with a laugh or a shout, the talk is not dead.
        if dead.gap == words::Gap::NoTalk && overlaps_sound(dead.start, dead.end) {
            continue;
        }
        let (label, note) = match dead.gap {
            words::Gap::Silence => ("silence", "nothing said and hardly a sound"),
            words::Gap::NoTalk => ("no talk", "nothing said, but there is sound"),
            words::Gap::Filler => ("filler", "a filler word"),
        };
        found.push(plain_moment(
            Kind::DeadAir,
            dead.start,
            dead.end,
            dead.strength,
            Some(label),
            Some(note.to_string()),
        ));
    }

    let seen = Instant::now();
    let size = (f64::from(inputs.scan.width), f64::from(inputs.scan.height));
    let camera = camera_of(clip, inputs.scan);
    let shots: Vec<Shot> = (0..=inputs.scan.cuts.len())
        .filter_map(|shot| {
            let (span_from, span_to) = inputs.scan.shot_span(shot);
            let span = (span_from.max(from), span_to.min(to));
            (span.1 - span.0 >= settings.expression.shortest).then(|| {
                let mut people = tracks::people(inputs.scan, span.0, span.1, &layout.people);
                // Where the streamer's camera is known, the faces of the game are not people to read.
                if let Some((left, top, right, bottom)) = camera {
                    people.retain(|person| {
                        person.usual(span.0, span.1).is_some_and(|at| {
                            at.x >= left && at.x <= right && at.y >= top && at.y <= bottom
                        })
                    });
                }
                Shot { span, people }
            })
        })
        .collect();
    let face_of = |shot: &Shot, person: usize, at: &Point| FaceRef {
        person,
        people: shot.people.len(),
        name: position_name(person, shot.people.len()),
        x: round((at.x / size.0) as f32),
        y: round((at.y / size.1) as f32),
        size: round((at.height / size.1) as f32),
    };
    let all_words: Vec<Spoken> = clip
        .words
        .iter()
        .map(|word| (word.start, word.end))
        .collect();
    for shot in &shots {
        let said_here: Vec<Spoken> = all_words
            .iter()
            .copied()
            .filter(|&(start, end)| end > shot.span.0 && start < shot.span.1)
            .collect();
        for turn in talk::turns(
            &shot.people,
            &said_here,
            shot.span,
            &layout.speaker,
            &settings.alone,
        ) {
            let who = &shot.people[turn.person];
            let at = who
                .usual(turn.start, turn.end)
                .or_else(|| who.usual(f64::MIN, f64::MAX));
            let note = (shot.people.len() == 1)
                .then(|| "the only face in view, and its mouth moves".to_string());
            found.push(Moment {
                face: at.as_ref().map(|at| face_of(shot, turn.person, at)),
                ..plain_moment(
                    Kind::Speaker,
                    turn.start,
                    turn.end,
                    turn.strength,
                    None,
                    note,
                )
            });
        }
    }
    for (shot, person, shown) in expressions(&shots, &settings.expression) {
        found.push(Moment {
            face: Some(face_of(&shots[shot], person, &shown.at)),
            ..plain_moment(
                Kind::Expression,
                shown.start,
                shown.end,
                shown.strength,
                Some(shown.label.name()),
                None,
            )
        });
    }
    // A face that smiles (or laughs, which has its jaw open) is what bursts of laughter need to be taken for a laugh.
    let faces: Vec<Moment> = found
        .iter()
        .filter(|moment| {
            moment.kind == Kind::Expression
                && [Some("smile"), Some(expression::Label::Laughing.name())]
                    .contains(&moment.label.as_deref())
        })
        .cloned()
        .collect();
    // A laughing face is not reported by itself: a shouting face looks much like it. It only makes a laugh of bursts.
    found.retain(|moment| moment.label.as_deref() != Some(expression::Label::Laughing.name()));
    found.extend(laughs_of(
        &laughs,
        &maybe,
        &faces,
        &settings.sound.with_face,
    ));
    let faces_secs = crate::logging::secs(seen.elapsed());

    let moments = trimmed(found, &clip.kept);
    let made = ClipMoments {
        version: VERSION,
        clip: clip.id.clone(),
        made_from,
        moments,
    };
    paths::write_atomic(&file, &serde_json::to_string_pretty(&made)?)?;
    tracing::info!(
        clip = clip.id,
        moments = made.moments.len(),
        sound_secs,
        faces_secs,
        secs = crate::logging::secs(began.elapsed()),
        "clip moments found"
    );
    Ok((file, made))
}

/// The streamer's camera as the layouts found or were told it, as left, top, right and bottom in pixels of the scan; `None` when
/// the clip has none (a podcast).
fn camera_of(clip: &ClipFile, scan: &Scan) -> Option<(f64, f64, f64, f64)> {
    let settings = clip.layout_settings.get(FACECAM_LAYOUT)?;
    let rect: crate::clips::Rect = serde_json::from_value(settings.get("facecam")?.clone()).ok()?;
    let to_scan = f64::from(scan.width) / f64::from(clip.video.width.max(1));
    Some((
        f64::from(rect.x) * to_scan,
        f64::from(rect.y) * to_scan,
        f64::from(rect.x + rect.width) * to_scan,
        f64::from(rect.y + rect.height) * to_scan,
    ))
}

/// One camera shot of the clip, with the people in it.
struct Shot {
    span: (f64, f64),
    people: Vec<Person>,
}

/// What every face in the shots shows: the shot and the person (counted from the left) it was in, and the stretch.
/// A person is followed from shot to shot by where their face is, and read against all their shots together.
fn expressions(
    shots: &[Shot],
    rules: &settings::Expression,
) -> Vec<(usize, usize, expression::Found)> {
    let mut pools: Vec<Vec<(usize, usize, Point)>> = Vec::new();
    for (at, shot) in shots.iter().enumerate() {
        for (number, person) in shot.people.iter().enumerate() {
            let Some(usual) = person.usual(shot.span.0, shot.span.1) else {
                continue;
            };
            match pools
                .iter_mut()
                .find(|pool| expression::same_face(&pool[0].2, &usual, rules))
            {
                Some(pool) => pool.push((at, number, usual)),
                None => pools.push(vec![(at, number, usual)]),
            }
        }
    }
    let mut found = Vec::new();
    for pool in pools {
        let looks: Vec<Vec<(Point, Look, Option<Blend>)>> = pool
            .iter()
            .map(|&(at, number, _)| {
                let (from, to) = shots[at].span;
                shots[at].people[number]
                    .looks
                    .iter()
                    .filter(|(point, _, _)| point.t >= from && point.t < to)
                    .copied()
                    .collect()
            })
            .collect();
        let looks: Vec<&[(Point, Look, Option<Blend>)]> = looks.iter().map(Vec::as_slice).collect();
        for (&(shot, person, _), list) in pool.iter().zip(expression::find(&looks, rules)) {
            found.extend(list.into_iter().map(|shown| (shot, person, shown)));
        }
    }
    found
}

/// The laughs: each run of bursts of laughter that is sure enough alone, and each of the runs that are less sure when a laughing
/// face is there too (then its strength is from the sound and the face together, and the face is the moment's). A strong
/// laugh with a smiling face is stronger and says so.
fn laughs_of(
    sure: &[(f64, f64, f32)],
    maybe: &[(f64, f64, f32)],
    faces: &[Moment],
    rules: &settings::WithFace,
) -> Vec<Moment> {
    let face_in = |start: f64, end: f64| {
        faces
            .iter()
            .filter(|face| start < face.end && end > face.start)
            .max_by(|a, b| a.strength.total_cmp(&b.strength))
    };
    let joined = |start: f64, end: f64, strength: f32, face: &Moment| Moment {
        face: face.face.clone(),
        ..plain_moment(
            Kind::Laugh,
            start,
            end,
            (rules.base + rules.sound * strength + rules.face * face.strength).min(1.0),
            None,
            Some("bursts of laughter and a smiling face".to_string()),
        )
    };
    let mut laughs: Vec<Moment> = sure
        .iter()
        .map(|&(start, end, strength)| match face_in(start, end) {
            Some(face) => joined(start, end, strength.max(rules.sure_as), face),
            None => plain_moment(
                Kind::Laugh,
                start,
                end,
                strength,
                None,
                Some("bursts of laughter".to_string()),
            ),
        })
        .collect();
    for &(start, end, strength) in maybe {
        let already = sure.iter().any(|&(from, to, _)| start < to && end > from);
        if let (false, Some(face)) = (already, face_in(start, end)) {
            laughs.push(joined(start, end, strength, face));
        }
    }
    laughs
}

/// A moment of no particular face.
fn plain_moment(
    kind: Kind,
    start: f64,
    end: f64,
    strength: f32,
    label: Option<&str>,
    note: Option<String>,
) -> Moment {
    Moment {
        start,
        end,
        kind,
        strength,
        label: label.map(str::to_string),
        face: None,
        note,
    }
}

fn round(value: f32) -> f32 {
    (value * 100.0).round() / 100.0
}

/// The words of the clip that are kept (not in a part that was cut out), with the kept part each is in.
fn said_words(clip: &ClipFile) -> Vec<Said<'_>> {
    clip.words
        .iter()
        .filter_map(|word| {
            let part = clip
                .kept
                .iter()
                .position(|span| word.start >= span.start - EDGE && word.end <= span.end + EDGE)?;
            Some(Said { word, part })
        })
        .collect()
}

/// How much of `start` to `end` is covered by words, from 0 to 1. A word is counted a little longer than it is timed, since
/// the speech model's times are only about right.
fn spoken_share(words: &[crate::clips::ClipWord], start: f64, end: f64) -> f32 {
    let mut covered = 0.0;
    let mut reached = start;
    for word in words {
        let (from, to) = (
            (word.start - WORD_SLACK).max(reached),
            (word.end + WORD_SLACK).min(end),
        );
        if to > from {
            covered += to - from;
            reached = to;
        }
    }
    ((covered / (end - start).max(1e-6)) as f32).clamp(0.0, 1.0)
}

/// The moments cut to the parts of the clip that are kept, in the order they start, with times to the millisecond and
/// strengths to the hundredth. A moment that lies wholly in what was cut out is dropped; one that begins or ends in a cut is moved to the edge of the part
/// it reaches.
fn trimmed(moments: Vec<Moment>, kept: &[Span]) -> Vec<Moment> {
    let mut inside: Vec<Moment> = moments
        .into_iter()
        .filter_map(|mut moment| {
            let reached: Vec<Span> = kept.iter().copied().filter(|span| moment.start < span.end && moment.end > span.start).collect();
            if reached.is_empty() {
                return None;
            }
            let (from, to) = crate::clips::extent(&reached);
            moment.start = moment.start.max(from);
            moment.end = moment.end.min(to);
            moment.start = (moment.start * 1000.0).round() / 1000.0;
            moment.end = (moment.end * 1000.0).round() / 1000.0;
            moment.strength = round(moment.strength.clamp(0.0, 1.0));
            (moment.end > moment.start).then_some(moment)
        })
        .collect();
    inside.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.end.total_cmp(&b.end)));
    inside
}

/// The words of `clip` the speaker says louder than the talk round them, each with how strongly, from the sound alone.
pub(crate) fn stresses(home: &Path, speech: &Path, clip: &ClipFile) -> Result<Vec<(String, f32)>> {
    let settings = settings::Settings::load(home)?;
    let (from, to) = clip.extent();
    let loudness = Loudness::read(speech, from, to)?;
    let said = said_words(clip);
    let found = words::emphasis(&said, &loudness, &words::Marks::default(), &settings.emphasis);
    Ok(found
        .iter()
        .filter(|stress| stress.reasons.contains(&"louder"))
        .flat_map(|stress| said.iter().filter(|one| one.word.start >= stress.start - 1e-6 && one.word.end <= stress.end + 1e-6).map(|one| (one.word.text.clone(), stress.strength)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layouts::look::Look;

    fn face_moment(start: f64, end: f64, strength: f32) -> Moment {
        plain_moment(
            Kind::Expression,
            start,
            end,
            strength,
            Some("laughing"),
            None,
        )
    }

    #[test]
    fn bursts_that_are_not_sure_alone_are_a_laugh_when_a_laughing_face_is_there_too() {
        let rules = Settings::load(&std::env::temp_dir().join("clipkit-test-no-settings-here"))
            .unwrap()
            .sound
            .with_face;
        let sure = [(10.0, 12.0, 0.5)];
        let maybe = [(10.1, 12.1, 0.5), (20.0, 21.0, 0.1), (30.0, 31.0, 0.1)];
        let faces = [face_moment(20.2, 21.5, 0.9)];
        let laughs = laughs_of(&sure, &maybe, &faces, &rules);
        // The sure one stays (once); the one with a face is joined; the one with nothing else is not a laugh.
        let times: Vec<(f64, f64)> = laughs
            .iter()
            .map(|laugh| (laugh.start, laugh.end))
            .collect();
        assert_eq!(times, [(10.0, 12.0), (20.0, 21.0)]);
        assert!(laughs[1].strength > 0.5 && laughs[1].note.as_deref().unwrap().contains("face"));
        // A sure laugh that has a smiling face is stronger and has the face.
        let with = laughs_of(&sure, &[], &[face_moment(10.5, 11.0, 1.0)], &rules);
        assert!(with[0].strength > 0.5 && with[0].note.as_deref().unwrap().contains("face"));
        let without = laughs_of(&sure, &[], &[], &rules);
        assert_eq!(without[0].strength, 0.5);
    }

    fn moment(start: f64, end: f64) -> Moment {
        plain_moment(Kind::Loud, start, end, 0.5, None, None)
    }

    #[test]
    fn moments_are_cut_to_the_kept_parts_and_one_in_a_cut_is_dropped() {
        let kept = [
            Span {
                start: 10.0,
                end: 20.0,
            },
            Span {
                start: 25.0,
                end: 30.0,
            },
        ];
        let found = trimmed(
            vec![
                moment(26.0, 27.0),
                moment(8.0, 12.0),
                moment(21.0, 24.0),
                moment(18.0, 27.0),
            ],
            &kept,
        );
        let times: Vec<(f64, f64)> = found
            .iter()
            .map(|moment| (moment.start, moment.end))
            .collect();
        assert_eq!(times, [(10.0, 12.0), (18.0, 27.0), (26.0, 27.0)]);
    }

    #[test]
    fn the_share_of_a_stretch_that_is_words_is_between_nothing_and_all() {
        let word = |start, end| crate::clips::ClipWord {
            text: "x".into(),
            start,
            end,
            confidence: 1.0,
            fix: None,
        };
        let words = [word(1.0, 2.0), word(2.5, 3.0)];
        // 1.0 to 2.0 and 2.5 to 3.0 are words; a tenth of a second either side counts too.
        assert!((spoken_share(&words, 1.0, 3.0) - 0.85).abs() < 1e-6);
        assert_eq!(spoken_share(&words, 5.0, 6.0), 0.0);
        assert!((spoken_share(&words, 0.0, 10.0) - 0.19).abs() < 1e-6);
    }

    #[test]
    fn a_moment_is_saved_with_only_what_it_has() {
        let text = serde_json::to_string(&moment(1.0, 2.0)).unwrap();
        assert_eq!(
            text,
            r#"{"start":1.0,"end":2.0,"kind":"loud","strength":0.5}"#
        );
        let kinds = serde_json::to_string(&[Kind::Speaker, Kind::DeadAir]).unwrap();
        assert_eq!(kinds, r#"["speaker","dead_air"]"#);
    }

    /// A scan of 9 to 17 seconds with one face that does not move; from 11 to 12.2 it smiles.
    fn scan_with_a_smile() -> Scan {
        use crate::layouts::scan::{Face, Key, Sample};
        let samples = (0..40)
            .map(|at| {
                let t = 9.0 + at as f64 * 0.2;
                let shake = if at % 2 == 0 { 0.005 } else { -0.005 };
                let smiling = (11.0..12.2).contains(&t);
                let look = Look {
                    open: 0.1 + shake,
                    wide: 0.85 + shake + if smiling { 0.25 } else { 0.0 },
                    lift: 0.1 + shake + if smiling { 0.15 } else { 0.0 },
                    brow: 0.3 + shake,
                    eyes: 0.4,
                    roll: 0.0,
                    yaw: 0.1,
                    pitch: 0.7,
                };
                let face = Face {
                    x: 800.0,
                    y: 200.0,
                    width: 300.0,
                    height: 400.0,
                    score: 1.0,
                    mouth: Some(0.4),
                    look: Some(look),
                    blend: None,
                };
                Sample {
                    t,
                    faces: vec![face],
                    tone: String::new(),
                    texts: None,
                }
            })
            .collect();
        Scan {
            key: Key {
                version: 3,
                file: "part".into(),
                from: 9.0,
                to: 17.0,
                settings: 0,
            },
            from: 9.0,
            to: 17.0,
            width: 1920,
            height: 1080,
            cuts: Vec::new(),
            samples,
            overlays: Vec::new(),
        }
    }

    /// Eight seconds of sound at 16 kHz in a WAV file: a tone, louder from 13 to 14 seconds.
    fn sound_file(name: &str) -> PathBuf {
        let samples: Vec<i16> = (0..8 * 16_000)
            .map(|at| {
                let t = 9.0 + at as f64 / 16_000.0;
                let level = if (13.0..14.0).contains(&t) { 0.5 } else { 0.05 };
                ((t * 2.0 * std::f64::consts::PI * 220.0).sin() * level * 32_000.0) as i16
            })
            .collect();
        let mut bytes = Vec::new();
        let data = (samples.len() * 2) as u32;
        bytes.extend(b"RIFF");
        bytes.extend((36 + data).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend([1, 0, 1, 0]);
        bytes.extend(16_000u32.to_le_bytes());
        bytes.extend(32_000u32.to_le_bytes());
        bytes.extend([2, 0, 16, 0]);
        bytes.extend(b"data");
        bytes.extend(data.to_le_bytes());
        samples
            .iter()
            .for_each(|sample| bytes.extend(sample.to_le_bytes()));
        let file = crate::process::scratch(name).join("speech.wav");
        std::fs::write(&file, bytes).unwrap();
        file
    }

    #[test]
    fn the_moments_of_a_clip_are_found_saved_and_read_back_until_something_they_are_made_from_changes(
    ) {
        if crate::intake::media::tool("ffmpeg").is_err() {
            return;
        }
        let home = crate::process::scratch("clip-moments-home");
        let folder = crate::process::scratch("clip-moments-folder");
        // The clip's own times are 9.88 to 16.12; its sound file starts at 9, so the file is read from the clip's start.
        let mut clip = crate::clips::tests::made();
        let scan = scan_with_a_smile();
        let speech = sound_file("clip-moments-sound");
        fn inputs<'a>(
            home: &'a Path,
            clip: &'a ClipFile,
            scan: &'a Scan,
            speech: &'a Path,
        ) -> Inputs<'a> {
            Inputs {
                home,
                clip,
                scan,
                speech,
                content_type: "podcast",
            }
        }
        let (file, found) = find(&folder, &inputs(&home, &clip, &scan, &speech)).unwrap();
        assert_eq!(file, folder.join(FOLDER).join(format!("{}.json", clip.id)));
        let smile = found
            .moments
            .iter()
            .find(|moment| moment.kind == Kind::Expression)
            .unwrap_or_else(|| panic!("no smile in {found:?}"));
        assert_eq!(smile.label.as_deref(), Some("smile"));
        assert!(smile.start >= 10.88 && smile.end <= 12.62, "{smile:?}");
        let face = smile.face.as_ref().unwrap();
        assert_eq!((face.person, face.people, face.x), (0, 1, 0.49));
        assert!(found
            .moments
            .iter()
            .any(|moment| moment.kind == Kind::Speaker));
        // The punchline the picking marked (12.0 to 12.5) is a stressed phrase.
        assert!(found
            .moments
            .iter()
            .any(|moment| moment.kind == Kind::Emphasis
                && moment.start >= 12.0
                && moment.end <= 12.5));
        // Every moment starts and ends in a kept part of the clip, and they are in the order they start.
        let kept = |time: f64| {
            clip.kept
                .iter()
                .any(|span| time >= span.start - 1e-3 && time <= span.end + 1e-3)
        };
        assert!(found
            .moments
            .iter()
            .all(|moment| kept(moment.start) && kept(moment.end)));
        assert!(found
            .moments
            .windows(2)
            .all(|pair| pair[0].start <= pair[1].start));

        // The file is what was found, and asking again reads it.
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(serde_json::from_str::<ClipMoments>(&text).unwrap(), found);
        assert!(text.contains("\"version\": 1") && text.contains("\"kind\": \"expression\""));
        std::fs::write(&file, text.replace("\"smile\"", "\"grin\"")).unwrap();
        let (_, again) = find(&folder, &inputs(&home, &clip, &scan, &speech)).unwrap();
        assert!(again
            .moments
            .iter()
            .any(|moment| moment.label.as_deref() == Some("grin")));
        // A change to the words makes them again.
        clip.words[0].text = "Changed".into();
        let (_, remade) = find(&folder, &inputs(&home, &clip, &scan, &speech)).unwrap();
        assert!(remade
            .moments
            .iter()
            .any(|moment| moment.label.as_deref() == Some("smile")));
        assert_ne!(remade.made_from, found.made_from);
    }
}
