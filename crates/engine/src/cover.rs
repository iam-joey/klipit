//! The Instagram cover of each clip: a 1080 x 1920 JPG with the hook in big capitals on top and the speaker's face below.
//!
//! Made from the full-size source video (not the rendered clip), so that the face is sharp. About twenty frames are taken across the clip;
//! the camera is mostly on whoever talks most, so the frames of the most common shot are kept, and of those the one with the biggest face
//! and the sharpest picture is used. ffmpeg crops it round the face to fill the lower picture area (y 800 to 1920) and lifts it a little
//! when it is dark; the captions program draws the fade and the hook over it, with the captions' own font (see `packages/captions/src/cover.ts`).
//! Nothing in the source picture is blurred or covered.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::Result;
use serde_json::json;

use crate::captions;
use crate::clips::{ClipFile, Span};
use crate::intake::{fnv1a, media, Manifest};
use crate::layouts::faces::Faces;
use crate::layouts::frames::Rgb;
use crate::layouts::scan::{part_for, Part};
use crate::layouts::settings::Settings;
use crate::paths;
use crate::problem::{Code, Problem};
use crate::process;

/// The folder of a video's work folder that holds the covers, `<clip id>.jpg` each, with a `.print` of what it was made from.
pub const COVERS_FOLDER: &str = "covers";
/// Changes whenever a change to the engine would change the covers it makes, so that old ones are made again.
const VERSION: u32 = 1;

/// How many frames are looked at, and how wide they are made for that (the sharpest is taken again at full size).
const FRAMES: usize = 20;
const LOOK_WIDTH: usize = 960;
/// Two frames are the same camera shot when their small grey copies differ by less than this on average (of 255).
const SAME_SHOT: f32 = 14.0;
/// The lower picture area of the cover.
const PICTURE_WIDTH: f64 = 1080.0;
const PICTURE_HEIGHT: f64 = 1120.0;
/// Where the top of the face lands in the picture, as a share of its height.
const FACE_AT: f64 = 0.18;
/// A frame whose picture is darker than this (of 255) is lifted, by at most [`LIFT_MOST`].
const DARK: f32 = 60.0;
const LIFT_TO: f32 = 70.0;
const LIFT_MOST: f32 = 1.5;
/// Asks for the biggest picture the video has: a cover is not made often, and it should be sharp.
const BIGGEST: u32 = 3840;
const TIMEOUT: Duration = Duration::from_secs(120);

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
    let whole = json!({"version": VERSION, "hook": clip.hook, "kept": clip.kept});
    format!("{:016x}", fnv1a(whole.to_string().as_bytes()))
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
    make(home, &source_part(folder, manifest, clip)?, clip, &file)?;
    paths::write_atomic(&file.with_extension("print"), &fingerprint(clip))?;
    Ok(file)
}

/// The biggest downloaded part of the video that holds the clip.
fn source_part(folder: &Path, manifest: &Manifest, clip: &ClipFile) -> Result<Part> {
    let (from, to) = (clip.kept[0].start, clip.kept[clip.kept.len() - 1].end);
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
struct Face {
    across: f64,
    top: f64,
    area: f64,
}

fn biggest_face(faces: &mut Faces, rules: &Settings, frame: &Frame) -> Option<Face> {
    let found = faces.detect(&frame.picture(), &rules.scan, true).ok()?;
    let face = found.iter().max_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))?;
    let (w, h) = (frame.width as f64, frame.height as f64);
    Some(Face {
        across: f64::from(face.x + face.width / 2.0) / w,
        // The planner's box reaches above the forehead; the top of the face itself is a tenth of its height lower.
        top: f64::from(face.y + face.height * 0.1) / h,
        area: f64::from(face.width * face.height) / (w * h),
    })
}

/// The part of a frame the cover shows, as shares of the frame: left, top, width, height. It has the cover's shape and is as tall as the
/// frame allows, centred on the face and with the top of the face a little way down.
fn crop_for(aspect: f64, face: Option<&Face>) -> (f64, f64, f64, f64) {
    // `aspect` is the frame's width over its height; the crop's is the picture area's.
    let shape = PICTURE_WIDTH / PICTURE_HEIGHT;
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
fn finish_filter((left, top, width, height): (f64, f64, f64, f64), light: f32) -> String {
    let lift = if light < DARK { (LIFT_TO / light.max(25.0)).min(LIFT_MOST) } else { 1.0 };
    let mut filter = format!(
        "crop=iw*{width:.6}:ih*{height:.6}:iw*{left:.6}:ih*{top:.6},scale={PICTURE_WIDTH}:{PICTURE_HEIGHT}:flags=lanczos"
    );
    if lift > 1.0 {
        filter.push_str(&format!(",colorchannelmixer=rr={lift:.3}:gg={lift:.3}:bb={lift:.3}"));
    }
    filter.push_str(",eq=contrast=1.08:saturation=0.92,unsharp=5:5:0.6:5:5:0.0");
    filter
}

/// Makes the cover of `clip` from `part` and writes it as `out`.
fn make(home: &Path, part: &Part, clip: &ClipFile, out: &Path) -> Result<()> {
    let rules = Settings::load(home)?;
    let times = sample_times(&clip.kept);
    let frames: Vec<Frame> = times.iter().map(|&at| look_at(part, at)).collect::<Result<_>>()?;
    let mut faces = Faces::new(rules.scan.face_finder);
    // The most face and the most detail win; a frame with no face counts as a very small one, so it is used only when no frame has a face.
    let mut best: Option<(usize, Option<Face>, f64)> = None;
    for index in main_shot(&frames) {
        let face = biggest_face(&mut faces, &rules, &frames[index]);
        let score = face.as_ref().map_or(0.0002, |face| face.area) * f64::from(frames[index].sharpness()).sqrt();
        if best.as_ref().is_none_or(|(_, _, top)| score > *top) {
            best = Some((index, face, score));
        }
    }
    let (index, face, _) = best.ok_or_else(|| Problem::new(Code::BadFile, "The video has no frame to make a cover from."))?;
    let frame = &frames[index];
    let crop = crop_for(frame.width as f64 / frame.height as f64, face.as_ref());
    let filter = finish_filter(crop, light_of(frame, crop));

    let folder = out.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let picture = out.with_extension("picture.png");
    let mut command = grab(part, times[index], &filter, &[])?;
    command.arg(&picture);
    let made = process::run(&mut command, None, TIMEOUT)?;
    if !made.success {
        return Err(Problem::new(Code::BadFile, "The picture for the cover could not be made.").detail(made.last_error_line()).into());
    }
    let drawn = captions::draw_cover(&picture, &clip.hook.lines.join(" "), accent(clip).as_deref(), out);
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
        let (left, top, width, height) = crop_for(16.0 / 9.0, Some(&face));
        assert!((height - 1.0).abs() < 1e-9 && top == 0.0);
        assert!((left + width / 2.0 - 0.7).abs() < 1e-9);
        // A face near the edge keeps the crop inside the frame.
        let (left, _, width, _) = crop_for(16.0 / 9.0, Some(&Face { across: 0.99, ..face }));
        assert!((left + width - 1.0).abs() < 1e-9);
        // No face: the middle, and a frame narrower than the cover is filled across and cut short.
        let (left, _, width, height) = crop_for(0.5, None);
        assert!(left == 0.0 && width == 1.0 && height < 1.0);
    }

    #[test]
    fn a_dark_picture_is_lifted_a_little_and_a_light_one_is_left_as_it_is() {
        let crop = (0.1, 0.0, 0.5, 1.0);
        assert!(finish_filter(crop, 30.0).contains("colorchannelmixer=rr=1.500"));
        assert!(finish_filter(crop, 50.0).contains("rr=1.400"));
        assert!(!finish_filter(crop, 90.0).contains("colorchannelmixer"));
        assert!(finish_filter(crop, 90.0).contains("scale=1080:1120:flags=lanczos"));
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
