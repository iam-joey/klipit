//! The Instagram cover of each clip: a 1080 x 1920 JPG with the hook in big capitals on top and the speaker's face below.
//!
//! Made from the full-size source video (not the rendered clip), so that the face is sharp. About twenty frames are taken across the clip;
//! the camera is mostly on whoever talks most, so the frames of the most common shot are kept, and of those the one with the biggest face
//! and the sharpest picture is used. When the clip has been scanned for its layouts, the face is the one of whoever talks in the frame (the
//! voice that talks most in the clip, in a group), and a frame where the show's own pop-up (a "Subscribe" card) or burned-in text covers
//! the part of the picture the cover shows is passed over for one without. ffmpeg crops it round the face to fill the lower picture area (y 800 to 1920) and lifts it a little
//! when it is dark; the captions program draws the fade and the hook over it, with the captions' own font (see `packages/captions/src/cover.ts`).
//! Nothing in the source picture is blurred or covered.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde_json::json;

use crate::captions;
use crate::clips::{ClipFile, Shape, Span};
use crate::intake::{fnv1a, media, Manifest};
use crate::layouts::faces::Faces;
use crate::layouts::frames::Rgb;
use crate::layouts::scan::{part_for, Part, Scan, SCANS_FOLDER};
use crate::layouts::settings::Settings;
use crate::layouts::talker::{self, Talker};
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process;
use crate::speech::speakers::{self, Voice};

/// The folder of a video's work folder that holds the covers, `<clip id>.jpg` each, with a `.print` of what it was made from.
pub const COVERS_FOLDER: &str = "covers";
/// Changes whenever a change to the engine would change the covers it makes, so that old ones are made again.
const VERSION: u32 = 2;

/// How many frames are looked at, and how wide they are made for that (the sharpest is taken again at full size).
const FRAMES: usize = 20;
const LOOK_WIDTH: usize = 960;
/// Two frames are the same camera shot when their small grey copies differ by less than this on average (of 255).
const SAME_SHOT: f32 = 14.0;
/// The lower picture area of the cover.
const PICTURE_WIDTH: f64 = 1080.0;

/// How tall the lower picture area is on a cover of `shape`: 1120 of 1920 on a 9:16 cover, the same share of the height on the others (even).
fn picture_height(shape: Shape) -> f64 {
    (f64::from(shape.height()) * 1120.0 / 1920.0 / 2.0).round() * 2.0
}
/// Where the top of the face lands in the picture, as a share of its height.
const FACE_AT: f64 = 0.18;
/// A frame whose picture is darker than this (of 255) is lifted, by at most [`LIFT_MOST`].
const DARK: f32 = 60.0;
const LIFT_TO: f32 = 70.0;
const LIFT_MOST: f32 = 1.5;
/// Asks for the biggest picture the video has: a cover is not made often, and it should be sharp.
const BIGGEST: u32 = 3840;
const TIMEOUT: Duration = Duration::from_secs(120);

/// The most frames kept for thumbnails, and how far apart in the video two of them are at least.
pub const THUMBNAIL_FRAMES: usize = 3;
const APART: f64 = 2.0;
/// A thumbnail's frame is the video's own picture, no wider than this.
const THUMBNAIL_WIDTH: usize = 1920;

/// A frame that scored well for the cover: when it is (seconds of the source video) and where the face is in it, as shares of the picture.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Moment {
    pub at: f64,
    pub across: Option<f64>,
    pub top: Option<f64>,
}

/// The best of the frames, best first and none near another.
fn best_apart(mut scored: Vec<(f64, Moment)>) -> Vec<Moment> {
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<Moment> = Vec::new();
    for (_, moment) in scored {
        if kept.len() < THUMBNAIL_FRAMES && kept.iter().all(|one| (one.at - moment.at).abs() >= APART) {
            kept.push(moment);
        }
    }
    kept
}

/// Where the moments the cover was chosen from are noted.
fn moments_file(cover: &Path) -> PathBuf {
    cover.with_extension("frames.json")
}

/// The frames of `clip` for its thumbnails, written as `1.jpg`, `2.jpg`, ... in `out`: the whole picture of the best moments the cover found, with where the
/// face is in each. Empty for a clip whose cover has not been made.
pub fn thumbnails(folder: &Path, manifest: &Manifest, clip: &ClipFile, out: &Path) -> Result<Vec<(PathBuf, Moment)>> {
    let Some(moments) = paths::read_json::<Vec<Moment>>(&moments_file(&path(folder, &clip.id))) else {
        return Ok(Vec::new());
    };
    let part = source_part(folder, manifest, clip)?;
    std::fs::create_dir_all(out)?;
    let mut made = Vec::new();
    for (index, moment) in moments.into_iter().take(THUMBNAIL_FRAMES).enumerate() {
        let file = out.join(format!("{}.jpg", index + 1));
        let mut command = grab(&part, moment.at, &format!("scale='min({THUMBNAIL_WIDTH},iw)':-2:flags=lanczos"), &["-q:v", "3"])?;
        command.arg(&file);
        let done = process::run(&mut command, None, TIMEOUT)?;
        if done.success && file.is_file() {
            made.push((file, moment));
        }
    }
    Ok(made)
}

/// Where the cover of a clip is kept.
pub fn path(folder: &Path, id: &str) -> PathBuf {
    folder.join(COVERS_FOLDER).join(format!("{id}.jpg"))
}

/// The file the cover of `video` is written to when exported: next to it, named after it.
pub fn file_path(video: &Path) -> PathBuf {
    let stem = video.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    video.with_file_name(format!("{stem} - cover.jpg"))
}

/// The key word of the hook, when the clip's hook highlights one: the first highlighted word.
fn accent(clip: &ClipFile) -> Option<String> {
    let words: Vec<&str> = clip.hook.lines.iter().flat_map(|line| line.split_whitespace()).collect();
    let word = words.get(*clip.hook.highlight.first()?)?;
    Some(word.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).filter(|word| !word.is_empty())
}

/// What a clip's cover is made from: when this is as it was, the cover is too.
fn fingerprint(clip: &ClipFile) -> String {
    let mut whole = json!({"version": VERSION, "hook": clip.hook, "kept": clip.kept, "shape": clip.shape()});
    // A reel that opens with its best moment has its cover from that moment (see `gaming::cover`).
    if let Some(lead) = clip.lead() {
        whole["lead"] = json!(lead);
    }
    format!("{:016x}", fnv1a(whole.to_string().as_bytes()))
}

/// Notes that the cover of `clip` at [`path`] was made from the clip as it is now (the cover of a gaming clip is made from its preview, not by [`ensure`]).
pub fn remember(folder: &Path, clip: &ClipFile) -> Result<()> {
    paths::write_atomic(&path(folder, &clip.id).with_extension("print"), &fingerprint(clip))
}

/// Where the cover of `clip` is when it is made and was made from the clip as it is now (the hook title and the stretch it keeps).
pub fn current(folder: &Path, clip: &ClipFile) -> Option<PathBuf> {
    let file = path(folder, &clip.id);
    let saved = std::fs::read_to_string(file.with_extension("print")).ok()?;
    (file.is_file() && saved.trim() == fingerprint(clip)).then_some(file)
}

/// The cover of `clip`, made when it is not there or was made from something else. Returns where it is.
pub fn ensure(home: &Path, folder: &Path, manifest: &Manifest, clip: &ClipFile) -> Result<PathBuf> {
    if let Some(file) = current(folder, clip) {
        return Ok(file);
    }
    let file = path(folder, &clip.id);
    let seen = Seen {
        scan: paths::read_json(&folder.join(SCANS_FOLDER).join(format!("{}.json", clip.id))),
        voices: speakers::read(folder),
    };
    make(home, &source_part(folder, manifest, clip)?, clip, &seen, &file)?;
    paths::write_atomic(&file.with_extension("print"), &fingerprint(clip))?;
    Ok(file)
}

/// The biggest downloaded part of the video that holds the clip.
fn source_part(folder: &Path, manifest: &Manifest, clip: &ClipFile) -> Result<Part> {
    let (from, to) = clip.extent();
    part_for(folder, manifest, from, to, BIGGEST)
}

/// How light a pixel (red, green, blue) is, 0 to 255.
fn luma(pixel: &[u8]) -> f32 {
    0.299 * f32::from(pixel[0]) + 0.587 * f32::from(pixel[1]) + 0.114 * f32::from(pixel[2])
}

/// A picture of 3 bytes for each pixel, and how big it is.
struct Frame {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

impl Frame {
    fn picture(&self) -> Rgb<'_> {
        Rgb { width: self.width, height: self.height, data: &self.rgb }
    }

    fn grey(&self) -> Vec<f32> {
        self.rgb.chunks_exact(3).map(luma).collect()
    }

    /// How much fine detail the picture has, weighed down for a dark one: the variance of its Laplacian.
    fn sharpness(&self) -> f32 {
        let grey = self.grey();
        let (w, h) = (self.width, self.height);
        let mean = grey.iter().sum::<f32>() / grey.len() as f32;
        let mut sum = 0.0f64;
        let mut square = 0.0f64;
        let count = ((w - 2) * (h - 2)) as f64;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let at = y * w + x;
                let laplacian = f64::from(grey[at] * 4.0 - grey[at - w] - grey[at + w] - grey[at - 1] - grey[at + 1]);
                sum += laplacian;
                square += laplacian * laplacian;
            }
        }
        let variance = square / count - (sum / count).powi(2);
        (variance * f64::from((mean.min(100.0) / 100.0).powi(2))) as f32
    }
}

/// The times, in seconds of the source video, of `FRAMES` frames spread over what the clip keeps, not the very first and last half second.
fn sample_times(kept: &[Span]) -> Vec<f64> {
    let total: f64 = kept.iter().map(Span::seconds).sum();
    let margin = if total > 4.0 { 0.5 } else { 0.0 };
    (0..FRAMES)
        .map(|index| {
            let mut left = margin + (total - 2.0 * margin) * index as f64 / (FRAMES - 1) as f64;
            for span in kept {
                if left <= span.seconds() {
                    return span.start + left;
                }
                left -= span.seconds();
            }
            kept[kept.len() - 1].end
        })
        .collect()
}

/// ffmpeg printing the frame at `at` (seconds of the source video) of `part` through `filter`, as `format`.
fn grab(part: &Part, at: f64, filter: &str, format: &[&str]) -> Result<Command> {
    let mut command = Command::new(media::tool("ffmpeg")?);
    command
        .args(media::OPEN_ONLY)
        .args(["-nostdin", "-y", "-v", "error", "-ss", &format!("{:.3}", (at - part.source_start).max(0.0)), "-i"])
        .arg(&part.file)
        .args(["-frames:v", "1", "-an", "-sn", "-vf", filter])
        .args(format);
    Ok(command)
}

fn look_at(part: &Part, at: f64) -> Result<Frame> {
    let mut command = grab(part, at, &format!("scale={LOOK_WIDTH}:-2"), &["-pix_fmt", "rgb24", "-f", "rawvideo", "-"])?;
    let (ok, bytes, _) = process::run_bytes(&mut command, None, TIMEOUT)?;
    let height = bytes.len() / (LOOK_WIDTH * 3);
    if !ok || height < 2 || bytes.len() != LOOK_WIDTH * height * 3 {
        return Err(Problem::new(Code::BadFile, "A frame for the cover could not be read from the video.").into());
    }
    Ok(Frame { width: LOOK_WIDTH, height, rgb: bytes })
}

/// Groups the frames by camera shot (by how alike their small grey copies are) and returns those of the biggest group, the main speaker.
fn main_shot(frames: &[Frame]) -> Vec<usize> {
    let thumbs: Vec<Vec<f32>> = frames
        .iter()
        .map(|frame| {
            let small = frame.picture().scaled(32, 18);
            small.chunks_exact(3).map(luma).collect()
        })
        .collect();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, thumb) in thumbs.iter().enumerate() {
        let near = |first: usize| thumbs[first].iter().zip(thumb).map(|(a, b)| (a - b).abs()).sum::<f32>() / (thumb.len() as f32) < SAME_SHOT;
        match groups.iter_mut().find(|group| near(group[0])) {
            Some(group) => group.push(index),
            None => groups.push(vec![index]),
        }
    }
    // The first of the biggest groups when several are as big.
    let most = groups.iter().map(Vec::len).max().unwrap_or(0);
    groups.into_iter().find(|group| group.len() == most).unwrap_or_default()
}

/// Where the face is in a frame, as shares of the picture: its middle across and the top of it down, and how much of the picture it takes.
#[derive(Clone, Copy)]
struct Face {
    across: f64,
    top: f64,
    area: f64,
}

/// Every face in a frame.
fn faces_in(faces: &mut Faces, rules: &Settings, frame: &Frame) -> Vec<Face> {
    let Ok(found) = faces.detect(&frame.picture(), &rules.scan, true) else {
        return Vec::new();
    };
    let (w, h) = (frame.width as f64, frame.height as f64);
    found
        .iter()
        .map(|face| Face {
            across: f64::from(face.x + face.width / 2.0) / w,
            // The planner's box reaches above the forehead; the top of the face itself is a tenth of its height lower.
            top: f64::from(face.y + face.height * 0.1) / h,
            area: f64::from(face.width * face.height) / (w * h),
        })
        .collect()
}

/// What the clip's scan knows, when it has been scanned.
struct Seen {
    scan: Option<Scan>,
    voices: Vec<Voice>,
}

/// A frame the cover cannot use as it is gets its score cut to this share when a pop-up is on it, and to that when burned-in text is over
/// the part the cover shows.
const POPUP_SHARE: f64 = 0.05;
const TEXT_SHARE: f64 = 0.25;
/// A frame not of the voice that talks most in the clip counts for this share.
const OTHER_VOICE_SHARE: f64 = 0.3;
/// A pop-up is on from a little before it is found to a little after, and text is taken from the look nearest to the frame within this.
const POPUP_MARGIN: f64 = 0.3;
const TEXT_WITHIN: f64 = 0.6;

/// How much of a frame's score is left after what the show itself has laid over the part the cover shows (`crop`, shares of the frame)
/// at `at` seconds: a pop-up card anywhere in the picture spoils it, burned-in text only where the cover is.
fn clear_share(scan: &Scan, at: f64, (left, top, width, height): (f64, f64, f64, f64)) -> f64 {
    let popup = scan.overlays.iter().any(|overlay| match (overlay.from, overlay.to) {
        (Some(from), Some(to)) => from - POPUP_MARGIN <= at && at <= to + POPUP_MARGIN,
        _ => false,
    });
    if popup {
        return POPUP_SHARE;
    }
    let (w, h) = (f64::from(scan.width), f64::from(scan.height));
    let shown = (left * w, top * h, (left + width) * w, (top + height) * h);
    let texts = scan
        .samples
        .iter()
        .filter(|sample| sample.texts.is_some() && (sample.t - at).abs() <= TEXT_WITHIN)
        .min_by(|a, b| (a.t - at).abs().total_cmp(&(b.t - at).abs()))
        .and_then(|sample| sample.texts.as_ref());
    let covered = texts.is_some_and(|texts| {
        texts.iter().any(|text| {
            let (x, y) = (f64::from(text.x), f64::from(text.y));
            x < shown.2 && x + f64::from(text.width) > shown.0 && y < shown.3 && y + f64::from(text.height) > shown.1
        })
    });
    if covered { TEXT_SHARE } else { 1.0 }
}

/// The voice that talks most (in seconds of words) in the clip, when the voices are known.
fn main_voice(clip: &ClipFile, voices: &[Voice]) -> Option<u32> {
    let mut seconds: Vec<(u32, f64)> = Vec::new();
    for word in &clip.words {
        let Some(voice) = speakers::voice_at(voices, (word.start + word.end) / 2.0) else { continue };
        match seconds.iter_mut().find(|(known, _)| *known == voice) {
            Some((_, total)) => *total += word.end - word.start,
            None => seconds.push((voice, word.end - word.start)),
        }
    }
    seconds.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|(voice, _)| voice)
}

/// Which of the `faces` of a frame is the talker's: the one nearest to where the scan saw them (`talker`, in pixels of the scanned picture).
fn talkers_face(faces: Vec<Face>, talker: &Talker, scan: &Scan) -> Option<Face> {
    let (x, y) = talker.face.centre();
    let (across, down) = (x / f64::from(scan.width), y / f64::from(scan.height));
    let reach = talker.face.height / f64::from(scan.height);
    faces
        .into_iter()
        .map(|face| ((face.across - across).hypot(face.top - down), face))
        .filter(|(distance, _)| *distance <= reach)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, face)| face)
}

/// The part of a frame the cover shows, as shares of the frame: left, top, width, height. It has the cover's shape and is as tall as the
/// frame allows, centred on the face and with the top of the face a little way down.
fn crop_for(aspect: f64, face: Option<&Face>, size: Shape) -> (f64, f64, f64, f64) {
    // `aspect` is the frame's width over its height; the crop's is the picture area's.
    let shape = PICTURE_WIDTH / picture_height(size);
    let (width, height) = if shape / aspect <= 1.0 { (shape / aspect, 1.0) } else { (1.0, aspect / shape) };
    let across = face.map_or(0.5, |face| face.across);
    let top = face.map_or(0.25, |face| face.top);
    let left = (across - width / 2.0).clamp(0.0, 1.0 - width);
    let at = (top - height * FACE_AT).clamp(0.0, 1.0 - height);
    (left, at, width, height)
}

/// How light the part of the frame the cover shows is, 0 to 255.
fn light_of(frame: &Frame, (left, top, width, height): (f64, f64, f64, f64)) -> f32 {
    let grey = frame.grey();
    let (x0, x1) = ((left * frame.width as f64) as usize, ((left + width) * frame.width as f64) as usize);
    let (y0, y1) = ((top * frame.height as f64) as usize, ((top + height) * frame.height as f64) as usize);
    let (mut sum, mut count) = (0.0f32, 0usize);
    for y in y0..y1.min(frame.height) {
        for x in x0..x1.min(frame.width) {
            sum += grey[y * frame.width + x];
            count += 1;
        }
    }
    if count == 0 { 128.0 } else { sum / count as f32 }
}

/// The ffmpeg filter that crops, sizes and finishes the picture: lifted when dark, a touch less colour and more contrast, a mild sharpen.
fn finish_filter((left, top, width, height): (f64, f64, f64, f64), light: f32, shape: Shape) -> String {
    let picture_height = picture_height(shape);
    let lift = if light < DARK { (LIFT_TO / light.max(25.0)).min(LIFT_MOST) } else { 1.0 };
    let mut filter = format!(
        "crop=iw*{width:.6}:ih*{height:.6}:iw*{left:.6}:ih*{top:.6},scale={PICTURE_WIDTH}:{picture_height}:flags=lanczos"
    );
    if lift > 1.0 {
        filter.push_str(&format!(",colorchannelmixer=rr={lift:.3}:gg={lift:.3}:bb={lift:.3}"));
    }
    filter.push_str(",eq=contrast=1.08:saturation=0.92,unsharp=5:5:0.6:5:5:0.0");
    filter
}

/// The cover of a whole recording made tight, whose title is only its file's name: a frame of the finished video, a second
/// in (the middle of one shorter than two), with its opening words and captions as they are.
pub fn from_video(video: &Path, seconds: f64, out: &Path) -> Result<()> {
    let take = |second| crate::gaming::cover::take(video, second, "null", "2", out);
    // A video of only a frame or two has none that far in: its first then.
    take((seconds / 2.0).min(1.0)).or_else(|_| take(0.0))
}

/// Makes the cover of `clip` from `part` and writes it as `out`.
fn make(home: &Path, part: &Part, clip: &ClipFile, seen: &Seen, out: &Path) -> Result<()> {
    let rules = Settings::load(home)?;
    let times = sample_times(&clip.kept);
    let frames: Vec<Frame> = times.iter().map(|&at| look_at(part, at)).collect::<Result<_>>()?;
    let mut faces = Faces::new(rules.scan.face_finder);
    // Who talks in each frame, where the clip was scanned: the cover shows the voice that talks most.
    let talkers: Vec<Option<Talker>> = match &seen.scan {
        Some(scan) => talker::at(clip, scan, &seen.voices, &rules, &times),
        None => vec![None; times.len()],
    };
    let wanted = main_voice(clip, &seen.voices);
    let following = talkers.iter().any(Option::is_some);
    let shot = main_shot(&frames);
    // The most face and the most detail win; a frame with no face counts as a very small one, so it is used only when no frame has a face.
    let mut best: Option<(usize, Option<Face>, f64)> = None;
    let mut scored: Vec<(f64, Moment)> = Vec::new();
    for index in (0..frames.len()).filter(|index| if following { talkers[*index].is_some() } else { shot.contains(index) }) {
        let found = faces_in(&mut faces, &rules, &frames[index]);
        let face = match (&talkers[index], &seen.scan) {
            (Some(talker), Some(scan)) => talkers_face(found, talker, scan),
            _ => found.into_iter().max_by(|a, b| a.area.total_cmp(&b.area)),
        };
        let mut score = face.as_ref().map_or(0.0002, |face| face.area) * f64::from(frames[index].sharpness()).sqrt();
        if let (Some(wanted), Some(talker)) = (wanted, &talkers[index]) {
            if talker.voice != Some(wanted) {
                score *= OTHER_VOICE_SHARE;
            }
        }
        if let Some(scan) = &seen.scan {
            let crop = crop_for(frames[index].width as f64 / frames[index].height as f64, face.as_ref(), clip.shape());
            score *= clear_share(scan, times[index], crop);
        }
        scored.push((score, Moment { at: times[index], across: face.map(|face| face.across), top: face.map(|face| face.top) }));
        if best.as_ref().is_none_or(|(_, _, top)| score > *top) {
            best = Some((index, face, score));
        }
    }
    let (index, face, _) = best.ok_or_else(|| Problem::new(Code::BadFile, "The video has no frame to make a cover from."))?;
    let frame = &frames[index];
    let crop = crop_for(frame.width as f64 / frame.height as f64, face.as_ref(), clip.shape());
    let filter = finish_filter(crop, light_of(frame, crop), clip.shape());

    let folder = out.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    paths::write_atomic(&moments_file(out), &serde_json::to_string(&best_apart(scored))?)?;
    let picture = out.with_extension("picture.png");
    let mut command = grab(part, times[index], &filter, &[])?;
    command.arg(&picture);
    let made = process::run(&mut command, None, TIMEOUT)?;
    if !made.success {
        return Err(Problem::new(Code::BadFile, "The picture for the cover could not be made.").detail(made.last_error_line()).into());
    }
    let drawn = captions::draw_cover(&picture, &clip.hook.lines.join(" "), accent(clip).as_deref(), clip.shape(), out);
    let _ = std::fs::remove_file(&picture);
    drawn
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;

    fn flat(width: usize, height: usize, value: u8) -> Frame {
        Frame { width, height, rgb: vec![value; width * height * 3] }
    }

    #[test]
    fn the_frames_are_spread_over_what_the_clip_keeps_and_skip_what_it_cuts() {
        let kept = [Span { start: 100.0, end: 110.0 }, Span { start: 200.0, end: 210.0 }];
        let times = sample_times(&kept);
        assert_eq!(times.len(), FRAMES);
        assert!((times[0] - 100.5).abs() < 1e-9 && (times[FRAMES - 1] - 209.5).abs() < 1e-9);
        assert!(times.iter().all(|&t| (100.0..=110.0).contains(&t) || (200.0..=210.0).contains(&t)));
        assert!(times.iter().any(|&t| t < 110.0) && times.iter().any(|&t| t > 200.0));
    }

    #[test]
    fn the_thumbnail_frames_are_the_best_ones_and_none_near_another() {
        let at = |at: f64| Moment { at, across: None, top: None };
        let kept = best_apart(vec![(1.0, at(30.0)), (9.0, at(10.0)), (8.0, at(11.0)), (5.0, at(20.0)), (0.5, at(40.0))]);
        assert_eq!(kept.iter().map(|one| one.at).collect::<Vec<_>>(), [10.0, 20.0, 30.0]);
    }

    #[test]
    fn a_video_of_only_a_frame_or_two_has_its_cover_from_the_first() {
        let folder = crate::process::scratch("cover-short");
        for (frames, rate) in [(1, 30), (2, 30), (2, 60), (1, 1)] {
            let video = folder.join(format!("{frames}-{rate}.mp4"));
            let made_video = Command::new(media::tool("ffmpeg").unwrap())
                .args(["-v", "error", "-f", "lavfi", "-i", &format!("testsrc=size=320x180:rate={rate}"), "-frames:v", &frames.to_string(), "-c:v", "libx264", "-pix_fmt", "yuv420p"])
                .arg(&video)
                .status()
                .unwrap();
            assert!(made_video.success());
            let cover = video.with_extension("jpg");
            from_video(&video, f64::from(frames) / f64::from(rate), &cover).unwrap();
            assert_eq!(crate::gaming::cover::image_size(&cover), (320, 180), "{frames} frames at {rate}");
        }
    }

    #[test]
    fn the_thumbnail_frames_are_taken_whole_from_the_video() {
        let folder = crate::process::scratch("thumbnail-frames");
        std::fs::create_dir_all(folder.join("sections")).unwrap();
        let made_video = Command::new(media::tool("ffmpeg").unwrap())
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=size=640x360:rate=10:duration=8", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .arg(folder.join("sections/part.mp4"))
            .status()
            .unwrap();
        assert!(made_video.success());
        let manifest: Manifest = serde_json::from_value(json!({
            "info": {"key": "x", "kind": "link", "origin": "https://example.com/x", "title": "x", "channel": null, "duration": 10000.0,
                     "width": 640, "height": 360, "fps": 10.0, "chapters": [], "has_captions": false, "language": null},
            "audio": null, "speech": "speech.wav",
            "sections": [{"start": 0.0, "end": 10000.0, "max_height": 1080, "min_height": 0, "file": "sections/part.mp4", "source_start": 0.0, "match_score": 1.0}]
        }))
        .unwrap();
        let clip = made();
        // A clip whose cover was never made has none.
        assert!(thumbnails(&folder, &manifest, &clip, &folder.join("out")).unwrap().is_empty());
        let moments = vec![Moment { at: 1.0, across: Some(0.5), top: Some(0.2) }, Moment { at: 5.0, across: None, top: None }];
        paths::write_atomic(&moments_file(&path(&folder, &clip.id)), &serde_json::to_string(&moments).unwrap()).unwrap();
        let frames = thumbnails(&folder, &manifest, &clip, &folder.join("out")).unwrap();
        assert_eq!(frames.iter().map(|(_, moment)| *moment).collect::<Vec<_>>(), moments);
        for (file, _) in &frames {
            assert_eq!(crate::gaming::cover::image_size(file), (640, 360));
        }
        std::fs::remove_dir_all(folder).ok();
    }

    #[test]
    fn the_main_speaker_is_the_camera_shot_most_of_the_frames_show() {
        // Five frames of one shot (dark) with two of another (light), the other shot first.
        let frames = [flat(64, 36, 220), flat(64, 36, 40), flat(64, 36, 42), flat(64, 36, 218), flat(64, 36, 41), flat(64, 36, 39), flat(64, 36, 43)];
        assert_eq!(main_shot(&frames), vec![1, 2, 4, 5, 6]);
    }

    #[test]
    fn a_sharp_frame_scores_more_than_a_blurred_one_and_a_dark_one_less() {
        let mut stripes = flat(64, 36, 0);
        for (at, pixel) in stripes.rgb.chunks_exact_mut(3).enumerate() {
            let on = (at % 64 / 2) % 2 == 0;
            pixel.fill(if on { 220 } else { 30 });
        }
        let mut dark = flat(64, 36, 0);
        for (at, pixel) in dark.rgb.chunks_exact_mut(3).enumerate() {
            pixel.fill(if (at % 64 / 2) % 2 == 0 { 40 } else { 5 });
        }
        assert!(stripes.sharpness() > flat(64, 36, 120).sharpness());
        assert!(stripes.sharpness() > dark.sharpness());
    }

    #[test]
    fn the_crop_is_as_tall_as_the_frame_and_centred_on_the_face_inside_it() {
        let face = Face { across: 0.7, top: 0.3, area: 0.05 };
        let (left, top, width, height) = crop_for(16.0 / 9.0, Some(&face), Shape::Tall);
        assert!((height - 1.0).abs() < 1e-9 && top == 0.0);
        assert!((left + width / 2.0 - 0.7).abs() < 1e-9);
        // A face near the edge keeps the crop inside the frame.
        let (left, _, width, _) = crop_for(16.0 / 9.0, Some(&Face { across: 0.99, ..face }), Shape::Tall);
        assert!((left + width - 1.0).abs() < 1e-9);
        // No face: the middle, and a frame narrower than the cover is filled across and cut short.
        let (left, _, width, height) = crop_for(0.5, None, Shape::Tall);
        assert!(left == 0.0 && width == 1.0 && height < 1.0);
    }

    #[test]
    fn a_dark_picture_is_lifted_a_little_and_a_light_one_is_left_as_it_is() {
        let crop = (0.1, 0.0, 0.5, 1.0);
        assert!(finish_filter(crop, 30.0, Shape::Tall).contains("colorchannelmixer=rr=1.500"));
        assert!(finish_filter(crop, 50.0, Shape::Tall).contains("rr=1.400"));
        assert!(!finish_filter(crop, 90.0, Shape::Tall).contains("colorchannelmixer"));
        assert!(finish_filter(crop, 90.0, Shape::Tall).contains("scale=1080:1120:flags=lanczos"));
    }

    fn scanned(overlays: Vec<crate::layouts::overlays::Overlay>, texts: Option<Vec<crate::layouts::scan::TextBox>>) -> Scan {
        use crate::layouts::scan::{Key, Sample};
        Scan {
            key: Key { version: 1, file: String::new(), from: 0.0, to: 0.0, settings: 0 },
            from: 0.0,
            to: 10.0,
            width: 1920,
            height: 1080,
            cuts: Vec::new(),
            samples: vec![Sample { t: 5.0, faces: Vec::new(), tone: String::new(), texts }],
            overlays,
        }
    }

    #[test]
    fn a_frame_with_the_shows_pop_up_on_it_or_its_text_over_the_cover_is_scored_down() {
        use crate::layouts::overlays::Overlay;
        use crate::layouts::scan::TextBox;
        let crop = (0.3, 0.0, 0.4, 1.0);
        let card = Overlay { x: 100.0, y: 900.0, width: 500.0, height: 120.0, from: Some(4.0), to: Some(8.0) };
        let logo = Overlay { from: None, to: None, ..card };
        // A card is on from before it holds to after it goes, wherever it is; a logo, which is always there, does not count.
        assert_eq!(clear_share(&scanned(vec![card], None), 3.8, crop), POPUP_SHARE);
        assert_eq!(clear_share(&scanned(vec![card], None), 8.2, crop), POPUP_SHARE);
        assert_eq!(clear_share(&scanned(vec![card], None), 9.0, crop), 1.0);
        assert_eq!(clear_share(&scanned(vec![logo], None), 5.0, crop), 1.0);
        // Text counts where the cover is (pixels 576 to 1344 across), and not off to the side.
        let text = |x: f32| TextBox { x, y: 900.0, width: 300.0, height: 60.0, words: 3 };
        assert_eq!(clear_share(&scanned(Vec::new(), Some(vec![text(700.0)])), 5.0, crop), TEXT_SHARE);
        assert_eq!(clear_share(&scanned(Vec::new(), Some(vec![text(100.0)])), 5.0, crop), 1.0);
        assert_eq!(clear_share(&scanned(Vec::new(), None), 5.0, crop), 1.0);
    }

    #[test]
    fn the_cover_shows_the_voice_that_talks_most_and_the_face_where_the_scan_saw_them() {
        use crate::layouts::slot::Area;
        let mut clip = made();
        clip.words.truncate(2);
        let (first, second) = (clip.words[0].clone(), clip.words[1].clone());
        // The second word is said by voice 5 and is much the longer.
        clip.words[1].end = second.start + 5.0;
        let voices = [
            Voice { start: first.start - 0.1, end: first.end + 0.1, speaker: 3 },
            Voice { start: second.start - 0.1, end: second.start + 5.1, speaker: 5 },
        ];
        assert_eq!(main_voice(&clip, &voices), Some(5));
        assert_eq!(main_voice(&clip, &[]), None);
        let scan = scanned(Vec::new(), None);
        let talker = Talker { face: Area::new(1200.0, 200.0, 200.0, 250.0), voice: Some(5) };
        let near = Face { across: 1300.0 / 1920.0, top: 300.0 / 1080.0, area: 0.02 };
        let far = Face { across: 400.0 / 1920.0, top: 300.0 / 1080.0, area: 0.05 };
        let picked = talkers_face(vec![far, near], &talker, &scan).unwrap();
        assert!((picked.across - near.across).abs() < 1e-9);
        let nobody = Talker { face: Area::new(1700.0, 700.0, 100.0, 100.0), ..talker };
        assert!(talkers_face(vec![near], &nobody, &scan).is_none());
    }

    #[test]
    fn the_hooks_highlighted_word_is_the_key_word_and_the_cover_sits_next_to_the_video() {
        let mut clip = made();
        clip.hook.lines = vec!["Kai waited".into(), "13 years!".into()];
        clip.hook.highlight = vec![3];
        assert_eq!(accent(&clip).as_deref(), Some("years"));
        clip.hook.highlight = Vec::new();
        assert_eq!(accent(&clip), None);
        assert_eq!(file_path(Path::new("/m/Kai waited.mp4")), Path::new("/m/Kai waited - cover.jpg"));
    }
}
