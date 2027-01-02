//! The scan: one pass over a clip's part of the video for camera cuts and
//! faces, saved in the video's work folder so that it is done once.
//!
//! Faces are looked for about five times a second, and for each face the
//! scan also notes how much its mouth moved since the last look, which is what
//! tells who is talking. Times are seconds of the source video.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::backdrop;
use super::blend::{Blend, Blender, Prepared};
use super::cuts::{self, THUMB_HEIGHT, THUMB_LEN, THUMB_WIDTH};
use super::faces::{Detection, Faces};
use super::frames::{self, Rgb};
use super::look::Look;
use super::overlays::{self, Overlay, Watcher};
use super::settings::Settings;
use crate::export::size::picture_for;
use crate::intake::{media, Manifest, Section};
#[cfg(test)]
use crate::intake::{Kind, VideoInfo};
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process::stream_chunks;

/// The folder of a video's work folder that holds the saved scans.
pub const SCANS_FOLDER: &str = "layout-scans";
/// Goes up when the scan changes in a way that makes saved ones stale.
const VERSION: u32 = 6;
/// How long a scan of one clip may take.
pub(super) const SCAN_TIME: Duration = Duration::from_secs(1800);
/// The grid a mouth is compared on.
const MOUTH_COLUMNS: usize = 24;
const MOUTH_ROWS: usize = 12;
/// The expression networks read this many faces at a time, on several threads.
const EXPRESSION_BATCH: usize = 48;

/// A face seen at one moment, in pixels of the source video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Face {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub score: f32,
    /// How much the mouth changed since the last look, when the same face was seen then. About 0 for a still mouth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mouth: Option<f32>,
    /// What the face's outline says about its expression, when Vision found it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    /// How the face moves, from the expression networks, at the looks they were asked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<Blend>,
}

impl Face {
    pub fn centre(&self) -> (f64, f64) {
        (
            f64::from(self.x + self.width / 2.0),
            f64::from(self.y + self.height / 2.0),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub t: f64,
    pub faces: Vec<Face>,
    /// The colours of the look's picture, in a coarse grid ([`super::backdrop::tone_of`]).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tone: String,
    /// The lines of text burned into the picture at this look, in pixels of the video; `None` at a look that was not read for text
    /// (it is read about once a second, and only where Vision can do it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texts: Option<Vec<TextBox>>,
}

/// A line of text that is part of the picture (a show's own captions, a countdown, a pop-up), in pixels of the video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextBox {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub words: u32,
}

/// What a saved scan was made from; it is used again only when this is the same.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub version: u32,
    pub file: String,
    pub from: f64,
    pub to: f64,
    pub settings: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Scan {
    pub key: Key,
    /// The first and last second of the video that were scanned.
    pub from: f64,
    pub to: f64,
    pub width: u32,
    pub height: u32,
    /// The time of the first frame of each camera shot after the first.
    pub cuts: Vec<f64>,
    pub samples: Vec<Sample>,
    /// The show's own logos and pop-ups laid over the picture, in pixels of the video.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overlays: Vec<Overlay>,
}

impl Scan {
    /// The camera shot that holds `time`: the number of cuts up to it.
    pub fn shot_at(&self, time: f64) -> usize {
        self.cuts.iter().filter(|&&cut| cut <= time + 1e-6).count()
    }

    /// The times a shot runs between, cut to the scanned stretch.
    pub fn shot_span(&self, shot: usize) -> (f64, f64) {
        let start = if shot == 0 {
            self.from
        } else {
            self.cuts[shot - 1]
        };
        let end = self.cuts.get(shot).copied().unwrap_or(self.to);
        (start, end)
    }

    /// The samples taken between `from` and `to`.
    pub fn samples_between(&self, from: f64, to: f64) -> impl Iterator<Item = &Sample> {
        self.samples
            .iter()
            .filter(move |sample| sample.t >= from && sample.t < to)
    }
}

/// The part of the downloaded video that covers `from` to `to`, and how to read it.
pub struct Part {
    pub file: PathBuf,
    /// The time in the file that is `from` in the source video.
    pub file_from: f64,
    pub name: String,
    /// The moment of the source video that plays at the file's time zero.
    pub source_start: f64,
}

/// Finds the downloaded part of the video that holds `from` to `to`: the smallest one that is tall enough for a frame
/// `frame_width` wide (the work wanted is no better for more pixels, and takes longer), or the tallest there is when none is.
pub fn part_for(
    folder: &Path,
    manifest: &Manifest,
    from: f64,
    to: f64,
    frame_width: u32,
) -> Result<Part> {
    let holds = |section: &&Section| section.start <= from + 0.001 && section.end >= to - 0.001;
    let mut held: Vec<&Section> = manifest
        .sections
        .iter()
        .filter(holds)
        .filter(|section| folder.join(&section.file).is_file())
        .collect();
    // Among parts fetched at the same height, the one with a floor is the taller picture.
    held.sort_by_key(|section| (section.max_height, Reverse(section.min_height)));
    let want = picture_for(&manifest.info, frame_width);
    let section = held
        .iter()
        .find(|section| section.meets(want))
        .or(held.last());
    let Some(section) = section else {
        return Err(Problem::new(Code::BadFile, "This video's picture is not on this Mac right now.").fix("It was cleared to free up space, or has not been downloaded yet. Export a clip, or change the look of the clips, and Clipkit downloads the video again.").detail(format!("no downloaded part holds {from:.1} to {to:.1} seconds")).into());
    };
    Ok(Part {
        file: folder.join(&section.file),
        file_from: from - section.source_start,
        name: section.file.clone(),
        source_start: section.source_start,
    })
}

/// The stretch of a video of `duration` seconds that a scan of a clip from `from` to `to` reads: the clip and a margin.
pub(super) fn window((from, to): (f64, f64), duration: f64, settings: &Settings) -> (f64, f64) {
    (
        (from - settings.scan.margin).max(0.0),
        (to + settings.scan.margin).min(duration),
    )
}

/// The scan of `from` to `to` of the video, made now or read from where it was saved.
pub fn scan(
    folder: &Path,
    manifest: &Manifest,
    name: &str,
    (from, to): (f64, f64),
    height: u32,
    settings: &Settings,
    faces: &mut Faces,
) -> Result<Scan> {
    let (from, to) = window((from, to), manifest.info.duration, settings);
    let part = part_for(folder, manifest, from, to, height)?;
    let key = Key {
        version: VERSION,
        file: part.name.clone(),
        from,
        to,
        settings: settings.scan_fingerprint(),
    };
    let saved = folder.join(SCANS_FOLDER).join(format!("{name}.json"));
    if let Some(done) = paths::read_json::<Scan>(&saved).filter(|done| done.key == key) {
        return Ok(done);
    }
    let probe = media::probe(&part.file)?;
    let (width, height) = (probe.width, probe.height);
    if width == 0 || height == 0 {
        return Err(
            Problem::new(Code::BadFile, "This clip part has no picture.")
                .fix("Download the clip parts again.")
                .into(),
        );
    }
    let began = Instant::now();
    let (times, thumbs) = thumbnails(&part, to - from)?;
    let cuts_secs = crate::logging::secs(began.elapsed());
    let shots = cuts::find(
        &thumbs,
        &times
            .iter()
            .map(|time| time + part.source_start)
            .collect::<Vec<_>>(),
        &settings.scan,
    );
    let began = Instant::now();
    let (samples, overlays, overlays_secs) = look_for_faces(&part, to - from, (width, height), &shots, settings, faces)?;
    tracing::info!(
        clip = name,
        frames = times.len(),
        cuts = shots.len(),
        cuts_secs,
        face_looks = samples.len(),
        faces_secs = crate::logging::secs(began.elapsed()),
        overlays_secs,
        vision = faces.uses_vision(),
        "clip part scanned"
    );
    let done = Scan {
        key,
        from,
        to,
        width,
        height,
        cuts: shots,
        samples,
        overlays,
    };
    paths::write_atomic(&saved, &serde_json::to_string(&done)?)?;
    Ok(done)
}

/// The very large lines of text the slow read found, kept beside the scan they go with.
#[derive(Serialize, Deserialize)]
struct Titles {
    key: Key,
    /// How the text was read ([`title_read`]): a saved file read another way is read again.
    read: u64,
    /// Each second that was read: its time and its lines.
    looks: Vec<(f64, Vec<TextBox>)>,
}

/// The width the picture is read at for titles: enough for letters this large, and much quicker to read than the picture the faces
/// are looked for in.
const TITLE_WIDTH: u32 = 640;
/// A line shorter than this share of the picture is not a title's.
const TITLE_LEAST_TALL: f32 = 0.06;
/// Goes up when the titles are read in another way that the two numbers above do not show.
const TITLE_VERSION: u32 = 1;

/// A number for how titles are read.
fn title_read() -> u64 {
    super::settings::fingerprint(&(TITLE_VERSION, TITLE_WIDTH, TITLE_LEAST_TALL))
}

/// Each picture's time with what was read on it, and whether all of it was read: only then is it worth saving.
fn timed(times: Vec<f64>, read: Vec<Vec<TextBox>>, unread: usize, source_start: f64) -> (Vec<(f64, Vec<TextBox>)>, bool) {
    let whole = unread == 0 && !read.is_empty() && times.len() == read.len();
    (times.into_iter().map(|t| t + source_start).zip(read).collect(), whole)
}

/// Adds the very large text of the picture to the scan's looks: the source's own title cards, which the quick read of [`scan`] misses.
/// It is an extra care for the picture, never a reason for a clip to fail: when it cannot be read, the scan is left as it was and that
/// is logged. The saved scan is not changed either way.
pub(super) fn add_titles(scan: &mut Scan, folder: &Path, manifest: &Manifest, name: &str, height: u32, faces: &Faces) {
    match titles(scan, folder, manifest, name, height, faces) {
        Ok(looks) => {
            for (t, lines) in looks {
                let look = scan.samples.iter_mut().filter(|sample| sample.texts.is_some()).min_by(|a, b| (a.t - t).abs().total_cmp(&(b.t - t).abs()));
                if let Some(texts) = look.and_then(|sample| sample.texts.as_mut()) {
                    texts.extend(lines);
                }
            }
        }
        Err(error) => tracing::warn!(clip = name, "the source's own title cards are not looked for: {error:#}"),
    }
}

/// The large text of the scanned stretch, read once a second now or read from where it was saved; nothing where text cannot be read
/// (no Vision).
fn titles(scan: &Scan, folder: &Path, manifest: &Manifest, name: &str, height: u32, faces: &Faces) -> Result<Vec<(f64, Vec<TextBox>)>> {
    let saved = folder.join(SCANS_FOLDER).join(format!("{name}.titles.json"));
    if let Some(done) = paths::read_json::<Titles>(&saved).filter(|done| done.key == scan.key && done.read == title_read()) {
        return Ok(done.looks);
    }
    if !faces.uses_vision() {
        return Ok(Vec::new());
    }
    let part = part_for(folder, manifest, scan.from, scan.to, height)?;
    let (wide, high) = frames::even_grid(TITLE_WIDTH, scan.width, scan.height);
    let filter = format!("fps=1,scale={wide}:{high}:flags=area,showinfo");
    let to_source = scan.width as f32 / wide as f32;
    let mut read = Vec::new();
    let mut unread = 0;
    let out = stream_chunks(&mut ffmpeg(&part, scan.to - scan.from, &filter, "rgb24")?, wide * high * 3, SCAN_TIME, |chunk| {
        let picture = Rgb { width: wide, height: high, data: chunk };
        let lines = faces.titles(&picture).unwrap_or_else(|| {
            unread += 1;
            Vec::new()
        });
        read.push(
            lines
                .into_iter()
                .filter(|line| line.height >= TITLE_LEAST_TALL * high as f32)
                .map(|line| TextBox {
                    x: line.x * to_source,
                    y: line.y * to_source,
                    width: line.width * to_source,
                    height: line.height * to_source,
                    words: line.words as u32,
                })
                .collect::<Vec<_>>(),
        );
        Ok(())
    })?;
    if !out.success {
        return Err(bad_picture(&out));
    }
    let pictures = read.len();
    let times = frame_times(&out.stderr);
    let timed_for = times.len();
    let (looks, whole) = timed(times, read, unread, part.source_start);
    // What was read protects what it can; only a whole reading is kept, so that the next run tries again.
    if !whole {
        tracing::warn!(clip = name, pictures, times = timed_for, unread, "the large text of the picture was only partly read: not saved");
        return Ok(looks);
    }
    let done = Titles { key: scan.key.clone(), read: title_read(), looks };
    // What was read is used even when it cannot be kept.
    if let Err(error) = serde_json::to_string(&done).map_err(anyhow::Error::from).and_then(|text| paths::write_atomic(&saved, &text)) {
        tracing::warn!(clip = name, "the large text of the picture was not saved: {error:#}");
    }
    Ok(done.looks)
}

/// ffmpeg printing `length` seconds of the part, from its start, as raw pictures of `filter` in `pixels`.
/// The log includes each frame's time when the filter ends in `showinfo`.
pub(super) fn ffmpeg(part: &Part, length: f64, filter: &str, pixels: &str) -> Result<Command> {
    let mut command = Command::new(media::tool("ffmpeg")?);
    command.args(media::OPEN_ONLY).args([
        "-v",
        "info",
        "-nostats",
        "-ss",
        &format!("{:.3}", part.file_from.max(0.0)),
        "-t",
        &format!("{length:.3}"),
        "-copyts",
        "-i",
    ]);
    command.arg(&part.file).args([
        "-an",
        "-sn",
        "-vf",
        filter,
        "-pix_fmt",
        pixels,
        "-fps_mode",
        "passthrough",
        "-f",
        "rawvideo",
        "-",
    ]);
    Ok(command)
}

/// The time of each frame that went through `showinfo`, on the file's own clock.
fn frame_times(log: &str) -> Vec<f64> {
    log.lines()
        .filter(|line| line.contains("Parsed_showinfo"))
        .filter_map(|line| {
            line.split("pts_time:")
                .nth(1)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .collect()
}

pub(super) fn bad_picture(out: &crate::process::Output) -> anyhow::Error {
    Problem::new(
        Code::BadFile,
        "The picture of this clip part could not be read.",
    )
    .detail(out.last_error_line())
    .into()
}

/// A thumbnail of every frame, and each frame's time on the file's own clock.
fn thumbnails(part: &Part, length: f64) -> Result<(Vec<f64>, Vec<u8>)> {
    let filter = format!("scale={THUMB_WIDTH}:{THUMB_HEIGHT}:flags=area,format=gray,showinfo");
    let mut thumbs = Vec::new();
    let out = stream_chunks(
        &mut ffmpeg(part, length, &filter, "gray")?,
        THUMB_LEN,
        SCAN_TIME,
        |chunk| {
            thumbs.extend_from_slice(chunk);
            Ok(())
        },
    )?;
    if !out.success {
        return Err(bad_picture(&out));
    }
    let count = thumbs.len() / THUMB_LEN;
    let times = frame_times(&out.stderr);
    if times.len() != count {
        return Err(Problem::new(
            Code::BadFile,
            "The frames of this clip part could not be timed.",
        )
        .detail(format!("{} frames, {} times", count, times.len()))
        .into());
    }
    Ok((times, thumbs))
}

/// What was seen of one face at the last look, to tell how much its mouth has moved.
struct Seen {
    centre: (f64, f64),
    height: f32,
    mouth: Vec<f32>,
}

fn look_for_faces(
    part: &Part,
    length: f64,
    (width, height): (u32, u32),
    cuts: &[f64],
    settings: &Settings,
    faces_of: &mut Faces,
) -> Result<(Vec<Sample>, Vec<Overlay>, f64)> {
    let rules = &settings.scan;
    let (wide, high) = frames::even_grid(rules.face_width, width, height);
    let filter = format!(
        "fps={},scale={wide}:{high}:flags=area,showinfo",
        rules.face_fps
    );
    let to_source = f64::from(width) / wide as f64;
    // The expression networks look at every this many of the looks; never when `blend_fps` is 0.
    let blend_every = if rules.blend_fps > 0.0 {
        (rules.face_fps / rules.blend_fps).round().max(1.0) as usize
    } else {
        usize::MAX
    };
    let text_every = rules.face_fps.round().max(1.0) as usize;
    let mut samples: Vec<Sample> = Vec::new();
    let mut before: Vec<Seen> = Vec::new();
    let mut watcher = Watcher::new(wide, high);
    let mut watching = Duration::ZERO;
    // The faces the expression networks are to read, until there are enough to read together: the look, the face of it, the crop.
    let mut asked: Vec<(usize, usize, Prepared)> = Vec::new();
    let out = stream_chunks(
        &mut ffmpeg(part, length, &filter, "rgb24")?,
        wide * high * 3,
        SCAN_TIME,
        |chunk| {
            let picture = Rgb {
                width: wide,
                height: high,
                data: chunk,
            };
            let look_number = samples.len();
            let began = Instant::now();
            watcher.look(&picture);
            watching += began.elapsed();
            let mut seen = Vec::new();
            let mut faces = Vec::new();
            // Where a face was a moment ago, or nothing has been seen yet, no face is easy to believe.
            let look_harder = samples.last().is_none_or(|last| !last.faces.is_empty());
            for found in faces_of.detect(&picture, rules, look_harder)? {
                let face = Face {
                    x: found.x * to_source as f32,
                    y: found.y * to_source as f32,
                    width: found.width * to_source as f32,
                    height: found.height * to_source as f32,
                    score: found.score,
                    mouth: None,
                    look: found.look,
                    blend: None,
                };
                if f64::from(face.height) < f64::from(rules.face_smallest) * f64::from(height) {
                    continue;
                }
                let mouth = mouth_patch(&picture, &found);
                let moved = before
                    .iter()
                    .filter(|old| near(old, &face))
                    .min_by(|a, b| distance(a, &face).total_cmp(&distance(b, &face)))
                    .map(|old| change(&old.mouth, &mouth));
                seen.push(Seen {
                    centre: face.centre(),
                    height: face.height,
                    mouth,
                });
                // The expression networks are asked at some of the looks, for faces that are big enough to read.
                if look_number.is_multiple_of(blend_every)
                    && found.look.is_some()
                    && f64::from(face.height) >= f64::from(rules.blend_smallest) * f64::from(height)
                {
                    asked.push((
                        look_number,
                        faces.len(),
                        Blender::prepare(&picture, &found, found.look.as_ref()),
                    ));
                }
                faces.push(Face {
                    mouth: moved,
                    ..face
                });
            }
            // Text burned into the picture is read about once a second.
            let texts = look_number
                .is_multiple_of(text_every)
                .then(|| faces_of.texts(&picture))
                .flatten()
                .map(|found| {
                    found
                        .into_iter()
                        .map(|line| TextBox {
                            x: line.x * to_source as f32,
                            y: line.y * to_source as f32,
                            width: line.width * to_source as f32,
                            height: line.height * to_source as f32,
                            words: line.words as u32,
                        })
                        .collect()
                });
            samples.push(Sample {
                t: 0.0,
                faces,
                tone: backdrop::tone_of(&picture),
                texts,
            });
            before = seen;
            if asked.len() >= EXPRESSION_BATCH {
                read_expressions(&mut samples, &mut asked, faces_of);
            }
            Ok(())
        },
    )?;
    read_expressions(&mut samples, &mut asked, faces_of);
    if !out.success {
        return Err(bad_picture(&out));
    }
    let times = frame_times(&out.stderr);
    for (index, sample) in samples.iter_mut().enumerate() {
        sample.t = times
            .get(index)
            .copied()
            .unwrap_or(part.file_from + index as f64 / rules.face_fps)
            + part.source_start;
    }
    // Graphics laid over the picture, from all the looks, in pixels of the video.
    let began = Instant::now();
    let scale = to_source as f32;
    let looked: Vec<_> = samples.iter().map(|sample| overlays::face_boxes(&sample.faces, scale)).collect();
    let moments: Vec<f64> = samples.iter().map(|sample| sample.t).collect();
    let overlays = watcher
        .finish(&moments, cuts, &looked)
        .into_iter()
        .map(|found| Overlay {
            x: found.x * scale,
            y: found.y * scale,
            width: found.width * scale,
            height: found.height * scale,
            ..found
        })
        .collect();
    let watching = crate::logging::secs(watching + began.elapsed());
    Ok((samples, overlays, watching))
}

/// Puts the expressions of the `asked` faces (the look and the face of it, with the crop of the face) into the `samples`, reading
/// them together.
fn read_expressions(
    samples: &mut [Sample],
    asked: &mut Vec<(usize, usize, Prepared)>,
    faces_of: &Faces,
) {
    let (places, crops): (Vec<_>, Vec<_>) = asked
        .drain(..)
        .map(|(look, face, crop)| ((look, face), crop))
        .unzip();
    let Some(blender) = faces_of.blender().filter(|_| !crops.is_empty()) else {
        return;
    };
    for ((look, face), blend) in places.into_iter().zip(blender.read_all(&crops)) {
        samples[look].faces[face].blend = blend;
    }
}

/// The mouth as a small grid of brightness, found from the two corners of the mouth.
fn mouth_patch(picture: &Rgb, face: &Detection) -> Vec<f32> {
    let [(x0, y0), (x1, y1)] = face.mouth;
    let across = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt().max(2.0);
    let (centre_x, centre_y) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0 + across * 0.1);
    picture.patch(
        centre_x - across * 0.9,
        centre_y - across * 0.5,
        across * 1.8,
        across,
        MOUTH_COLUMNS,
        MOUTH_ROWS,
    )
}

fn change(old: &[f32], new: &[f32]) -> f32 {
    old.iter().zip(new).map(|(a, b)| (a - b).abs()).sum::<f32>() / old.len().max(1) as f32
}

fn distance(old: &Seen, face: &Face) -> f64 {
    let (x, y) = face.centre();
    ((old.centre.0 - x).powi(2) + (old.centre.1 - y).powi(2)).sqrt()
}

/// Whether `face` is where `old` was, give or take a little of its size.
fn near(old: &Seen, face: &Face) -> bool {
    distance(old, face) < f64::from(old.height.max(face.height)) * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_titles_are_used_again_and_a_read_that_cannot_be_made_leaves_the_scan_as_it_was() {
        let folder = crate::testdir::removed(std::env::temp_dir().join(format!("clipkit-titles-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join(SCANS_FOLDER)).unwrap();
        let line = TextBox { x: 10.0, y: 20.0, width: 900.0, height: 200.0, words: 1 };
        let key = Key { version: 1, file: "part.mp4".into(), from: 0.0, to: 2.0, settings: 0 };
        let look = |t: f64, texts| Sample { t, faces: Vec::new(), tone: String::new(), texts };
        let scanned = Scan { key: key.clone(), from: 0.0, to: 2.0, width: 1920, height: 1080, cuts: Vec::new(), samples: vec![look(0.0, Some(Vec::new())), look(0.5, None), look(1.0, Some(Vec::new()))], overlays: Vec::new() };
        // No part of the video is there to read (and on a computer with no Vision nothing is tried): nothing is added, nothing fails.
        let manifest: Manifest = serde_json::from_value(serde_json::json!({
            "info": { "key": "v", "kind": "file", "origin": "", "title": "", "channel": null, "duration": 2.0, "width": 1920, "height": 1080, "fps": 30.0, "chapters": [], "has_captions": false, "language": null },
            "audio": null, "speech": "", "sections": []
        })).unwrap();
        let faces = Faces::new(Default::default());
        let mut scan = scanned.clone();
        add_titles(&mut scan, &folder, &manifest, "1", 1080, &faces);
        assert_eq!(scan, scanned);
        // What was saved for this scan goes on the look nearest its time, which was read for text; another scan's is not used.
        let saved = Titles { key, read: title_read(), looks: vec![(0.9, vec![line])] };
        std::fs::write(folder.join(SCANS_FOLDER).join("1.titles.json"), serde_json::to_string(&saved).unwrap()).unwrap();
        add_titles(&mut scan, &folder, &manifest, "1", 1080, &faces);
        assert_eq!(scan.samples[2].texts, Some(vec![line]));
        let mut other = scanned.clone();
        other.key.to = 3.0;
        add_titles(&mut other, &folder, &manifest, "1", 1080, &faces);
        assert_eq!(other.samples, scanned.samples);
        // Saved by a read made another way (other settings, or none written): not used.
        let mut old: serde_json::Value = serde_json::to_value(&saved).unwrap();
        for read in [serde_json::json!(title_read() ^ 1), serde_json::Value::Null] {
            old["read"] = read;
            std::fs::write(folder.join(SCANS_FOLDER).join("1.titles.json"), old.to_string()).unwrap();
            let mut again = scanned.clone();
            add_titles(&mut again, &folder, &manifest, "1", 1080, &faces);
            assert_eq!(again, scanned);
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_partly_read_titles_pass_is_used_but_not_saved() {
        let line = TextBox { x: 1.0, y: 2.0, width: 3.0, height: 4.0, words: 1 };
        let read = || vec![vec![line], Vec::new(), vec![line]];
        let (looks, whole) = timed(vec![0.0, 1.0, 2.0], read(), 0, 10.0);
        assert!(whole && looks == [(10.0, vec![line]), (11.0, Vec::new()), (12.0, vec![line])]);
        // One picture that could not be read: the others still protect the picture.
        let (looks, whole) = timed(vec![0.0, 1.0, 2.0], read(), 1, 0.0);
        assert!(!whole && looks.len() == 3 && looks[2].1 == [line]);
        // Times and pictures that do not match, or none at all, are never saved.
        assert!(!timed(vec![0.0, 1.0], read(), 0, 0.0).1);
        assert!(!timed(Vec::new(), read(), 0, 0.0).1);
        assert!(!timed(Vec::new(), Vec::new(), 0, 0.0).1);
    }

    #[test]
    fn frame_times_are_read_from_the_log() {
        let log = "Input #0, mov\n[Parsed_showinfo_2 @ 0x1] n:   0 pts:   3600 pts_time:12.5 duration: 1\n[Parsed_showinfo_2 @ 0x1] n:   1 pts:   3640 pts_time:12.54 duration: 1\nother pts_time:1\n";
        assert_eq!(frame_times(log), [12.5, 12.54]);
    }

    #[test]
    fn the_shot_of_a_moment_is_counted_from_the_cuts() {
        let key = Key {
            version: 1,
            file: String::new(),
            from: 0.0,
            to: 0.0,
            settings: 0,
        };
        let scan = Scan {
            key,
            from: 10.0,
            to: 40.0,
            width: 1920,
            height: 1080,
            cuts: vec![15.0, 25.0],
            samples: Vec::new(),
            overlays: Vec::new(),
        };
        assert_eq!(
            (scan.shot_at(12.0), scan.shot_at(15.0), scan.shot_at(30.0)),
            (0, 1, 2)
        );
        assert_eq!(
            (scan.shot_span(0), scan.shot_span(1), scan.shot_span(2)),
            ((10.0, 15.0), (15.0, 25.0), (25.0, 40.0))
        );
    }

    #[test]
    fn a_part_is_found_by_the_stretch_it_holds_and_a_missing_one_is_a_plain_problem() {
        let info = VideoInfo {
            key: "k".into(),
            kind: Kind::Link,
            origin: "o".into(),
            title: "t".into(),
            channel: None,
            duration: 100.0,
            width: 1920,
            height: 1080,
            fps: 30.0,
            chapters: Vec::new(),
            has_captions: false,
            description: None,
            language: None,
        };
        let folder = crate::process::scratch("scan-part");
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        std::fs::write(folder.join("sections/a.mp4"), "x").unwrap();
        let section = Section {
            start: 10.0,
            end: 60.0,
            max_height: 1080,
            min_height: 0,
            file: "sections/a.mp4".into(),
            source_start: 9.9,
            match_score: 1.0,
        };
        let manifest = Manifest {
            info,
            audio: None,
            speech: "speech.wav".into(),
            sections: vec![section],
            voice_in_parts: false,
        };
        let part = part_for(&folder, &manifest, 20.0, 50.0, 1080).unwrap();
        assert!((part.file_from - 10.1).abs() < 1e-9);
        assert_eq!(
            Problem::of(
                &part_for(&folder, &manifest, 20.0, 70.0, 1080)
                    .err()
                    .unwrap()
            )
            .code,
            Code::BadFile
        );
        // With several parts that hold the stretch, the smallest that is tall enough is used; the tallest when none is.
        std::fs::write(folder.join("sections/b.mp4"), "x").unwrap();
        std::fs::write(folder.join("sections/c.mp4"), "x").unwrap();
        let more = |file: &str, max_height| Section {
            start: 0.0,
            end: 100.0,
            max_height,
            min_height: 0,
            file: file.into(),
            source_start: 0.0,
            match_score: 1.0,
        };
        // A video that has a 4K picture: a 4K frame is cut from the tallest part (a 1080p video's would be cut from its 1080 one).
        let mut uhd = manifest.info.clone();
        (uhd.width, uhd.height) = (3840, 2160);
        let manifest = Manifest {
            info: uhd,
            sections: vec![
                more("sections/c.mp4", 2160),
                more("sections/a.mp4", 1080),
                more("sections/b.mp4", 720),
            ],
            ..manifest
        };
        let used = |height| {
            part_for(&folder, &manifest, 20.0, 50.0, height)
                .unwrap()
                .name
        };
        assert_eq!(
            (used(720), used(1080), used(2160), used(4000)),
            (
                "sections/b.mp4".into(),
                "sections/a.mp4".into(),
                "sections/c.mp4".into(),
                "sections/c.mp4".into()
            )
        );
    }

    #[test]
    fn for_a_wide_video_the_part_with_enough_rows_is_used_over_an_older_short_one() {
        let folder = crate::process::scratch("scan-part-wide");
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        let part = |file: &str, max_height, min_height| {
            std::fs::write(folder.join(file), "x").unwrap();
            Section {
                start: 0.0,
                end: 100.0,
                max_height,
                min_height,
                file: file.into(),
                source_start: 0.0,
                match_score: 1.0,
            }
        };
        let manifest = Manifest {
            info: VideoInfo {
                key: "k".into(),
                kind: Kind::Link,
                origin: "o".into(),
                title: "t".into(),
                channel: None,
                duration: 100.0,
                width: 3840,
                height: 1608,
                fps: 24.0,
                chapters: Vec::new(),
                has_captions: false,
                description: None,
                language: None,
            },
            audio: None,
            speech: "speech.wav".into(),
            sections: vec![
                part("sections/old.mp4", 1080, 0),
                part("sections/new.mp4", 1094, 1026),
            ],
            voice_in_parts: false,
        };
        let used = |width| {
            part_for(&folder, &manifest, 20.0, 50.0, width)
                .unwrap()
                .name
        };
        assert_eq!(used(1080), "sections/new.mp4");
        // With none that meets it, the tallest there is.
        assert_eq!(used(2160), "sections/new.mp4");
    }

    #[test]
    fn a_playlist_posing_as_a_downloaded_part_cannot_make_the_scan_reach_the_network() {
        if media::tool("ffmpeg").is_err() {
            return;
        }
        let (listener, playlist) = media::hostile_playlist("scan-playlist");
        let part = Part {
            file: playlist,
            file_from: 0.0,
            name: "evil".into(),
            source_start: 0.0,
        };
        let mut command = ffmpeg(&part, 2.0, "scale=64:36", "gray").unwrap();
        let _ = crate::process::run_bytes(&mut command, None, std::time::Duration::from_secs(30));
        assert!(
            listener.accept().is_err(),
            "ffmpeg followed the playlist to the network"
        );
    }
}
