//! The render planner: a clip file turned into one ffmpeg job that does everything in a single pass.
//!
//! The picture is cut into stretches on whole frames: where a kept part starts or ends, where the layout changes and where
//! the zoom changes. Each stretch is cropped, resized with a sharp method and placed on the frame by its layout
//! (the clip file's own crops and placements, which `layouts` wrote on the 1080 x 1920 frame), and the stretches are
//! joined. The frame is the size asked for: the placements are scaled to it here, and the crops are in pixels of the video,
//! so one plan fits every size. The caption pictures (drawn at 1080 x 1920) are scaled to it and laid over the joined
//! picture, and the sound track made for the clip is its sound.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::bound::{self, looped_still};
use super::cuts;
use super::effects;
use super::mature;
use super::reveal;
use super::settings::Settings;
use super::size::{draws_own_captions, Size};
use super::source::{frame_spans, lead_span, total_frames, Colour, FrameSpan, Picture};
use super::stage::{self, Blur, Piece};
use super::Mode;
use crate::clips::{Background, ClipFile, Opening, OpeningKind, Part, Rect, Zoom};
use crate::intake::media::guard_inputs;
use crate::layouts::kinds::speaker_focus::zoomed;
use crate::layouts::slot::Area;
use crate::problem::{Code, Problem};

/// The frame the layouts are planned on and the caption pictures are drawn on.
pub const WIDTH: u32 = 1080;
pub const HEIGHT: u32 = 1920;

/// Layouts the planner can draw.
const SPEAKER_FOCUS: &str = "speaker_focus";
const FACECAM_ABOVE_GAMEPLAY: &str = "facecam_above_gameplay";
const GAMEPLAY_ABOVE_FACECAM: &str = "gameplay_above_facecam";
const GAME_WITH_INSET: &str = "game_with_inset";
const GAME_WITH_WINDOW: &str = "game_with_window";
const GAME_ONLY: &str = "game_only";
const GAME_BOX_WITH_CAMERA: &str = "game_box_with_camera";
const CAMERA_BAND: &str = "camera_band";
const FULL_FRAME_ON_BLUR: &str = "full_frame_on_blur";
const BAND_ON_BLACK: &str = "band_on_black";
const FULL_FRAME_ON_DARK: &str = "full_frame_on_dark";
const TWO_UP: &str = "two_up";
const THREE_UP: &str = "three_up";
const PICTURE_IN_PICTURE: &str = "picture_in_picture";
const SIDE_BY_SIDE: &str = "side_by_side";
const GRID_OF_FOUR: &str = "grid_of_four";
const POST_CARD: &str = "post_card";
const NEWS_CARD: &str = "news_card";

/// One stretch of the picture that is drawn one way.
#[derive(Debug, Clone, PartialEq)]
pub struct Stretch {
    /// The number of its first frame in the picture file.
    pub first: i64,
    pub frames: i64,
    /// Which of the clip's parts shows it, and the zoom it is at.
    pub part: usize,
    pub zoom: f64,
}

/// What ffmpeg is to be run with.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub args: Vec<String>,
    /// The text of the list that gives the caption pictures their times, when there are captions. It is to be written to
    /// the file [`Wanted::listing_path`] names before ffmpeg runs.
    pub listing: Option<String>,
    /// The same for the pictures that go behind the speaker, to be written to [`behind_listing`] of that file.
    pub behind: Option<String>,
    /// How many frames the finished video has: the lead when it opens with its best moment, the clip, and its end card.
    pub frames: i64,
    /// How long the end card is, in seconds: the finished video is that much longer than the clip.
    pub extra_seconds: f64,
}

/// What the caption program wrote for one clip: when each picture is on screen.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
pub struct CaptionList {
    pub frames: Vec<CaptionFrame>,
    /// The caption style the pictures were drawn in, and their frame rate: what a second drawing of them (at 4K) must be given to come out the same.
    #[serde(default)]
    pub style: Option<String>,
    #[serde(default)]
    pub fps: Option<f64>,
    /// The width the pictures were drawn at; 1080 when the list does not say. Pictures drawn at the size of the frame are laid on
    /// as they are, the others are scaled to it.
    #[serde(default)]
    pub width: Option<u32>,
    /// The picture of the end card's text, when the clip has one: a transparent 1080 x 1920 picture in the same folder.
    #[serde(default)]
    pub endcard: Option<String>,
    /// The news ticker, when the clip has one: a strip that slides to the left under the pictures instead of being a picture of its own at every frame.
    #[serde(default)]
    pub ticker: Option<TickerStrip>,
    /// The pictures that go behind the speaker (captions placed there), when the clip has any: a list like `frames`, for the whole clip. They are laid on
    /// the picture before the person is put back over them (`Wanted::matte`); with no matte they are laid on like the others, under them.
    #[serde(default)]
    pub behind: Vec<CaptionFrame>,
}

/// The strip the captions program drew for a news ticker (`packages/captions/src/template.ts`, `Ticker`): the red bar with the title repeated along it, a
/// picture in the same folder as the caption pictures, drawn at the pictures' width. The sizes are those of the 1080-wide frame.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct TickerStrip {
    pub file: String,
    /// Where the bar goes from the top of the frame, and how tall it is.
    pub y: f64,
    pub height: f64,
    /// Pixels a second the text moves to the left, and after how many pixels it repeats.
    pub speed: f64,
    pub period: f64,
    /// The frame rate the moves are whole pixels at.
    pub fps: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
pub struct CaptionFrame {
    pub start: f64,
    pub end: f64,
    pub file: String,
}

/// Which encoders this ffmpeg has, since a build without x264 cannot make the final quality the usual way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Encoders {
    pub x264: bool,
    /// The Mac's own H.264 encoder (`h264_videotoolbox`).
    pub videotoolbox: bool,
    /// The Mac's own H.265 encoder (`hevc_videotoolbox`), for 4K at more frames a second than H.264 holds.
    pub hevc_videotoolbox: bool,
}

/// A stretch of the finished video (the lead when it has one, the clip, its end card), as frames: `from` up to, not including, `to`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub from: i64,
    pub to: i64,
}

/// Which part of a job is made. The draft makes each piece in two: the picture first (cut, cropped, scaled and placed), then the rest
/// (effects, captions, the encoder for the look) from that, so that a change to an effect, a look or the captions does not decode and
/// scale the source again, which is most of the work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    /// All of it, from the source to the finished file.
    #[default]
    Whole,
    /// The picture of the stretch, as a file to make the rest from: no effects, no captions, no sound.
    Base,
    /// Everything after the picture, made from [`Wanted::base`].
    Finish,
}

/// The clip's matte (`crate::matte`), for a look that puts something between the speaker and what is behind them.
#[derive(Debug, Clone, Copy)]
pub struct Standing<'a> {
    /// The grey video: a frame for each frame of the clip, white where a person is, in the shape of the clip's video.
    pub file: &'a Path,
    pub width: u32,
    pub height: u32,
    /// The stretches of the clip (seconds, from and to) where it is not good enough to draw with.
    pub poor: &'a [(f64, f64)],
}

/// Where the list of the pictures that go behind the speaker is written, next to the list of the others at `listing`.
pub fn behind_listing(listing: &Path) -> PathBuf {
    PathBuf::from(format!("{}.behind", listing.display()))
}

pub struct Wanted<'a> {
    pub clip: &'a ClipFile,
    pub picture: &'a Picture,
    pub captions: Option<(&'a Path, &'a CaptionList)>,
    /// The clip's matte, when its style draws with one and it has one.
    pub matte: Option<Standing<'a>>,
    /// The clip's sound track; with none, the video has no sound (a piece of a draft, which is given its sound when joined).
    pub sound: Option<&'a Path>,
    /// Only this stretch of the video is made, on a clock of its own that starts at 0 (see [`Window`]).
    pub window: Option<Window>,
    pub stage: Stage,
    /// For [`Stage::Finish`]: the file [`Stage::Base`] made for the same window.
    pub base: Option<&'a Path>,
    /// Where ffmpeg writes (a partial file, finished by the caller).
    pub out: &'a Path,
    /// Where the caption list is written, when there are captions.
    pub listing_path: &'a Path,
    pub mode: Mode,
    /// The size of the finished video.
    pub size: Size,
    pub encoders: Encoders,
}

fn bad_layout(clip: &ClipFile, layout: &str) -> Problem {
    Problem::new(
        Code::NoLayouts,
        format!(
            "The clip {} has no planned layout \"{layout}\" to draw.",
            clip.id
        ),
    )
    .fix("Plan the layouts first.")
    .about(clip.id.clone())
}

/// The part that shows the moment `at` of the source video.
pub(super) fn part_at(parts: &[Part], at: f64) -> usize {
    parts
        .iter()
        .rposition(|part| part.start <= at + 1e-6)
        .unwrap_or(0)
}

fn zoom_at(zooms: &[Zoom], at: f64) -> f64 {
    zooms
        .iter()
        .filter(|zoom| zoom.at <= at + 1e-6)
        .max_by(|a, b| a.at.total_cmp(&b.at))
        .map_or(1.0, |zoom| zoom.zoom)
}

/// The stretches of the clip, in order, each on whole frames.
pub fn stretches(clip: &ClipFile, spans: &[FrameSpan], fps: f64) -> Vec<Stretch> {
    let mut all: Vec<Stretch> = Vec::new();
    for span in spans {
        let to_frame =
            |at: f64| (((at - span.from) * fps).round() as i64).clamp(1, span.count.max(1) - 1);
        let mut edges: BTreeSet<i64> = BTreeSet::from([0, span.count]);
        let inside = |at: f64| at > span.from && at < span.from + span.count as f64 / fps;
        edges.extend(
            clip.parts
                .iter()
                .map(|part| part.start)
                .filter(|at| inside(*at))
                .map(to_frame),
        );
        edges.extend(
            clip.zooms
                .iter()
                .map(|zoom| zoom.at)
                .filter(|at| inside(*at))
                .map(to_frame),
        );
        let edges: Vec<i64> = edges.into_iter().collect();
        let mut these: Vec<Stretch> = Vec::new();
        for pair in edges.windows(2) {
            // Decided at the middle of the stretch's first frame.
            let at = span.from + (pair[0] as f64 + 0.5) / fps;
            let (part, zoom) = (part_at(&clip.parts, at), zoom_at(&clip.zooms, at));
            match these.last_mut() {
                Some(previous) if previous.part == part && previous.zoom == zoom => {
                    previous.frames += pair[1] - pair[0]
                }
                _ => these.push(Stretch {
                    first: span.first + pair[0],
                    frames: pair[1] - pair[0],
                    part,
                    zoom,
                }),
            }
        }
        all.extend(these);
    }
    all
}

/// The part of `all` that falls in the window, cut to its edges.
fn within(all: Vec<Stretch>, window: Window) -> Vec<Stretch> {
    let mut at = 0;
    let mut kept = Vec::new();
    for stretch in all {
        let (from, to) = (at.max(window.from), (at + stretch.frames).min(window.to));
        if to > from {
            kept.push(Stretch {
                first: stretch.first + (from - at),
                frames: to - from,
                ..stretch
            });
        }
        at += stretch.frames;
    }
    kept
}

/// The caption pictures that show over the window, on its own clock, which starts at 0. Each frame of the window is given the
/// picture that the whole clip's list shows at it (a picture comes on at the frame nearest its time, as `fps` places it in the
/// export), so a window's list is the same whatever the clip's clock is before it. Frames after the last picture have none.
pub fn captions_in(list: &CaptionList, fps: f64, window: Window) -> CaptionList {
    CaptionList {
        frames: frames_in(&list.frames, fps, window),
        width: list.width,
        endcard: list.endcard.clone(),
        ticker: list.ticker.clone(),
        style: list.style.clone(),
        fps: list.fps,
        behind: frames_in(&list.behind, fps, window),
    }
}

fn frames_in(all: &[CaptionFrame], fps: f64, window: Window) -> Vec<CaptionFrame> {
    if all.is_empty() {
        return Vec::new();
    }
    let mut at = 0.0;
    let begins: Vec<i64> = all
        .iter()
        .map(|frame| {
            let begin = (at * fps).round() as i64;
            at += (frame.end - frame.start).max(0.001);
            begin
        })
        .collect();
    let ends = (at * fps).round() as i64;
    let mut frames: Vec<CaptionFrame> = Vec::new();
    for n in window.from..window.to.min(ends) {
        let index = begins
            .partition_point(|begin| *begin <= n)
            .saturating_sub(1);
        let file = &all[index].file;
        let seconds = |frame: i64| (frame - window.from) as f64 / fps;
        match frames.last_mut() {
            Some(last) if last.file == *file => last.end = seconds(n + 1),
            _ => frames.push(CaptionFrame {
                start: seconds(n),
                end: seconds(n + 1),
                file: file.clone(),
            }),
        }
    }
    frames
}

/// A rectangle of the clip's video in pixels of the picture file, on even numbers and inside the picture.
fn pixels(rect: Rect, (sx, sy): (f64, f64), picture: &Picture) -> (u32, u32, u32, u32) {
    let even = |value: f64| (value.floor() as u32) & !1;
    let x = even(f64::from(rect.x) * sx).min(picture.width.saturating_sub(2));
    let y = even(f64::from(rect.y) * sy).min(picture.height.saturating_sub(2));
    let (w, h) = (
        even(f64::from(rect.width) * sx).max(2),
        even(f64::from(rect.height) * sy).max(2),
    );
    (x, y, w.min(picture.width - x), h.min(picture.height - y))
}

/// Where a piece goes on the frame of `size`, on even numbers. The planned place is on the 1080 frame; its edges are what is
/// scaled, so that pieces that touch there touch here.
pub(super) fn placement(
    clip: &ClipFile,
    layout: &str,
    piece: &str,
    size: Size,
) -> Result<(u32, u32, u32, u32)> {
    let area = clip
        .layout_settings
        .get(layout)
        .and_then(|settings| settings.get("placement"))
        .and_then(|placement| placement.get(piece))
        .and_then(|area| serde_json::from_value::<Rect>(area.clone()).ok())
        .ok_or_else(|| bad_layout(clip, layout))?;
    let even = |value: u32| value & !1;
    let (x, y, w, h) = (
        even(area.x),
        even(area.y),
        even(area.width).max(2),
        even(area.height).max(2),
    );
    if size == Size::default() {
        return Ok((x, y, w, h));
    }
    let to_size = |edge: u32| (f64::from(edge) * size.scale() / 2.0).round() as u32 * 2;
    let (left, top) = (to_size(x), to_size(y));
    Ok((
        left,
        top,
        (to_size(x + w) - left).max(2),
        (to_size(y + h) - top).max(2),
    ))
}

fn crop_of(part: &Part, clip: &ClipFile, name: &str) -> Result<Rect> {
    part.crop
        .get(name)
        .copied()
        .ok_or_else(|| bad_layout(clip, &part.layout).into())
}

/// `crop=` for a rectangle.
fn crop_filter((x, y, w, h): (u32, u32, u32, u32)) -> String {
    format!("crop={w}:{h}:{x}:{y}")
}

/// Scales to the size of a placement and, when that is not the whole frame, puts it on black.
fn place_filter(
    (x, y, w, h): (u32, u32, u32, u32),
    resize: &str,
    size: Size,
    frame_height: u32,
    sharpen: bool,
) -> String {
    // A piece enlarged a lot is sharpened lightly, after the scale and before the black round it.
    let scale = format!(
        "scale={w}:{h}:flags={resize}{}",
        if sharpen {
            format!(",{}", stage::SHARPEN)
        } else {
            String::new()
        }
    );
    if (x, y, w, h) == (0, 0, size.width(), frame_height) {
        scale
    } else {
        format!(
            "{scale},pad={}:{frame_height}:{x}:{y}:color=black",
            size.width()
        )
    }
}

/// A pop-up patch this big (pixels of the picture) is smoothed after `delogo`, which leaves streaks over a wide area. A logo is small, and
/// the smoothing copies the whole picture for every frame, so it is left out for logos.
const SMOOTH_FROM: u32 = 30_000;

/// The filters that patch over the show's own logos and pop-ups on the source picture of one stretch, from `[u{n}]` to `[t{n}]`: `delogo`
/// fills a box from the pixels round it, and a pop-up is patched only for the seconds it is on. None when the stretch has nothing to
/// patch over. The patches are in pixels of the video; the layouts then crop this picture, so the dark copy behind a band is clean too.
fn patches(n: usize, stretch: &Stretch, wanted: &Wanted, last: &str) -> Vec<String> {
    let (clip, picture) = (wanted.clip, wanted.picture);
    let fps = picture.fps_value();
    let start = picture.source_start + picture.first_frame_at + stretch.first as f64 / fps;
    let end = start + stretch.frames as f64 / fps;
    let scale = (
        f64::from(picture.width) / f64::from(clip.video.width),
        f64::from(picture.height) / f64::from(clip.video.height),
    );
    // Each box that is on during the stretch: its place in the picture and when it is on, on the stretch's clock.
    let boxes: Vec<_> = clip
        .patches
        .iter()
        .filter(|patch| {
            patch.from.is_none_or(|from| from < end) && patch.to.is_none_or(|to| to > start)
        })
        .filter_map(|patch| {
            let (x, y, w, h) = pixels(patch.rect, scale, picture);
            // `delogo` wants the box strictly inside the picture.
            let (x, y) = (x.max(2), y.max(2));
            let (w, h) = (
                w.min(picture.width.saturating_sub(x + 2)),
                h.min(picture.height.saturating_sub(y + 2)),
            );
            let enable = match (patch.from, patch.to) {
                (None, None) => String::new(),
                (from, to) => format!(
                    ":enable='between(t,{:.3},{:.3})'",
                    from.map_or(0.0, |from| (from - start).max(0.0)),
                    to.map_or(1e9, |to| to - start)
                ),
            };
            (w >= 4 && h >= 4).then_some((x, y, w, h, enable))
        })
        .collect();
    let mut graph = Vec::new();
    for (k, (x, y, w, h, enable)) in boxes.iter().enumerate() {
        let timed = !enable.is_empty();
        let input = if k == 0 {
            format!("u{n}")
        } else {
            format!("c{n}_{}", k - 1)
        };
        let output = if k + 1 == boxes.len() {
            format!("{last}{n}")
        } else {
            format!("c{n}_{k}")
        };
        let blur = (w.min(h) / 4).saturating_sub(1).min(24);
        graph.push(if timed && w * h >= SMOOTH_FROM && blur >= 1 {
            format!(
                "[{input}]delogo=x={x}:y={y}:w={w}:h={h}{enable},split[p{n}_{k}][q{n}_{k}];[q{n}_{k}]crop={w}:{h}:{x}:{y},boxblur={blur}:3[r{n}_{k}];[p{n}_{k}][r{n}_{k}]overlay={x}:{y}{enable}[{output}]"
            )
        } else {
            format!("[{input}]delogo=x={x}:y={y}:w={w}:h={h}{enable}[{output}]")
        });
    }
    graph
}

/// The filters that blur the gameplay of one stretch for the seconds of it that are an 18+ part of the clip (`ClipFile::mature`, unless the clip's blur is off),
/// from `[w{n}]` (the stretch's picture, after the logos are patched when they are: see `patches`) to `[t{n}]` and, for a layout with a camera of its own,
/// `[tg{n}]` (see `mature::Blurred`). None for a stretch with no such seconds, and for every clip with no 18+ part. This is the one place the blur is made: the
/// preview's pieces, the export and the lead (a stretch of its own, drawn from other source seconds) all come here, and `draw` and `draw_staged` cut the gameplay
/// from the blurred picture.
fn mature_blur(n: usize, stretch: &Stretch, wanted: &Wanted) -> Option<mature::Blurred> {
    let (clip, picture) = (wanted.clip, wanted.picture);
    if !clip.blurs_mature() {
        return None;
    }
    let fps = picture.fps_value();
    let start = picture.source_start + picture.first_frame_at + stretch.first as f64 / fps;
    let scale = (
        f64::from(picture.width) / f64::from(clip.video.width),
        f64::from(picture.height) / f64::from(clip.video.height),
    );
    mature::filters(
        clip,
        n,
        stretch,
        (start, stretch.frames as f64 / fps),
        (0, 0, picture.width, picture.height),
        |rect| pixels(rect, scale, picture),
    )
}

/// The filters that draw one stretch, from the label `[t{n}]` to `[s{n}]`. `blurred_apart` says the gameplay is to be cut from `[tg{n}]`, the picture with the 18+
/// parts blurred, and the camera from `[t{n}]` (see `mature::Blurred::split`).
fn draw(
    n: usize,
    stretch: &Stretch,
    wanted: &Wanted,
    settings: &Settings,
    blurred_apart: bool,
) -> Result<Vec<String>> {
    let (clip, picture) = (wanted.clip, wanted.picture);
    let part = &clip.parts[stretch.part];
    let resize = settings.resize(wanted.mode);
    let scale = (
        f64::from(picture.width) / f64::from(clip.video.width),
        f64::from(picture.height) / f64::from(clip.video.height),
    );
    let layout = part.layout.as_str();
    let size = wanted.size;
    let frame_height = size.frame_height(clip.shape());
    if staged(clip, layout) {
        return draw_staged(n, stretch, wanted, settings, blurred_apart);
    }
    let mut graph = Vec::new();
    match layout {
        // The picture whole (or the close-up) in its place on black: `full_frame_on_dark` has no copy of the picture behind it, so that the
        // canvas under the picture, where the captions are, is plain. The cards' windows are the same (the card is drawn over the black).
        SPEAKER_FOCUS | BAND_ON_BLACK | FULL_FRAME_ON_DARK | GAME_ONLY | CAMERA_BAND
        | POST_CARD | NEWS_CARD => {
            let mut crop = crop_of(part, clip, "picture")?;
            if layout == SPEAKER_FOCUS && stretch.zoom > 1.0 {
                let size = (f64::from(clip.video.width), f64::from(clip.video.height));
                let closer = zoomed(
                    &Area::from(crop),
                    &Area::from(crop_of(part, clip, "focus")?),
                    stretch.zoom,
                    size,
                );
                crop = Rect {
                    x: closer.x as u32,
                    y: closer.y as u32,
                    width: closer.width as u32,
                    height: closer.height as u32,
                };
            }
            let placed = placement(clip, layout, "picture", size)?;
            let place = place_filter(
                placed,
                resize,
                size,
                frame_height,
                sharpens(layout, crop, placed, size),
            );
            graph.push(format!(
                "[t{n}]{},{place},setsar=1[s{n}]",
                crop_filter(pixels(crop, scale, picture)),
            ));
        }
        FACECAM_ABOVE_GAMEPLAY | GAMEPLAY_ABOVE_FACECAM | GAME_WITH_INSET => {
            let (face, game) = (crop_of(part, clip, "face")?, crop_of(part, clip, "game")?);
            let (face_at, game_at) = (
                placement(clip, layout, "face", size)?,
                placement(clip, layout, "game", size)?,
            );
            // The camera is cut from the picture as it is, and the gameplay from the picture with the 18+ parts blurred, when there are two.
            let (a, b) = if blurred_apart {
                (format!("t{n}"), format!("tg{n}"))
            } else {
                graph.push(format!("[t{n}]split=2[a{n}][b{n}]"));
                (format!("a{n}"), format!("b{n}"))
            };
            if layout == GAME_WITH_INSET {
                // The game is placed on the canvas and the camera's small window goes over it.
                graph.push(format!(
                    "[{b}]{},{}[g{n}]",
                    crop_filter(pixels(game, scale, picture)),
                    place_filter(game_at, resize, size, frame_height, false)
                ));
                graph.push(format!(
                    "[{a}]{},scale={}:{}:flags={resize}[f{n}]",
                    crop_filter(pixels(face, scale, picture)),
                    face_at.2,
                    face_at.3
                ));
                graph.push(format!(
                    "[g{n}][f{n}]overlay={}:{},setsar=1[s{n}]",
                    face_at.0, face_at.1
                ));
            } else {
                graph.push(format!(
                    "[{a}]{},{}[f{n}]",
                    crop_filter(pixels(face, scale, picture)),
                    place_filter(face_at, resize, size, frame_height, false)
                ));
                graph.push(format!(
                    "[{b}]{},scale={}:{}:flags={resize}[g{n}]",
                    crop_filter(pixels(game, scale, picture)),
                    game_at.2,
                    game_at.3
                ));
                graph.push(format!(
                    "[f{n}][g{n}]overlay={}:{},setsar=1[s{n}]",
                    game_at.0, game_at.1
                ));
            }
        }
        // Two people, one band above the other on black: the top band is placed on the canvas, the bottom one over it.
        TWO_UP => {
            let (top, bottom) = (crop_of(part, clip, "top")?, crop_of(part, clip, "bottom")?);
            let (top_at, bottom_at) = (
                placement(clip, layout, "top", size)?,
                placement(clip, layout, "bottom", size)?,
            );
            graph.push(format!("[t{n}]split=2[a{n}][b{n}]"));
            graph.push(format!(
                "[a{n}]{},{}[f{n}]",
                crop_filter(pixels(top, scale, picture)),
                place_filter(top_at, resize, size, frame_height, false)
            ));
            graph.push(format!(
                "[b{n}]{},scale={}:{}:flags={resize}[g{n}]",
                crop_filter(pixels(bottom, scale, picture)),
                bottom_at.2,
                bottom_at.3
            ));
            graph.push(format!(
                "[f{n}][g{n}]overlay={}:{},setsar=1[s{n}]",
                bottom_at.0, bottom_at.1
            ));
        }
        FULL_FRAME_ON_BLUR => {
            let shown = crop_of(part, clip, "picture")?;
            let (x, y, w, h) = placement(clip, layout, "picture", size)?;
            let blur = &settings.blur;
            graph.push(format!("[t{n}]split=2[a{n}][b{n}]"));
            // The crop is the frame's own shape: for 9:16 that is `9/32`, for 1:1 `1/2` and for 4:5 `2/5` of the picture's height, twice.
            let shape_height = clip.shape().height();
            let shrink = blur.shrink.max(1);
            graph.push(format!(
                "[a{n}]{}[bg{n}]",
                stage::blurred(
                    (WIDTH, shape_height * 2),
                    (WIDTH / shrink, shape_height / shrink),
                    blur.radius,
                    (size.width(), frame_height),
                    (!blur_fills(clip)).then_some(y + h)
                )
            ));
            graph.push(format!(
                "[b{n}]{},scale={w}:{h}:flags={resize}[fg{n}]",
                crop_filter(pixels(shown, scale, picture))
            ));
            graph.push(format!("[bg{n}][fg{n}]overlay={x}:{y},setsar=1[s{n}]"));
        }
        other => return Err(bad_layout(clip, other).into()),
    }
    Ok(graph)
}

/// Whether a piece of `layout` cut from `crop` (pixels of the video) and shown at `at` is enlarged enough to be sharpened (`stage::SHARPEN_FROM`): the people
/// cut out of a wide shot. Never a gaming layout, whose pictures stay as they are.
fn sharpens(layout: &str, crop: Rect, at: (u32, u32, u32, u32), size: Size) -> bool {
    layout != FACECAM_ABOVE_GAMEPLAY
        && !crate::layouts::slot::GAMING_FRAMES.contains(&layout)
        && f64::from(at.2) / size.scale() / f64::from(crop.width.max(1)) > stage::SHARPEN_FROM
}

/// Whether a blurred copy of the picture fills the whole frame behind everything: when the clip's style says how it is framed or that its background is
/// blurred, and always for a gaming clip (its picture is not given a strip of black under it). A podcast clip with no such style (the engine's own fallback)
/// keeps the plain black under the picture that it always had.
pub fn blur_fills(clip: &ClipFile) -> bool {
    crate::gaming::is_gaming_clip(clip)
        || clip.recipe.as_ref().is_some_and(|recipe| {
            recipe.bg == Some(Background::Blur)
                || recipe.frame.is_some()
                || !recipe.several.is_empty()
        })
}

/// Whether a layout is drawn by [`stage`]: one that has a background or corners the plain filters cannot make (a background of the clip's
/// style, a card with rounded corners, a window), or that is made of more pieces than they place.
fn staged(clip: &ClipFile, layout: &str) -> bool {
    // The cards place the picture in their own window, and their page is drawn over it.
    if matches!(layout, POST_CARD | NEWS_CARD) {
        return false;
    }
    matches!(layout, THREE_UP | PICTURE_IN_PICTURE | SIDE_BY_SIDE | GRID_OF_FOUR | GAME_WITH_WINDOW | GAME_BOX_WITH_CAMERA)
        // Two people cut out of a wide shot are sharpened, which the stage does.
        || (layout == TWO_UP && clip.layout_settings.get(layout).and_then(|settings| settings.get("enlargement")).and_then(serde_json::Value::as_f64).is_some_and(|most| most > stage::SHARPEN_FROM))
        || clip.recipe.as_ref().is_some_and(|recipe| recipe.bg.is_some())
        || clip
            .layout_settings
            .get(layout)
            .is_some_and(|settings| settings.contains_key("corners"))
}

/// The pieces a layout is made of, by the names its placements and its parts' crops use.
fn pieces_of(layout: &str) -> Option<&'static [&'static str]> {
    Some(match layout {
        SPEAKER_FOCUS | BAND_ON_BLACK | FULL_FRAME_ON_DARK | FULL_FRAME_ON_BLUR | GAME_ONLY
        | CAMERA_BAND => &["picture"],
        FACECAM_ABOVE_GAMEPLAY | GAMEPLAY_ABOVE_FACECAM => &["face", "game"],
        // The camera is drawn over the game, so it comes last.
        GAME_WITH_INSET => &["game", "face"],
        GAME_WITH_WINDOW => &["game", "window"],
        GAME_BOX_WITH_CAMERA => &["game", "inset"],
        TWO_UP => &["top", "bottom"],
        THREE_UP => &["top", "middle", "bottom"],
        PICTURE_IN_PICTURE => &["picture", "window"],
        SIDE_BY_SIDE => &["left", "right"],
        GRID_OF_FOUR => &["one", "two", "three", "four"],
        _ => return None,
    })
}

/// A number of the layout's settings that is about a piece (`corners` and `rings`: pixels on the 1080 frame), at the size of the export.
fn pixels_of(clip: &ClipFile, layout: &str, key: &str, piece: &str, size: Size) -> u32 {
    let at_1080 = clip
        .layout_settings
        .get(layout)
        .and_then(|settings| settings.get(key))
        .and_then(|values| values.get(piece))
        .and_then(serde_json::Value::as_f64)
        .unwrap_or(0.0);
    if at_1080 <= 0.0 {
        0
    } else {
        ((at_1080 * size.scale()).round() as u32).max(1)
    }
}

/// The filters that draw one stretch of a layout that is staged: each piece cropped, scaled, rounded and put on the background.
fn draw_staged(
    n: usize,
    stretch: &Stretch,
    wanted: &Wanted,
    settings: &Settings,
    blurred_apart: bool,
) -> Result<Vec<String>> {
    let (clip, picture) = (wanted.clip, wanted.picture);
    let part = &clip.parts[stretch.part];
    let (layout, size) = (part.layout.as_str(), wanted.size);
    let scale = (
        f64::from(picture.width) / f64::from(clip.video.width),
        f64::from(picture.height) / f64::from(clip.video.height),
    );
    let pieces: Vec<Piece> = crops_at(stretch, wanted)?
        .into_iter()
        .map(|(name, crop, at)| Piece {
            sharpen: sharpens(layout, crop, at, size),
            crop: crop_filter(pixels(crop, scale, picture)),
            at,
            radius: pixels_of(clip, layout, "corners", name, size),
            ring: pixels_of(clip, layout, "rings", name, size),
            // The gameplay is cut from the picture with the 18+ parts blurred, when there are two pictures (see `mature::Blurred::split`).
            from: (blurred_apart && mature::is_gameplay(name)).then(|| format!("tg{n}")),
        })
        .collect();
    let lowest = pieces
        .iter()
        .map(|piece| piece.at.1 + piece.at.3)
        .max()
        .unwrap_or(0);
    let blur = Blur {
        shrink: settings.blur.shrink,
        radius: settings.blur.radius,
        plain_from: (!blur_fills(clip)).then_some(lowest),
    };
    let behind = clip
        .recipe
        .as_ref()
        .and_then(|recipe| recipe.bg.clone())
        .unwrap_or(if layout == FULL_FRAME_ON_BLUR {
            Background::Blur
        } else {
            Background::Black
        });
    if let Background::Image { file } = &behind {
        // (A picture of the app's own that has gone from the home folder is put back.)
        crate::studio::art::restore(Path::new(file));
        if !stage::readable(file) {
            return Err(Problem::new(
                Code::BadFile,
                "The background picture of the clip's style is not there.",
            )
            .detail(file.clone())
            .fix("Pick the picture again in the background section, or pick another background.")
            .about(clip.id.clone())
            .into());
        }
    }
    let fps = picture.fps_text();
    let frame = stage::Frame {
        width: size.width(),
        height: size.frame_height(clip.shape()),
        fps_text: &fps,
        frames: stretch.frames,
        resize: settings.resize(wanted.mode),
    };
    Ok(stage::compose(
        n,
        &format!("t{n}"),
        &format!("s{n}"),
        &pieces,
        &behind,
        &blur,
        &frame,
    ))
}

/// The colour matrix the caption pictures are converted with, so that their colours match the picture they are laid on.
fn matrix(colour: &Colour) -> &'static str {
    match colour.space.as_str() {
        "bt470bg" | "smpte170m" => "bt601",
        _ => "bt709",
    }
}

/// `-ss` and `-t` for the picture input and the time of a frame inside it: it is read from just before the first frame it
/// needs, and the time of a frame after that point is not the same as the time of the frame in the whole file.
pub(crate) struct Reading {
    pub(crate) seek: Option<f64>,
    base: i64,
}

impl Reading {
    pub(crate) fn new(first: i64, fps: f64) -> Self {
        if first > 0 {
            Self {
                seek: Some((first as f64 - 0.5) / fps),
                base: first,
            }
        } else {
            Self {
                seek: None,
                base: 0,
            }
        }
    }

    /// Where the frame `frame` of the file begins, in the time the filters see: halfway between it and the one before.
    pub(crate) fn edge(&self, frame: i64, fps: f64) -> f64 {
        let past = (frame - self.base) as f64;
        (if self.seek.is_some() {
            past
        } else {
            past - 0.5
        }) / fps
    }
}

/// Whether the final video is made as H.265 (`hvc1`): 4K at more frames a second than H.264 holds a level phones play (5.1), when the Mac can.
fn is_hevc(wanted: &Wanted, settings: &Settings) -> bool {
    four_k(wanted)
        && wanted.encoders.hevc_videotoolbox
        && wanted.picture.fps_value() > settings.fourk.h264_most_fps
}

/// Whether the final video is made by the 4K recipe: the Mac's hardware encoder, and a bitrate for the size.
fn four_k(wanted: &Wanted) -> bool {
    draws_own_captions(wanted.mode, wanted.size) && wanted.encoders.videotoolbox
}

/// The encoder's arguments.
fn encoder_args(wanted: &Wanted, settings: &Settings) -> Vec<String> {
    let fps = wanted.picture.fps_value();
    let hevc = is_hevc(wanted, settings);
    // How often a picture that can be jumped to is made, in frames: the same for the final video whichever encoder makes it.
    let keyframes = (settings.finished.keyframe_seconds * fps)
        .round()
        .max(1.0)
        .to_string();
    let mut args: Vec<String> = Vec::new();
    let mut add = |items: &[&str]| args.extend(items.iter().map(|item| item.to_string()));
    // Whether the video is H.264 or H.265 for a player to be told so (`-tag:v`): not ffmpeg's own MPEG-4, which is the last resort.
    let mut tagged = true;
    match wanted.mode {
        Mode::Final if four_k(wanted) => {
            if hevc {
                add(&[
                    "-c:v",
                    &settings.fourk.hevc_encoder,
                    "-b:v",
                    &format!("{}k", settings.fourk.hevc_video_kbps),
                    "-profile:v",
                    "main",
                ]);
            } else {
                // Level 5.1 holds 2160 x 3840 up to 30 frames a second, 5.2 up to 60.
                let level = if fps > 30.0 { "5.2" } else { "5.1" };
                add(&[
                    "-c:v",
                    &settings.fourk.encoder,
                    "-b:v",
                    &format!("{}k", settings.fourk.video_kbps),
                    "-profile:v",
                    "high",
                    "-level",
                    level,
                ]);
            }
            add(&["-g", &keyframes, "-allow_sw", "1"]);
        }
        Mode::Draft if wanted.encoders.x264 => {
            let crf = if wanted.stage == Stage::Base {
                settings.draft.base_crf
            } else {
                settings.draft.crf
            };
            add(&[
                "-c:v",
                &settings.draft.encoder,
                "-preset",
                &settings.draft.preset,
                "-crf",
                &crf.to_string(),
                "-g",
                &(fps * 4.0).round().to_string(),
            ]);
        }
        Mode::Final if wanted.encoders.x264 => {
            add(&[
                "-c:v",
                &settings.finished.encoder,
                "-preset",
                &settings.finished.preset,
                "-crf",
                &settings.finished.crf.to_string(),
                "-profile:v",
                "high",
                "-g",
                &keyframes,
            ]);
        }
        // No hardware encoder (a Linux or Windows ffmpeg has no VideoToolbox) and a preview, or neither x264: x264 as fast as a draft piece is made, else
        // ffmpeg's own MPEG-4 at a good constant quality, so that a plan is always one this ffmpeg can run.
        _ if !wanted.encoders.videotoolbox => {
            if wanted.encoders.x264 {
                add(&[
                    "-c:v",
                    &settings.draft.encoder,
                    "-preset",
                    &settings.draft.preset,
                    "-crf",
                    &settings.draft.crf.to_string(),
                    "-profile:v",
                    "high",
                    "-g",
                    &(fps * 4.0).round().to_string(),
                ]);
            } else {
                tagged = false;
                add(&[
                    "-c:v",
                    "mpeg4",
                    "-q:v",
                    "3",
                    "-g",
                    &(fps * 4.0).round().to_string(),
                ]);
            }
        }
        mode => {
            // The bitrates are for 1080 x 1920; a size with more or fewer pixels gets more or less.
            let kbps = f64::from(match mode {
                Mode::Final => settings.finished.fallback_video_kbps,
                Mode::Preview => settings.preview.video_kbps,
                Mode::Draft if wanted.stage == Stage::Base => {
                    settings.draft.base_fallback_video_kbps
                }
                Mode::Draft => settings.draft.fallback_video_kbps,
            }) * wanted.size.scale().powi(2);
            add(&[
                "-c:v",
                &settings.preview.encoder,
                "-b:v",
                &format!("{}k", kbps.round()),
                "-profile:v",
                "high",
                "-allow_sw",
                "1",
            ]);
            if mode == Mode::Draft {
                // A piece has no pictures reordered, so that pieces join with nothing before or after the picture.
                add(&["-bf", "0"]);
            }
        }
    }
    let audio = settings.audio_kbps(wanted.mode);
    let colour = &wanted.picture.colour;
    add(&[
        "-pix_fmt",
        "yuv420p",
        "-colorspace",
        &colour.space,
        "-color_primaries",
        &colour.primaries,
        "-color_trc",
        &colour.transfer,
        "-color_range",
        &colour.range,
    ]);
    add(&["-r", &wanted.picture.fps_text(), "-fps_mode", "cfr"]);
    if tagged {
        add(&["-tag:v", if hevc { "hvc1" } else { "avc1" }]);
    }
    if wanted.sound.is_some() {
        add(&[
            "-c:a",
            "aac",
            "-b:a",
            &format!("{audio}k"),
            "-ar",
            "48000",
            "-ac",
            "2",
        ]);
    } else {
        add(&["-an"]);
    }
    args
}

/// What a clip's recipe asks of the frames around its ends: how many frames at the start hold the opening and the fade up, how many at
/// the end hold the fade to black, and how many the end card adds after the clip. A piece of a draft must hold each whole.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecipeFrames {
    pub opening: i64,
    pub closing: i64,
    pub card: i64,
}

/// Whether an opening is left out because the video starts with a lead (a clip that opens with its best moment). The vertical open takes seconds to uncover the
/// picture and would hide the moment; a flash or a fade up are over soon and stay at the first frame.
fn leaves_out(open: &Opening, leading: bool) -> bool {
    leading && open.kind == OpeningKind::VerticalOpen
}

pub fn recipe_frames(clip: &ClipFile, fps: f64) -> RecipeFrames {
    let Some(recipe) = &clip.recipe else {
        return RecipeFrames::default();
    };
    let frames = |seconds: f64| (seconds * fps).round() as i64;
    RecipeFrames {
        opening: recipe
            .opening
            .as_ref()
            .filter(|open| !leaves_out(open, clip.lead().is_some()))
            .map_or(0, |open| match open.kind {
                OpeningKind::FadeUp => frames(open.seconds) + 1,
                _ => frames(open.lead + open.seconds).max(1) + 1,
            }),
        closing: recipe
            .ending
            .fade_out
            .map_or(0, |seconds| frames(seconds) + 1),
        card: recipe
            .ending
            .card
            .as_ref()
            .map_or(0, |card| frames(card.seconds).max(1)),
    }
}

/// The cuts of the clip that its style draws a move over which needs the frames on both sides in one job (a dissolve, a slide), as the first frame after
/// each, and how many frames either side of a cut the move needs. No cuts for a clip without such a move.
pub fn held_cuts(clip: &ClipFile, spans: &[FrameSpan], fps: f64) -> (Vec<i64>, i64) {
    let Some(kind) = clip
        .recipe
        .as_ref()
        .and_then(|recipe| recipe.cuts)
        .filter(|kind| cuts::reach(*kind, fps) > 0)
    else {
        return (Vec::new(), 0);
    };
    (
        cuts::frames_of(clip, &stretches(clip, spans, fps), fps),
        cuts::reach(kind, fps),
    )
}

/// The ffmpeg job for one clip, or for a window of it (see [`Window`] and [`Stage`]).
pub fn build(wanted: &Wanted, settings: &Settings) -> Result<Plan> {
    let (clip, picture) = (wanted.clip, wanted.picture);
    let fps = picture.fps_value();
    let spans = frame_spans(clip, picture);
    if spans.is_empty() || spans[0].first < 0 {
        return Err(Problem::new(
            Code::BadFile,
            format!(
                "The picture file does not reach the start of the clip {}.",
                clip.id
            ),
        )
        .fix("Download the clip parts again.")
        .about(clip.id.clone())
        .into());
    }
    let all = stretches(clip, &spans, fps);
    let clip_frames = total_frames(&spans);
    // The lead: the video starts with the clip's best moment, `lead_frames` long, and the clip follows it from its first frame. Everything below that is
    // about the clip itself (its stretches, its cuts, its matte) stays on the clip's clock; what is about the video (the windows, the fades, the card, the
    // captions' times) is on the video's, which is the lead's frames longer.
    let lead = lead_span(clip, picture);
    let lead_frames = lead.map_or(0, |lead| lead.span.count);
    let lead_all = lead
        .map(|lead| stretches(clip, &[lead.span], fps))
        .unwrap_or_default();
    let video_frames = lead_frames + clip_frames;
    let fps_text = picture.fps_text();
    // What the picture does at its cuts, when the style says (a dissolve, a slide, a dip), and where they are on the video. The join of the lead and the clip
    // is a plain cut and is not in the list.
    let cut_move = clip
        .recipe
        .as_ref()
        .and_then(|recipe| recipe.cuts)
        .filter(|kind| !kind.with_captions());
    let cut_frames: Vec<i64> = cut_move
        .map(|_| cuts::frames_of(clip, &all, fps))
        .unwrap_or_default()
        .into_iter()
        .map(|at| at + lead_frames)
        .collect();
    let canvas = reveal::Canvas {
        size: wanted.size,
        shape: clip.shape(),
        fps,
        fps_text: &fps_text,
        drawn_at: wanted
            .captions
            .and_then(|(_, list)| list.width)
            .unwrap_or(WIDTH),
    };
    let (opening, whole_tail, card_image) =
        finishing(wanted, canvas, video_frames as f64 / fps, lead.is_some())?;
    let card_frames = whole_tail.as_ref().map_or(0, reveal::Tail::card_frames);
    // A window is cut from the whole video's stretches, so that what it shows is the same whatever is around it.
    let total = video_frames + card_frames;
    let window = wanted.window.map(|window| Window {
        from: window.from.clamp(0, total),
        to: window.to.clamp(0, total),
    });
    if window.is_some_and(|window| window.from < video_frames && window.to > video_frames) {
        return Err(Problem::new(
            Code::BadInput,
            "A stretch of the clip cannot run from the clip into its end card.",
        )
        .about(clip.id.clone())
        .into());
    }
    // The end card is a stretch of its own: black, with its picture faded in. It reads nothing of the clip's picture.
    if window.is_some_and(|window| window.from >= video_frames && window.to > window.from) {
        return card_job(
            wanted,
            canvas,
            whole_tail.as_ref(),
            card_image.as_deref(),
            settings,
        );
    }
    let stage = wanted.stage;
    // The stretches that are shown: those of the lead first, then those of the clip. A window of the video is cut from each on its own clock.
    let (shown_lead, shown_clip) = match window {
        Some(window) => (
            within(
                lead_all,
                Window {
                    from: window.from.min(lead_frames),
                    to: window.to.min(lead_frames),
                },
            ),
            within(
                all,
                Window {
                    from: (window.from - lead_frames).max(0),
                    to: (window.to - lead_frames).max(0),
                },
            ),
        ),
        None => (lead_all, all),
    };
    let lead_shown = shown_lead.len();
    let shown: Vec<Stretch> = shown_lead.into_iter().chain(shown_clip).collect();
    if shown.is_empty() {
        return Err(Problem::new(
            Code::BadInput,
            "That stretch of the clip has no frames in it.",
        )
        .about(clip.id.clone())
        .into());
    }
    // The picture file is read forward from one place. The lead is later in it than the clip's first frame, so a job that draws both reads it twice: the
    // clip from the first input and the lead from one of its own, put last so that no other input moves. (Read from one place, ffmpeg would hold every
    // frame between the clip's start and the moment, which at 1080 is gigabytes.)
    let two_readings = lead_shown > 0 && lead_shown < shown.len() && stage != Stage::Finish;
    let main = if two_readings {
        &shown[lead_shown..]
    } else {
        &shown[..]
    };
    let reading = Reading::new(main[0].first, fps);
    let last_frame = main
        .iter()
        .map(|stretch| stretch.first + stretch.frames)
        .max()
        .unwrap_or(0);
    let lead_reading = two_readings.then(|| Reading::new(shown[0].first, fps));
    let lead_last_frame = shown[..lead_shown]
        .iter()
        .map(|stretch| stretch.first + stretch.frames)
        .max()
        .unwrap_or(0);
    let frames: i64 = match window {
        Some(_) => shown.iter().map(|stretch| stretch.frames).sum(),
        None => total,
    };
    let seconds = frames as f64 / fps;
    let offset = window.map_or(0, |window| window.from);
    // What goes over the finished picture: the fades (of the stretch, on its clock) and, for the whole clip, the end card.
    let tail = match window {
        Some(window) => whole_tail
            .as_ref()
            .map(|tail| {
                tail.within(
                    (offset - lead_frames) as f64 / fps,
                    lead_frames as f64 / fps,
                    (window.to - window.from) as f64 / fps,
                    clip_frames as f64 / fps,
                )
            })
            .filter(|tail| !tail.chain.is_empty()),
        None => whole_tail,
    }
    .filter(|_| stage != Stage::Base);
    // The opening is at the start of the clip: only the stretch that starts there has it (it holds all of the opening: see `preview`).
    let opening = opening.filter(|_| window.is_none_or(|window| window.from == 0));

    // The stretches are drawn from the source, unless that was done already and kept as the base.
    let drawn = if stage == Stage::Finish {
        &[][..]
    } else {
        &shown[..]
    };
    let count = drawn.len();
    let windowed_captions = match (window, wanted.captions) {
        (Some(window), Some((folder, list))) => Some((folder, captions_in(list, fps, window))),
        _ => None,
    };
    let captions: Option<(&Path, &CaptionList)> = match (&windowed_captions, wanted.captions) {
        (Some((folder, list)), _) => Some((*folder, list)),
        (None, Some(whole)) if window.is_none() => Some(whole),
        _ => None,
    }
    .filter(|(_, list)| stage != Stage::Base && !list.frames.is_empty());
    // The inputs are the picture, the captions when there are any, the news ticker's strip, the sound when there is any; the end card's picture comes after them,
    // then the pictures that go behind the speaker, and last the picture again for the lead.
    let sound_input = 1
        + usize::from(captions.is_some())
        + usize::from(captions.is_some_and(|(_, list)| list.ticker.is_some()));
    let card_input = sound_input + usize::from(wanted.sound.is_some());
    let card_image = card_image.filter(|_| window.is_none());
    let behind_input = card_input + usize::from(card_image.is_some() && tail.is_some());
    let lead_input =
        behind_input + usize::from(captions.is_some_and(|(_, list)| !list.behind.is_empty()));
    let mut graph: Vec<String> = Vec::new();
    // One reading of the picture file as many branches as stretches: the lead's from its own reading when there are two.
    let mut branches = |input: String, from: usize, to: usize| match to - from {
        0 => {}
        1 => graph.push(format!("[{input}]null[v{from}]")),
        many => graph.push(format!(
            "[{input}]split={many}{}",
            (from..to).map(|n| format!("[v{n}]")).collect::<String>()
        )),
    };
    if two_readings {
        branches("0:v".into(), lead_shown, count);
        branches(format!("{lead_input}:v"), 0, lead_shown);
    } else {
        branches("0:v".into(), 0, count);
    }
    // The frames of the finished clip before the stretch being drawn, and where the stand-ins for one-frame stretches fall.
    let mut before = 0;
    let mut stand_ins: Vec<i64> = Vec::new();
    for (n, stretch) in drawn.iter().enumerate() {
        let reading = match &lead_reading {
            Some(lead_reading) if n < lead_shown => lead_reading,
            _ => &reading,
        };
        let from = reading.edge(stretch.first, fps);
        // `concat` takes how long a stretch is from the spacing of its frames, so a stretch of one frame would have no length and the
        // next would start on top of it, and `fps` would drop one of the two. Such a stretch is cut with the frame after it, which
        // is half a frame later, and the pair is as long as one frame to `concat`; the stand-in is taken out again below.
        let (to, set) = if stretch.frames == 1 {
            stand_ins.push(before);
            (reading.edge(stretch.first + 2, fps), "(PTS-STARTPTS)/2")
        } else {
            (
                reading.edge(stretch.first + stretch.frames, fps),
                "PTS-STARTPTS",
            )
        };
        // The source picture of the stretch: the show's own logos patched over (`u`), then the 18+ parts blurred (`w`), whichever the stretch has.
        let blurred = mature_blur(n, stretch, wanted);
        let covered = patches(
            n,
            stretch,
            wanted,
            if blurred.is_some() { "w" } else { "t" },
        );
        let first = match (covered.is_empty(), blurred.is_some()) {
            (false, _) => 'u',
            (true, true) => 'w',
            (true, false) => 't',
        };
        graph.push(format!(
            "[v{n}]trim=start={from:.6}:end={to:.6},setpts={set}[{first}{n}]"
        ));
        graph.extend(covered);
        let split = blurred.as_ref().is_some_and(|blurred| blurred.split);
        graph.extend(blurred.into_iter().flat_map(|blurred| blurred.graph));
        graph.extend(draw(n, stretch, wanted, settings, split)?);
        before += stretch.frames;
    }
    // A stand-in is half a frame after its frame, a quarter of a frame from any frame that stays.
    let stand_ins: String = stand_ins
        .iter()
        .map(|at| {
            format!(
                "select='not(between(t,{:.6},{:.6}))',",
                (*at as f64 + 0.25) / fps,
                (*at as f64 + 0.75) / fps
            )
        })
        .collect();
    let joined: String = (0..count).map(|n| format!("[s{n}]")).collect();
    let fx = if stage == Stage::Base {
        effects::Built::default()
    } else {
        effects::build(
            clip,
            &effects::Clock::new(&spans, fps),
            effects::Frame {
                size: wanted.size,
                shape: clip.shape(),
                fps,
            },
            &settings.effects,
            matrix(&picture.colour),
            window.map(|_| effects::Window {
                shift: (offset - lead_frames) as f64 / fps,
                seconds,
            }),
            lead_frames as f64 / fps,
        )
    };
    // The progress bar goes over the captions, so it comes last of the picture's own; the fades and the end card go over all of it.
    let last = if tail.is_some() { "comp" } else { "vout" };
    let finished = if fx.bar.is_some() { "plain" } else { last };
    let opened = if captions.is_some() { "base" } else { finished };
    // An opening that uncovers the picture works on the picture before the captions are laid over it.
    let opens = opening
        .as_ref()
        .filter(|_| stage != Stage::Base)
        .and_then(|(open, area)| {
            reveal::opening(
                open,
                *area,
                canvas,
                frames,
                clip.recipe.as_ref().and_then(|recipe| recipe.bg.as_ref()),
                "raw",
                opened,
            )
        });
    let joined_into = if opens.is_some() { "raw" } else { opened };
    // The moves at the cuts are drawn on the picture after its effects, before it is opened and the captions go over it; the dip goes over the captions too.
    let cut_frame = cuts::Frame {
        fps,
        size: (wanted.size.width(), wanted.size.frame_height(clip.shape())),
        area: slide_area(clip, wanted.size),
        from: offset,
        frames: frames.min(video_frames - offset),
    };
    let cut_move = cut_move.filter(|_| stage != Stage::Base);
    let cut_graph =
        cut_move.and_then(|kind| cuts::picture(kind, &cut_frames, cut_frame, "cut", joined_into));
    let dip = cut_move.and_then(|kind| cuts::over_all(kind, &cut_frames, cut_frame));
    let joined_into = if cut_graph.is_some() {
        "cut"
    } else {
        joined_into
    };
    let join = if count == 1 {
        String::new()
    } else {
        format!("concat=n={count}:v=1:a=0,")
    };
    let effects_chain = if fx.chain.is_empty() {
        String::new()
    } else {
        format!(",{},format=yuv420p", fx.chain)
    };
    let source = if stage == Stage::Finish {
        "[0:v]setpts=PTS-STARTPTS,".to_string()
    } else {
        format!("{joined}{join}{stand_ins}")
    };
    // What goes between the speaker and what is behind them: the pictures drawn for there (captions behind the speaker) and the line round the speaker,
    // with the speaker put back over them from the clip's matte. It is done on the picture as it was laid out, before its effects, so that a zoom or a shake
    // moves the words with the room they stand in. With pictures for behind the speaker and no matte to stand them behind (it has gone since they were
    // drawn), they are laid on the picture all the same, under the others, and nobody is put back over them.
    let behind = captions.filter(|(_, list)| !list.behind.is_empty());
    let cutout = clip
        .recipe
        .as_ref()
        .and_then(|recipe| recipe.cutout.as_ref());
    let stands = wanted
        .matte
        .filter(|_| stage != Stage::Base && (cutout.is_some() || behind.is_some()));
    let composed = stands.is_some() || behind.is_some();
    graph.push(format!(
        "{source}fps={},format=yuv420p{}[{}]",
        picture.fps_text(),
        if composed { "" } else { &effects_chain },
        if stage == Stage::Base {
            "vout"
        } else if composed {
            "laid"
        } else {
            joined_into
        }
    ));
    graph.extend(cut_graph.into_iter().flatten());
    graph.extend(opens.into_iter().flatten());
    let mut listing = None;
    let mut behind_text = None;
    let mut ticker_file: Option<PathBuf> = None;
    if let Some((folder, list)) = captions {
        // The pictures are 1080 x 1920 unless they were drawn at the size asked for. For another size they are scaled with their colours
        // weighted by their opacity, so that the edge of a letter does not take on the black of the clear pixels around it.
        let drawn_at = canvas.drawn_at;
        let same_width = drawn_at == wanted.size.width();
        let resize = if same_width {
            String::new()
        } else {
            weighted_scale(&format!(
                "{}:{}",
                wanted.size.width(),
                wanted.size.frame_height(clip.shape())
            ))
        };
        // The colours are converted before `fps`, which repeats pictures to every frame: there are a few hundred different pictures and thousands of frames.
        graph.push(format!("[{CAPTIONS_INPUT}:v]{resize}format=rgba,scale=out_color_matrix={}:out_range=tv:flags=bicubic,format=yuva420p,fps={}[cap]", matrix(&picture.colour), picture.fps_text()));
        // The news ticker slides along under the captions, which are drawn with a hole where it goes.
        let under = if let Some(strip) = &list.ticker {
            let factor = f64::from(wanted.size.width()) / f64::from(WIDTH);
            let from = window.map_or(0, |window| window.from);
            // The strip is scaled by the same share as the pictures (not to the size of the frame, as they are).
            let share = f64::from(wanted.size.width()) / f64::from(drawn_at);
            let shrink = if same_width {
                String::new()
            } else {
                weighted_scale(&format!(
                    "trunc(iw*{share:.6}/2)*2:trunc(ih*{share:.6}/2)*2"
                ))
            };
            graph.push(format!("[{STRIP_INPUT}:v]{shrink}format=rgba,scale=out_color_matrix={}:out_range=tv:flags=bicubic,format=yuva420p[strip]", matrix(&picture.colour)));
            graph.push(format!(
                "[base][strip]{}[ticked]",
                ticker_overlay(strip, fps, from, factor)
            ));
            ticker_file = Some(folder.join(&strip.file));
            "ticked"
        } else {
            "base"
        };
        graph.push(format!(
            "[{under}][cap]overlay=0:0:eof_action=pass:format=yuv420,format=yuv420p[{finished}]"
        ));
        listing = Some(caption_listing(folder, &list.frames)?);
    }
    if let Some(bar) = &fx.bar {
        graph.push(format!("[{finished}]{}[track]", bar.track));
        graph.push(bar.source.clone());
        graph.push(format!(
            "[track][bar]{},format=yuv420p[{last}]",
            bar.overlay
        ));
    }
    if composed {
        let (width, height) = (wanted.size.width(), wanted.size.frame_height(clip.shape()));
        let mut under = "laid".to_string();
        if let Some(matte) = stands {
            // The matte laid out as the picture is, and (for a line round the speaker, or a darker room behind them) where the pictures themselves are on
            // the frame: neither the line nor the dark may reach past a picture's own edges.
            let dim = cutout.map_or(0.0, |cutout| cutout.dim);
            let laid = standing(
                &shown,
                lead.map(|lead| MatteLead {
                    shown: lead_shown,
                    at: lead.at,
                    frames: lead.span.count,
                }),
                offset,
                wanted,
                matte,
                seconds,
            )?;
            graph.extend(laid.graph);
            graph.push("[laid]split=2[lb][lp]".into());
            // Everything the line and the dark are made of comes from the matte's own frames (a copy of them painted one colour, a copy with the pictures'
            // boxes drawn on it), never from a source that makes pictures by itself: such a source runs on after the clip's last frame and fills the
            // memory with what nobody takes (seen: two gigabytes in a quarter of a second, and the job killed).
            graph.push(if cutout.is_some() {
                "[mat]split=3[mat0][mat1][mat2]".to_string()
            } else {
                "[mat]null[mat0]".to_string()
            });
            graph.push("[lp][mat0]alphamerge[person]".into());
            under = "lb".into();
            if cutout.is_some() {
                let both = dim > 0.0;
                graph.push(format!(
                    "[mat2]{}{}",
                    laid.area,
                    if both {
                        ",split=2[area0][area1]"
                    } else {
                        "[area0]"
                    }
                ));
                // The line: the speaker's shape made a little fatter, kept to the pictures.
                graph.push(format!(
                    "[mat1]gblur=sigma={:.2},lutyuv=y='clip((val-{})*{},0,255)'[fat0]",
                    OUTLINE * OUTLINE_BLUR * wanted.size.scale(),
                    OUTLINE_CURVE.0,
                    OUTLINE_CURVE.1
                ));
                graph.push("[fat0][area0]blend=all_mode=multiply,split=2[fat][inked]".into());
                // What is behind the speaker is made darker: the pictures only (not the background round them), and only where there is a speaker to stand out.
                if both {
                    graph.push("[area1]split=2[shaded0][blacked]".into());
                    graph.push(format!("[blacked]{}[shade]", painted("black")));
                    graph.push(format!("[shaded0]lutyuv=y=val*{dim:.3}[shaded]"));
                    graph.push("[shade][shaded]alphamerge[dark]".into());
                    graph.push("[lb][dark]overlay=0:0:eof_action=pass:format=yuv420,format=yuv420p[dimmed]".into());
                    under = "dimmed".into();
                }
            }
        }
        if let Some((folder, list)) = behind {
            let drawn_at = canvas.drawn_at;
            let resize = if drawn_at == width {
                String::new()
            } else {
                weighted_scale(&format!("{width}:{height}"))
            };
            graph.push(format!("[{behind_input}:v]{resize}format=rgba,scale=out_color_matrix={}:out_range=tv:flags=bicubic,format=yuva420p,fps={}[capb]", matrix(&picture.colour), picture.fps_text()));
            graph.push(format!(
                "[{under}][capb]overlay=0:0:eof_action=pass:format=yuv420,format=yuv420p[worded]"
            ));
            under = "worded".into();
            behind_text = Some(caption_listing(folder, &list.behind)?);
        }
        if let (Some(cutout), Some(_)) = (cutout, stands) {
            // The line round the speaker: their shape made a little fatter, in the line's colour, under the speaker.
            graph.push(format!(
                "[inked]{}[ink]",
                painted(&format!("0x{}", cutout.outline.trim_start_matches('#')))
            ));
            graph.push("[ink][fat]alphamerge[line]".into());
            graph.push(format!(
                "[{under}][line]overlay=0:0:eof_action=pass:format=yuv420,format=yuv420p[lined]"
            ));
            under = "lined".into();
        }
        let after = if stands.is_some() {
            format!("[{under}][person]overlay=0:0:eof_action=pass:format=yuv420,format=yuv420p")
        } else {
            format!("[{under}]null")
        };
        graph.push(format!("{after}{effects_chain}[{joined_into}]"));
    }
    if let Some(tail) = &tail {
        graph.extend(reveal::finish(
            tail,
            canvas,
            "comp",
            "vout",
            card_image.as_ref().map(|_| card_input),
            matrix(&picture.colour),
        ));
    }

    // The dip is black over everything the clip shows (the captions, the progress bar, an opening): it is the last filter of the picture.
    if let Some(dip) = dip {
        let last_line = graph
            .iter_mut()
            .rfind(|line| line.ends_with("[vout]"))
            .expect("the graph ends in the output");
        last_line.truncate(last_line.len() - "[vout]".len());
        last_line.push_str("[dipped]");
        graph.push(format!("[dipped]{dip}[vout]"));
    }

    let mut args = job_header();
    if let (Stage::Finish, Some(base)) = (stage, wanted.base) {
        args.extend(["-i".into(), base.display().to_string()]);
    } else {
        if let Some(seek) = reading.seek {
            args.extend(["-ss".into(), format!("{seek:.6}")]);
        }
        args.extend([
            "-t".into(),
            format!("{:.6}", (last_frame - reading.base + 2) as f64 / fps),
            "-i".into(),
            picture.file.display().to_string(),
        ]);
    }
    if listing.is_some() {
        args.extend([
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            wanted.listing_path.display().to_string(),
        ]);
    }
    if let Some(strip) = &ticker_file {
        // One picture: the overlay keeps the last picture of an input that has ended (`eof_action=repeat`), so it is converted and scaled once, not at every frame.
        args.extend(["-i".into(), strip.display().to_string()]);
    }
    if let Some(sound) = wanted.sound {
        args.extend(["-i".into(), sound.display().to_string()]);
    }
    if let (Some(image), Some(tail)) = (&card_image, &tail) {
        // A still, repeated for as long as the card is on.
        args.extend(looped_still(image, &fps_text, fps, tail.card_frames()));
    }
    if behind_text.is_some() {
        args.extend([
            "-f".into(),
            "concat".into(),
            "-safe".into(),
            "0".into(),
            "-i".into(),
            behind_listing(wanted.listing_path).display().to_string(),
        ]);
    }
    if let Some(lead_reading) = &lead_reading {
        // The lead's own reading of the picture file.
        if let Some(seek) = lead_reading.seek {
            args.extend(["-ss".into(), format!("{seek:.6}")]);
        }
        args.extend([
            "-t".into(),
            format!(
                "{:.6}",
                (lead_last_frame - lead_reading.base + 2) as f64 / fps
            ),
            "-i".into(),
            picture.file.display().to_string(),
        ]);
    }
    // The picture and the sound came from a download: they may open files, and nothing on the network.
    args = guard_inputs(&args);
    args.extend(["-filter_complex".into(), graph.join(";")]);
    args.extend(["-map".into(), "[vout]".into()]);
    if wanted.sound.is_some() {
        args.extend(["-map".into(), format!("{sound_input}:a")]);
    }
    args.extend(encoder_args(wanted, settings));
    // The sound is as long as the clip: after it the end card is silent.
    if wanted.sound.is_some() && tail.as_ref().is_some_and(|tail| tail.card_frames() > 0) {
        args.extend(["-af".into(), "apad".into()]);
    }
    args.extend(["-t".into(), format!("{seconds:.6}")]);
    // A piece of a draft is joined to others and is not played as it is: it has no use for its index at the front.
    if window.is_none() {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    args.extend(["-f".into(), "mp4".into(), wanted.out.display().to_string()]);
    Ok(Plan {
        args,
        listing,
        behind: behind_text,
        frames,
        extra_seconds: tail
            .as_ref()
            .map_or(0.0, |tail| tail.card_frames() as f64 / fps),
    })
}

/// How wide the line round a cut-out speaker is, in pixels of the 1080-wide frame.
const OUTLINE: f64 = 6.0;
/// The line is the speaker's shape blurred by this share of its width and cut off low and steep (`grey - LOW` times `STEEP`), which makes it that much fatter
/// with a crisp edge.
const OUTLINE_BLUR: f64 = 0.55;
const OUTLINE_CURVE: (u32, u32) = (14, 14);
/// How much the edge of the matte is softened on the frame (the sigma of a blur, in pixels of the 1080-wide frame): enough that the speaker does not look
/// cut out with scissors.
const FEATHER: f64 = 1.4;
/// What the softened matte is put through (`grey - LOW` times `STEEP`, kept from 0 to 255): everything drawn with it is drawn against the speaker's edge
/// (words behind them, a line round them), so what Vision half sees (a person far from the camera, soft dark hair on a dark wall) is in or out, never a
/// ghost that the words show through.
const CURVE: (u32, u32) = (84, 3);

/// The poor stretches of a matte that fall in a window `seconds` long that starts `shift` seconds into the video, as an expression of the filters' time that
/// is true on their frames; empty when none does. A stretch is frames from its start up to, not including, its end: `between` takes both ends in, so each
/// is moved half a frame earlier.
fn poor_in(poor: &[(f64, f64)], shift: f64, seconds: f64, fps: f64) -> String {
    let half = 0.5 / fps;
    poor.iter()
        .map(|(from, to)| (from - shift, to - shift))
        .filter(|(from, to)| *to > half && *from < seconds)
        .map(|(from, to)| format!("between(t,{:.3},{:.3})", (from - half).max(0.0), to - half))
        .collect::<Vec<_>>()
        .join("+")
}

/// The poor stretches of the matte (seconds of the clip) on the video's clock, which starts `lead` seconds before the clip: each moved by that, and each
/// part of one that falls in the lead (which starts `at` seconds into the clip and is `lead` long) copied to where the lead plays it.
fn poor_on_video(poor: &[(f64, f64)], at: f64, lead: f64) -> Vec<(f64, f64)> {
    if lead == 0.0 {
        return poor.to_vec();
    }
    let in_lead = poor
        .iter()
        .map(|(from, to)| (from.max(at), to.min(at + lead)))
        .filter(|(from, to)| to > from)
        .map(|(from, to)| (from - at, to - at));
    in_lead
        .chain(poor.iter().map(|(from, to)| (from + lead, to + lead)))
        .collect()
}

/// Each piece of a stretch's layout, by its name: where it is cut from (pixels of the video, closer for a zoom) and where it goes on the frame, in the order
/// they are laid on it. The one place that says so: the picture and the clip's matte are both laid out from it, so they cannot drift apart.
fn crops_at(
    stretch: &Stretch,
    wanted: &Wanted,
) -> Result<Vec<(&'static str, Rect, (u32, u32, u32, u32))>> {
    let clip = wanted.clip;
    let part = &clip.parts[stretch.part];
    let layout = part.layout.as_str();
    let names: &[&str] = match layout {
        // (A card's picture is not staged, and the list never puts a cut-out on a card: this is for a recipe written by hand.)
        POST_CARD | NEWS_CARD => &["picture"],
        other => pieces_of(other).ok_or_else(|| bad_layout(clip, other))?,
    };
    names
        .iter()
        .map(|name| {
            let mut crop = crop_of(part, clip, name)?;
            if layout == SPEAKER_FOCUS && *name == "picture" && stretch.zoom > 1.0 {
                let video = (f64::from(clip.video.width), f64::from(clip.video.height));
                let closer = zoomed(
                    &Area::from(crop),
                    &Area::from(crop_of(part, clip, "focus")?),
                    stretch.zoom,
                    video,
                );
                crop = Rect {
                    x: closer.x as u32,
                    y: closer.y as u32,
                    width: closer.width as u32,
                    height: closer.height as u32,
                };
            }
            Ok((*name, crop, placement(clip, layout, name, wanted.size)?))
        })
        .collect()
}

/// The filters that paint every frame of a stream one colour (`black`, `0xffffff`), keeping its size, rate and length.
fn painted(colour: &str) -> String {
    format!("format=yuv420p,drawbox=x=0:y=0:w=iw:h=ih:color={colour}:t=fill")
}

/// A clip's matte laid out on the frame.
struct Laid {
    /// The filters, from the matte's file to `[mat]`.
    graph: Vec<String>,
    /// The filters that turn a copy of `[mat]` into the pictures' own area: white where the frame shows the video and the matte is good, black elsewhere.
    /// A line round the speaker and a darker room are kept to it.
    area: String,
}

/// How long before the first frame it needs the matte's file is opened, in seconds: the file is read from the key frame before that point, and one comes
/// every second (`matte::encoder_args`).
const MATTE_LEAD: f64 = 0.2;

/// Where the lead is, for the matte: how many of the stretches being made belong to it, the clip's frame its first frame shows, and how long it is.
#[derive(Debug, Clone, Copy)]
struct MatteLead {
    shown: usize,
    at: i64,
    frames: i64,
}

/// One stretch of the matte as it is laid out: the frames of the matte's file it is read from, and where it falls on the video.
struct Run<'a> {
    /// The matte's frame the stretch begins at, counting the clip's frames from 0 (the lead's frames are those of the clip that show the same moment).
    matte: i64,
    /// The video's frame it begins at.
    video: i64,
    frames: i64,
    stretch: &'a Stretch,
    in_lead: bool,
}

/// The filters that lay the clip's matte out as the picture is laid out, from the matte's file to `[mat]`: for each stretch the same crops in the same
/// places on a black frame, each piece softened and made firm before it is put in its place, and black through the stretches where the matte is poor.
/// `shown` are the stretches being made, the first of them `offset` frames into the video; the first `lead.shown` are the lead's.
///
/// The file is read by a source inside the graph (`movie`), not as one more input of the job: a source is asked for a frame only when the picture needs
/// it, whereas ffmpeg reads an input ahead of what is used and would hold a whole clip of laid-out mattes in memory (seen: a gigabyte and a half, and
/// a Mac brought to its knees). A frame of the file keeps its own time wherever reading starts, so each stretch is cut by the clip's own frame numbers.
/// The lead is read from a source of its own for the same reason as the picture is: it is later in the file than the clip's start.
fn standing(
    shown: &[Stretch],
    lead: Option<MatteLead>,
    offset: i64,
    wanted: &Wanted,
    matte: Standing,
    seconds: f64,
) -> Result<Laid> {
    let clip = wanted.clip;
    let fps = wanted.picture.fps_value();
    let (width, height) = (wanted.size.width(), wanted.size.frame_height(clip.shape()));
    let (lead_shown, lead_at, lead_frames) =
        lead.map_or((0, 0, 0), |lead| (lead.shown, lead.at, lead.frames));
    // The stretches as frames of the matte. One of a single frame goes with the stretch before it (`concat` cannot hold it: see `build`): its matte is laid
    // out as its neighbour's for that one frame. The clip's first stretch has none before it in its own reading (the lead's last is read from the matte
    // elsewhere), so it goes with the one after it, as the first stretch of any job does.
    let mut runs: Vec<Run> = Vec::new();
    let mut at = offset;
    for (n, stretch) in shown.iter().enumerate() {
        let in_lead = n < lead_shown;
        match runs.last_mut() {
            Some(last) if stretch.frames == 1 && last.in_lead == in_lead => last.frames += 1,
            _ => runs.push(Run {
                matte: if in_lead {
                    lead_at + at
                } else {
                    at - lead_frames
                },
                video: at,
                frames: stretch.frames,
                stretch,
                in_lead,
            }),
        }
        at += stretch.frames;
    }
    if let Some(alone) = runs.iter().position(|run| run.frames == 1) {
        if runs
            .get(alone + 1)
            .is_some_and(|next| next.in_lead == runs[alone].in_lead)
        {
            let (matte, video) = (runs[alone].matte, runs[alone].video);
            let next = &mut runs[alone + 1];
            (next.matte, next.video, next.frames) = (matte, video, next.frames + 1);
            runs.remove(alone);
        }
    }
    let scale = (
        f64::from(matte.width) / f64::from(clip.video.width.max(1)),
        f64::from(matte.height) / f64::from(clip.video.height.max(1)),
    );
    let cut = |rect: Rect| {
        let x = ((f64::from(rect.x) * scale.0).floor() as u32).min(matte.width.saturating_sub(2));
        let y = ((f64::from(rect.y) * scale.1).floor() as u32).min(matte.height.saturating_sub(2));
        let w = ((f64::from(rect.width) * scale.0).round() as u32).clamp(2, matte.width - x);
        let h = ((f64::from(rect.height) * scale.1).round() as u32).clamp(2, matte.height - y);
        format!("crop={w}:{h}:{x}:{y}")
    };
    let made = format!(
        "gblur=sigma={:.2},lutyuv=y='clip((val-{})*{},0,255)'",
        FEATHER * wanted.size.scale(),
        CURVE.0,
        CURVE.1
    );
    let mut graph = Vec::new();
    let mut boxes = Vec::new();
    let count = runs.len();
    let half = 0.5 / fps;
    // Where a frame of the matte begins: half a frame before its own time.
    let edge = |frame: i64| frame as f64 / fps - half;
    // The matte's file is opened once for the lead's stretches and once for the clip's (one source when the job has only one of them), each at the first
    // frame it needs: at most a second of frames before it, and then the stretches; the source ends there.
    let filename = stage::filter_path(&matte.file.display().to_string());
    let mut sources = Vec::new();
    for in_lead in [true, false] {
        let group: Vec<usize> = (0..count).filter(|n| runs[*n].in_lead == in_lead).collect();
        let Some(first) = group.first().map(|n| &runs[*n]) else {
            continue;
        };
        let total: i64 = group.iter().map(|n| runs[*n].frames).sum();
        let seek = (edge(first.matte) - MATTE_LEAD).max(0.0);
        let read = format!(
            "movie=filename={filename}:seek_point={seek:.3},{}",
            bound::end_frames(total + (fps * (1.0 + MATTE_LEAD)).ceil() as i64 + 2)
        );
        let labels: String = group.iter().map(|n| format!("[mv{n}]")).collect();
        sources.push(if group.len() > 1 {
            format!("{read},split={}{labels}", group.len())
        } else {
            format!("{read}{labels}")
        });
    }
    graph.extend(sources);
    for (n, run) in runs.iter().enumerate() {
        let (from, frames, stretch) = (run.matte, run.frames, run.stretch);
        let source = format!("[mv{n}]");
        let trim = format!(
            "trim=start={:.6}:end={:.6},setpts=PTS-STARTPTS,format=gray",
            edge(from).max(0.0),
            edge(from + frames)
        );
        let pieces = crops_at(stretch, wanted)?;
        let sized =
            |(_, _, w, h): (u32, u32, u32, u32)| format!("scale={w}:{h}:flags=bilinear,{made}");
        let on_frame = |(x, y, _, _): (u32, u32, u32, u32)| {
            format!("pad={width}:{height}:{x}:{y}:color=black")
        };
        match &pieces[..] {
            [(_, crop, at)] => graph.push(format!(
                "{source}{trim},{},{},{},setsar=1[ms{n}]",
                cut(*crop),
                sized(*at),
                on_frame(*at)
            )),
            pieces => {
                graph.push(format!(
                    "{source}{trim},split={}{}",
                    pieces.len(),
                    (0..pieces.len())
                        .map(|p| format!("[mp{n}_{p}]"))
                        .collect::<String>()
                ));
                for (p, (_, crop, at)) in pieces.iter().enumerate() {
                    if p == 0 {
                        graph.push(format!(
                            "[mp{n}_0]{},{},{}[mq{n}_0]",
                            cut(*crop),
                            sized(*at),
                            on_frame(*at)
                        ));
                    } else {
                        graph.push(format!(
                            "[mp{n}_{p}]{},{}[mr{n}_{p}]",
                            cut(*crop),
                            sized(*at)
                        ));
                        let out = if p + 1 == pieces.len() {
                            format!(",setsar=1[ms{n}]")
                        } else {
                            format!("[mq{n}_{p}]")
                        };
                        graph.push(format!(
                            "[mq{n}_{}][mr{n}_{p}]overlay={}:{}{out}",
                            p - 1,
                            at.0,
                            at.1
                        ));
                    }
                }
            }
        }
        // Where the pictures of the stretch are, on its frames (a frame is at its number over the rate: half a frame either way takes it and no other).
        let (start, end) = (
            (run.video - offset) as f64 / fps - half,
            (run.video + frames - offset) as f64 / fps - half,
        );
        boxes.extend(pieces.iter().map(|(_, _, (x, y, w, h))| format!("drawbox=x={x}:y={y}:w={w}:h={h}:color=white:t=fill:enable='between(t,{:.4},{:.4})'", start.max(0.0), end - 0.0001)));
    }
    let joined: String = (0..count).map(|n| format!("[ms{n}]")).collect();
    let join = if count > 1 {
        format!("concat=n={count}:v=1:a=0,")
    } else {
        String::new()
    };
    let poor = poor_in(
        &poor_on_video(matte.poor, lead_at as f64 / fps, lead_frames as f64 / fps),
        offset as f64 / fps,
        seconds,
        fps,
    );
    let blank = if poor.is_empty() {
        String::new()
    } else {
        format!(",lutyuv=y=0:enable='{poor}'")
    };
    graph.push(format!(
        "{joined}{join}fps={},format=gray{blank}[mat]",
        wanted.picture.fps_text()
    ));
    let area = format!(
        "lutyuv=y=0,format=yuv420p,{},format=gray,lutyuv=y='gte(val,128)*255'{blank}",
        boxes.join(",")
    );
    Ok(Laid { graph, area })
}

fn job_header() -> Vec<String> {
    [
        "-hide_banner",
        "-nostdin",
        "-y",
        "-v",
        "error",
        "-nostats",
        "-progress",
        "pipe:1",
    ]
    .map(String::from)
    .to_vec()
}

/// The end card as a stretch of its own (a draft's last piece): black, with the card's picture faded in, as long as the card.
fn card_job(
    wanted: &Wanted,
    canvas: reveal::Canvas,
    tail: Option<&reveal::Tail>,
    image: Option<&Path>,
    settings: &Settings,
) -> Result<Plan> {
    let fps = wanted.picture.fps_value();
    let Some(tail) = tail.filter(|tail| tail.card.is_some()) else {
        return Err(Problem::new(Code::BadInput, "The clip has no end card.").into());
    };
    let mut graph = reveal::card(
        tail,
        canvas,
        "vout",
        image.map(|_| 0),
        matrix(&wanted.picture.colour),
    )
    .unwrap_or_default();
    graph.push("[voutc]null[vout]".into());
    let mut args = job_header();
    if let Some(image) = image {
        args.extend(looped_still(
            image,
            canvas.fps_text,
            fps,
            tail.card_frames(),
        ));
    }
    args = guard_inputs(&args);
    args.extend(["-filter_complex".into(), graph.join(";")]);
    args.extend(["-map".into(), "[vout]".into()]);
    args.extend(encoder_args(wanted, settings));
    args.extend([
        "-t".into(),
        format!("{:.6}", tail.card_frames() as f64 / fps),
        "-f".into(),
        "mp4".into(),
        wanted.out.display().to_string(),
    ]);
    Ok(Plan {
        args,
        listing: None,
        behind: None,
        frames: tail.card_frames(),
        extra_seconds: tail.card_frames() as f64 / fps,
    })
}

/// The opening and the ending the clip's recipe asks for: the opening with the picture's rectangle it is on, the tail (fades and card), and
/// the picture file the card shows (a logo, or the handle the captions drew). `seconds` is how long the video is without its card, and `leading` whether
/// it starts with a lead.
#[allow(clippy::type_complexity)]
fn finishing(
    wanted: &Wanted,
    canvas: reveal::Canvas,
    seconds: f64,
    leading: bool,
) -> Result<(
    Option<(Opening, reveal::Area)>,
    Option<reveal::Tail>,
    Option<std::path::PathBuf>,
)> {
    let clip = wanted.clip;
    let Some(recipe) = &clip.recipe else {
        return Ok((None, None, None));
    };
    let opening = recipe
        .opening
        .clone()
        .filter(|open| !leaves_out(open, leading))
        .map(|open| (open, reveal_area(clip, wanted.size)));
    let fade_up = recipe
        .opening
        .as_ref()
        .filter(|open| open.kind == OpeningKind::FadeUp)
        .map(|open| open.seconds);
    let mut image = None;
    let card = match &recipe.ending.card {
        None => None,
        Some(card) => {
            let content = match (&card.image, &card.text) {
                (Some(path), _) => {
                    let path = std::path::PathBuf::from(path);
                    if !path.is_file() {
                        return Err(Problem::new(
                            Code::BadInput,
                            format!(
                                "The logo for the end card of {} is not there: {}.",
                                clip.id,
                                path.display()
                            ),
                        )
                        .fix("Pick the logo again.")
                        .about(clip.id.clone())
                        .into());
                    }
                    Some(reveal::Content::Logo(path))
                }
                (None, Some(_)) => {
                    let named = wanted.captions.and_then(|(folder, list)| {
                        list.endcard.as_ref().map(|name| folder.join(name))
                    });
                    let path = named.filter(|path| path.is_file()).ok_or_else(|| {
                        Problem::new(
                            Code::NoCaptions,
                            format!(
                                "The end card of {} has text that has not been drawn.",
                                clip.id
                            ),
                        )
                        .fix("Draw the captions again.")
                        .about(clip.id.clone())
                    })?;
                    Some(reveal::Content::Text(path))
                }
                (None, None) => None,
            };
            image = match &content {
                Some(reveal::Content::Logo(path) | reveal::Content::Text(path)) => {
                    Some(path.clone())
                }
                None => None,
            };
            Some((card, content))
        }
    };
    let tail = reveal::tail(fade_up, recipe.ending.fade_out, card, seconds, canvas);
    Ok((opening, tail, image))
}

/// The rectangle of the frame a slide at a cut stays inside: the picture's, when every part of the clip shows one picture in the same place; else the whole frame.
fn slide_area(clip: &ClipFile, size: Size) -> reveal::Area {
    let whole = (0, 0, size.width(), size.frame_height(clip.shape()));
    let mut places = clip
        .parts
        .iter()
        .map(|part| placement(clip, &part.layout, "picture", size).ok());
    match places.next().flatten() {
        Some(first)
            if places.all(|place| place == Some(first))
                && first.0 + first.2 <= whole.2
                && first.1 + first.3 <= whole.3 =>
        {
            first
        }
        _ => whole,
    }
}

/// The rectangle of the frame an opening uncovers: the picture, when it sits on black in the middle of the frame; else the whole frame.
fn reveal_area(clip: &ClipFile, size: Size) -> reveal::Area {
    let whole = (0, 0, size.width(), size.frame_height(clip.shape()));
    let Some(part) = clip.parts.get(part_at(&clip.parts, clip.kept[0].start)) else {
        return whole;
    };
    match part.layout.as_str() {
        BAND_ON_BLACK => placement(clip, BAND_ON_BLACK, "picture", size).unwrap_or(whole),
        _ => whole,
    }
}

/// The overlay that slides the ticker's strip to the left: at frame `n` of the finished clip (`from` frames into the whole clip when this is a window of it) it has
/// gone `round(n * speed / fps)` pixels, as many as the captions program counts, round to the start when the text has gone by once. `factor` is the frame's width
/// over 1080. The strip is laid on at a position of even pixels, which is what the picture's colours allow.
fn ticker_overlay(strip: &TickerStrip, fps: f64, from: i64, factor: f64) -> String {
    let moved = format!(
        "round((round(t*{fps:.6})+{from})*{:.6}/{fps:.6})",
        strip.speed
    );
    format!(
        "overlay=x='-mod({moved},{:.6})*{factor:.6}':y={:.0}:eval=frame:eof_action=repeat:format=yuv420",
        strip.period,
        (strip.y * factor).round()
    )
}

/// The inputs after the picture (0): the caption pictures, and the news ticker's strip when there is one.
const CAPTIONS_INPUT: usize = 1;
const STRIP_INPUT: usize = 2;

/// The filters that scale a caption picture to `to` (a ffmpeg size), with the colours weighted by their opacity.
fn weighted_scale(to: &str) -> String {
    format!("format=gbrap,premultiply=inplace=1,scale={to}:flags=lanczos,unpremultiply=inplace=1,")
}

/// An ffconcat list that shows each caption picture for its time.
fn caption_listing(folder: &Path, frames: &[CaptionFrame]) -> Result<String> {
    let last = frames.last().ok_or_else(|| {
        Problem::new(Code::NoCaptions, "The caption list has no pictures in it.")
            .fix("Draw the captions again.")
    })?;
    let quoted = |file: &str| -> Result<String> {
        let path = folder.join(file).display().to_string();
        // A line break would end the quoted name and let the rest be a directive of its own (`-safe 0` is on: it can name any file).
        if path.chars().any(char::is_control) {
            return Err(Problem::new(
                Code::NoCaptions,
                "A caption picture has a name that cannot be used.",
            )
            .fix("Draw the captions again.")
            .into());
        }
        Ok(format!("file '{}'", path.replace('\'', "'\\''")))
    };
    let mut text = String::from("ffconcat version 1.0\n");
    for frame in frames {
        text.push_str(&format!(
            "{}\nduration {:.6}\n",
            quoted(&frame.file)?,
            (frame.end - frame.start).max(0.001)
        ));
    }
    // The last picture is named again, which is how the concat list says that it has ended.
    text.push_str(&quoted(&last.file)?);
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{Span, Zoom};
    use serde_json::json;

    fn picture() -> Picture {
        Picture {
            file: "/v/section.mp4".into(),
            source_start: 9.0,
            width: 1920,
            height: 1080,
            fps: (25, 1),
            first_frame_at: 0.0,
            colour: Colour {
                space: "bt709".into(),
                primaries: "bt709".into(),
                transfer: "bt709".into(),
                range: "tv".into(),
            },
        }
    }

    fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn planned() -> ClipFile {
        let mut clip = made();
        clip.video.width = 1920;
        clip.video.height = 1080;
        clip.parts[0].layout = SPEAKER_FOCUS.into();
        clip.parts[0]
            .crop
            .insert("picture".into(), rect(838, 0, 606, 1080));
        clip.parts[0]
            .crop
            .insert("focus".into(), rect(1003, 218, 277, 371));
        clip.layout_settings
            .entry(SPEAKER_FOCUS.into())
            .or_default()
            .insert(
                "placement".into(),
                json!({"picture": {"x": 0, "y": 0, "width": 1080, "height": 1920}}),
            );
        clip
    }

    fn wanted<'a>(clip: &'a ClipFile, picture: &'a Picture, mode: Mode) -> Wanted<'a> {
        Wanted {
            clip,
            picture,
            captions: None,
            matte: None,
            sound: Some(Path::new("/tmp/sound.wav")),
            window: None,
            stage: Stage::Whole,
            base: None,
            out: Path::new("/tmp/out.part"),
            listing_path: Path::new("/tmp/list.txt"),
            mode,
            size: Size::default(),
            encoders: Encoders {
                x264: true,
                videotoolbox: true,
                hevc_videotoolbox: true,
            },
        }
    }

    fn settings() -> Settings {
        Settings::load(Path::new("/no/such/home")).unwrap()
    }

    fn graph_of(plan: &Plan) -> &str {
        let at = plan
            .args
            .iter()
            .position(|arg| arg == "-filter_complex")
            .unwrap();
        &plan.args[at + 1]
    }

    #[test]
    fn stretches_break_at_parts_and_zooms_and_never_join_across_a_cut() {
        let mut clip = planned();
        clip.zooms = vec![
            Zoom {
                at: 10.88,
                zoom: 1.12,
            },
            Zoom {
                at: 11.5,
                zoom: 1.0,
            },
            Zoom {
                at: 14.88,
                zoom: 1.12,
            },
        ];
        let spans = frame_spans(&clip, &picture());
        let shown = stretches(&clip, &spans, 25.0);
        // 9.88-10.42 (13 frames), 10.88-12.62 split at 11.5 (15 + 29 frames), 14.88-16.12 (31 frames); at 25 frames a second.
        assert_eq!(
            shown
                .iter()
                .map(|stretch| (stretch.first, stretch.frames, stretch.zoom))
                .collect::<Vec<_>>(),
            [
                (22, 13, 1.0),
                (47, 15, 1.12),
                (62, 29, 1.0),
                (147, 31, 1.12)
            ]
        );
        assert_eq!(
            shown.iter().map(|stretch| stretch.frames).sum::<i64>(),
            total_frames(&spans)
        );
    }

    #[test]
    fn a_stretch_of_one_frame_is_cut_with_the_frame_after_it_and_that_one_is_taken_out_again() {
        let mut clip = planned();
        // The second kept part starts at 10.88 s, which is frame 47 of the picture; the zoom is on for that frame only.
        clip.zooms = vec![
            Zoom {
                at: 10.88,
                zoom: 1.12,
            },
            Zoom {
                at: 10.915,
                zoom: 1.0,
            },
        ];
        let (picture, spans) = (picture(), frame_spans(&clip, &picture()));
        let shown = stretches(&clip, &spans, 25.0);
        assert_eq!(
            shown
                .iter()
                .map(|stretch| (stretch.first, stretch.frames))
                .collect::<Vec<_>>(),
            [(22, 13), (47, 1), (48, 43), (147, 31)]
        );
        let plan = build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        // The one frame and the next (40 ms), put half a frame apart; the 13 frames before it are 0.52 s and the stand-in is
        // at 0.54 s, which is what the select takes out.
        assert!(
            graph.contains("trim=start=1.000000:end=1.080000,setpts=(PTS-STARTPTS)/2"),
            "{graph}"
        );
        assert!(
            graph
                .contains("concat=n=4:v=1:a=0,select='not(between(t,0.530000,0.550000))',fps=25/1"),
            "{graph}"
        );
        assert_eq!(plan.frames, 13 + 1 + 43 + 31);
        // Without one, nothing is taken out.
        let plain = build(&wanted(&planned(), &picture, Mode::Final), &settings()).unwrap();
        assert!(!graph_of(&plain).contains("select="));
    }

    #[test]
    fn a_new_part_starts_a_new_stretch() {
        let mut clip = planned();
        let mut second = clip.parts[0].clone();
        second.start = 11.5;
        second
            .crop
            .insert("picture".into(), rect(404, 0, 606, 1080));
        clip.parts.push(second);
        let shown = stretches(&clip, &frame_spans(&clip, &picture()), 25.0);
        assert_eq!(
            shown
                .iter()
                .map(|stretch| (stretch.part, stretch.frames))
                .collect::<Vec<_>>(),
            [(0, 13), (0, 15), (1, 29), (1, 31)]
        );
    }

    #[test]
    fn the_job_cuts_crops_resizes_sharply_and_joins_in_one_pass() {
        let (clip, picture) = (planned(), picture());
        let plan = build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(
            graph.contains("split=3")
                && graph.contains("concat=n=3:v=1:a=0,fps=25/1,format=yuv420p[vout]"),
            "{graph}"
        );
        assert!(
            graph.contains("trim=start=0.000000:end=0.520000"),
            "{graph}"
        );
        assert!(graph.contains("crop=606:1080:838:0,scale=1080:1920:flags=lanczos+accurate_rnd+full_chroma_int,setsar=1[s0]"), "{graph}");
        assert_eq!(plan.frames, 13 + 44 + 31);
        let has = |a: &str, b: &str| {
            plan.args
                .windows(2)
                .any(|pair| pair[0] == a && pair[1] == b)
        };
        assert!(
            has("-c:v", "libx264")
                && has("-crf", "15")
                && has("-preset", "slow")
                && has("-map", "1:a")
                && has("-colorspace", "bt709")
                && has("-r", "25/1")
        );
        assert!(has("-ss", "0.860000"), "{:?}", plan.args);
    }

    #[test]
    fn without_the_macs_hardware_encoder_a_preview_is_made_with_x264_and_without_either_with_mpeg4()
    {
        let (clip, picture) = (planned(), picture());
        let arg = |plan: &Plan, name: &str| {
            plan.args
                .iter()
                .position(|item| item == name)
                .map(|at| plan.args[at + 1].clone())
        };
        let mut elsewhere = wanted(&clip, &picture, Mode::Preview);
        elsewhere.encoders = Encoders {
            x264: true,
            videotoolbox: false,
            hevc_videotoolbox: false,
        };
        let plan = build(&elsewhere, &settings()).unwrap();
        assert_eq!(arg(&plan, "-c:v").as_deref(), Some("libx264"));
        assert!(
            !plan
                .args
                .iter()
                .any(|item| item.contains("videotoolbox") || item == "-allow_sw"),
            "{:?}",
            plan.args
        );
        assert_eq!(arg(&plan, "-tag:v").as_deref(), Some("avc1"));
        for mode in [Mode::Draft, Mode::Final] {
            let mut other = wanted(&clip, &picture, mode);
            other.encoders = elsewhere.encoders;
            assert_eq!(
                arg(&build(&other, &settings()).unwrap(), "-c:v").as_deref(),
                Some("libx264"),
                "{mode:?}"
            );
        }
        for mode in [Mode::Preview, Mode::Draft, Mode::Final] {
            let mut bare = wanted(&clip, &picture, mode);
            bare.encoders = Encoders {
                x264: false,
                videotoolbox: false,
                hevc_videotoolbox: false,
            };
            let plan = build(&bare, &settings()).unwrap();
            assert_eq!(arg(&plan, "-c:v").as_deref(), Some("mpeg4"), "{mode:?}");
            assert!(
                !plan.args.contains(&"-tag:v".to_string())
                    && !plan.args.contains(&"-profile:v".to_string()),
                "{:?}",
                plan.args
            );
        }
    }

    #[test]
    fn preview_uses_the_hardware_encoder_and_a_build_without_x264_falls_back_to_it_for_final() {
        let (clip, picture) = (planned(), picture());
        let has = |plan: &Plan, a: &str, b: &str| {
            plan.args
                .windows(2)
                .any(|pair| pair[0] == a && pair[1] == b)
        };
        let preview = build(&wanted(&clip, &picture, Mode::Preview), &settings()).unwrap();
        assert!(has(&preview, "-c:v", "h264_videotoolbox") && has(&preview, "-b:v", "9000k"));
        let mut without = wanted(&clip, &picture, Mode::Final);
        without.encoders.x264 = false;
        let fallback = build(&without, &settings()).unwrap();
        assert!(has(&fallback, "-c:v", "h264_videotoolbox") && has(&fallback, "-b:v", "24000k"));
    }

    #[test]
    fn the_caption_pictures_go_over_the_picture_with_the_times_they_were_made_for() {
        let (clip, picture) = (planned(), picture());
        let list = CaptionList {
            width: None,
            frames: vec![
                CaptionFrame {
                    start: 0.0,
                    end: 0.5,
                    file: "blank.png".into(),
                },
                CaptionFrame {
                    start: 0.5,
                    end: 1.25,
                    file: "0000.png".into(),
                },
            ],
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.captions = Some((Path::new("/c/it's"), &list));
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(
            graph.contains("[base][cap]overlay=0:0:eof_action=pass"),
            "{graph}"
        );
        assert!(
            graph.contains("scale=out_color_matrix=bt709:out_range=tv"),
            "{graph}"
        );
        assert!(plan
            .args
            .windows(2)
            .any(|pair| pair[0] == "-map" && pair[1] == "2:a"));
        let listing = plan.listing.unwrap();
        assert_eq!(listing, "ffconcat version 1.0\nfile '/c/it'\\''s/blank.png'\nduration 0.500000\nfile '/c/it'\\''s/0000.png'\nduration 0.750000\nfile '/c/it'\\''s/0000.png'\n");
    }

    fn with_recipe(json: serde_json::Value) -> ClipFile {
        let mut clip = planned();
        clip.recipe = Some(serde_json::from_value(json).unwrap());
        clip
    }

    #[test]
    fn a_move_at_the_cuts_is_drawn_on_the_joined_picture_and_a_clip_without_one_has_the_same_graph_as_ever(
    ) {
        let picture = picture();
        let plain = build(&wanted(&planned(), &picture, Mode::Final), &settings()).unwrap();
        let graph_with = |cuts: &str, stage: Stage| {
            let clip = with_recipe(json!({"name": "x", "cuts": cuts}));
            let mut job = wanted(&clip, &picture, Mode::Final);
            job.stage = stage;
            job.base = (stage == Stage::Finish).then_some(Path::new("/x/base.mp4"));
            let plan = build(&job, &settings()).unwrap();
            (graph_of(&plan).to_string(), plan.frames)
        };
        // The clip's three kept stretches meet at the frames 13 and 57 of 88: its two cuts.
        let (dissolve, frames) = graph_with("dissolve", Stage::Whole);
        assert_eq!(frames, plain.frames, "the clip is as long as it was");
        assert!(dissolve.contains("fps=25/1,format=yuv420p[cut];[cut]split[cuta][cutb];[cutb]tmix=frames=3[cutm];[cuta][cutm]overlay=enable='between(t,0.50000,0.58000)+between(t,2.26000,2.34000)'"), "{dissolve}");
        assert!(dissolve.ends_with("format=yuv420p[vout]"), "{dissolve}");
        let (slide, _) = graph_with("slide", Stage::Whole);
        assert!(
            slide.contains("[cutb]tpad=start=2:start_mode=clone[cutz]")
                && slide.contains("shortest=1"),
            "{slide}"
        );
        let (dip, _) = graph_with("dip", Stage::Whole);
        assert!(dip.ends_with("fps=25/1,format=yuv420p[dipped];[dipped]drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='between(t,0.50000,0.54000)+between(t,2.26000,2.30000)'[vout]"), "{dip}");
        // The light leak is drawn with the captions, and the picture alone (the base of a draft's piece) has no move on it: both are the graph of a clip with hard cuts.
        let hard = graph_with("leak", Stage::Whole).0;
        assert_eq!(hard, graph_of(&plain));
        let base = |cuts: &str| graph_with(cuts, Stage::Base).0;
        assert_eq!(base("dissolve"), base("leak"));
        // Made from the base, the move is there.
        assert!(graph_with("slide", Stage::Finish)
            .0
            .contains("tpad=start=2"));
        // With captions the dip goes over them.
        let folder = crate::process::scratch("plan-dip");
        std::fs::write(folder.join("0000.png"), b"x").unwrap();
        let list = CaptionList {
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 3.0,
                file: "0000.png".into(),
            }],
            ..Default::default()
        };
        // With captions, a progress bar and an opening the dip is still one filter, the last: black over all of them.
        let mut clip = with_recipe(
            json!({"name": "x", "cuts": "dip", "opening": {"kind": "vertical_open", "seconds": 1.0, "start_height": 0.1}}),
        );
        clip.effects.push(crate::clips::Effect::new(
            crate::clips::EffectKind::ProgressBar,
            9.88,
            16.12,
        ));
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.captions = Some((&folder, &list));
        let over = build(&job, &settings()).unwrap();
        let graph = graph_of(&over);
        assert!(
            graph.contains("[bar]")
                && graph.contains("[cap]overlay=0:0")
                && graph.contains("[k0]overlay="),
            "{graph}"
        );
        assert_eq!(
            graph
                .matches("drawbox=x=0:y=0:w=iw:h=ih:color=black")
                .count(),
            1,
            "{graph}"
        );
        assert!(
            graph
                .rsplit(';')
                .next()
                .unwrap()
                .starts_with("[dipped]drawbox=")
                && graph.ends_with("[vout]")
                && graph.matches("[vout]").count() == 1,
            "{graph}"
        );
        // The pieces of a draft that meet at a cut are cut a little after it for a dissolve or a slide, and where they were for a dip.
        let spans = frame_spans(&clip, &picture);
        assert_eq!(held_cuts(&clip, &spans, 25.0), (vec![], 0));
        assert_eq!(
            held_cuts(
                &with_recipe(json!({"name": "x", "cuts": "dissolve"})),
                &spans,
                25.0
            ),
            (vec![13, 57], 3)
        );
    }

    #[test]
    fn a_clip_without_a_recipe_has_the_same_graph_as_ever_and_one_with_an_opening_changes_only_the_picture_before_the_captions(
    ) {
        let picture = picture();
        let plain = build(&wanted(&planned(), &picture, Mode::Final), &settings()).unwrap();
        assert!(!graph_of(&plain).contains("color=c=black") && plain.extra_seconds == 0.0);
        let clip = with_recipe(
            json!({"name": "x", "opening": {"kind": "vertical_open", "seconds": 1.0, "start_height": 0.1}}),
        );
        let list = CaptionList {
            width: None,
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 1.0,
                file: "blank.png".into(),
            }],
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.captions = Some((Path::new("/c"), &list));
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        // The picture is joined into `raw`, uncovered into `base`, and the captions go over that.
        assert!(graph.contains("[raw]"), "{graph}");
        assert!(graph.contains("[base][cap]overlay=0:0"), "{graph}");
        assert!(graph.contains("overlay=x='0':y='"), "{graph}");
        // The length is the clip's: an opening adds no frames.
        assert_eq!((plan.frames, plan.extra_seconds), (88, 0.0));
    }

    #[test]
    fn a_news_ticker_is_one_strip_slid_along_under_the_captions_at_a_whole_pixel_step_a_frame() {
        let picture = picture();
        let strip = TickerStrip {
            file: "ticker.png".into(),
            y: 1524.0,
            height: 66.0,
            speed: 180.0,
            period: 1473.5,
            fps: 25.0,
        };
        let list = |ticker| CaptionList {
            width: None,
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 1.0,
                file: "0000.png".into(),
            }],
            endcard: None,
            ticker,
            ..Default::default()
        };
        let (plain, clip) = (list(None), planned());
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.captions = Some((Path::new("/c"), &plain));
        let without = build(&job, &settings()).unwrap();
        let with_strip = list(Some(strip.clone()));
        job.captions = Some((Path::new("/c"), &with_strip));
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        // The strip is the input after the captions, so the sound is the one after it; the captions go over the strip, which goes over the picture.
        assert!(
            plan.args
                .windows(2)
                .any(|pair| pair[0] == "-i" && pair[1] == "/c/ticker.png"),
            "{:?}",
            plan.args
        );
        assert!(graph.contains("[2:v]format=rgba"), "{graph}");
        // It is read once: the overlay keeps it on after it has ended, so it is not looped into a picture for every frame.
        assert!(
            !plan.args.iter().any(|arg| arg == "-loop"),
            "{:?}",
            plan.args
        );
        assert!(graph.contains("[base][strip]overlay=x='-mod(round((round(t*25.000000)+0)*180.000000/25.000000),1473.500000)*1.000000':y=1524:eval=frame"), "{graph}");
        assert!(graph.contains("[ticked][cap]overlay=0:0"), "{graph}");
        assert!(plan
            .args
            .windows(2)
            .any(|pair| pair[0] == "-map" && pair[1] == "3:a"));
        // A clip with none is as it always was.
        assert!(!graph_of(&without).contains("strip") && !graph_of(&without).contains("ticked"));
        // A window of the clip starts the count where it starts, and a smaller picture scales the strip by its share and the move by the frame's.
        assert_eq!(ticker_overlay(&strip, 25.0, 50, 0.5), "overlay=x='-mod(round((round(t*25.000000)+50)*180.000000/25.000000),1473.500000)*0.500000':y=762:eval=frame:eof_action=repeat:format=yuv420");
    }

    #[test]
    fn an_end_card_adds_frames_and_a_picture_input_after_the_sound_and_pads_the_sound() {
        let picture = picture();
        let clip = with_recipe(
            json!({"name": "x", "ending": {"fade_out": 0.3, "card": {"seconds": 2.0, "text": "@me"}}}),
        );
        let list = CaptionList {
            width: None,
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 1.0,
                file: "blank.png".into(),
            }],
            endcard: Some("endcard.png".into()),
            ticker: None,
            ..Default::default()
        };
        let folder = crate::process::scratch("plan-endcard");
        std::fs::write(folder.join("endcard.png"), b"x").unwrap();
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.captions = Some((&folder, &list));
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        assert_eq!((plan.frames, plan.extra_seconds), (88 + 50, 2.0));
        // Inputs: 0 the picture, 1 the captions, 2 the sound, 3 the card.
        assert!(graph.contains("[3:v]fps=25/1,format=rgba,"), "{graph}");
        assert!(
            graph.contains("[comp]fade=t=out:st=3.2200:d=0.3000:color=black"),
            "{graph}"
        );
        assert!(graph.contains("concat=n=2:v=1:a=0[vout]"), "{graph}");
        let at = plan.args.iter().position(|arg| arg == "-loop").unwrap();
        assert_eq!(plan.args[at + 1..at + 3], ["1", "-framerate"]);
        assert!(plan
            .args
            .windows(2)
            .any(|pair| pair[0] == "-af" && pair[1] == "apad"));
        assert!(plan
            .args
            .windows(2)
            .any(|pair| pair[0] == "-map" && pair[1] == "2:a"));
        // The total is the clip and its card.
        let total = plan
            .args
            .windows(2)
            .find(|pair| pair[0] == "-t")
            .map(|pair| pair[1].clone());
        assert!(
            plan.args.iter().any(|arg| arg == "5.520000"),
            "{total:?} {:?}",
            plan.args
        );
        // Text that was never drawn is a plain problem, and so is a logo that is not there.
        let mut undrawn = wanted(&clip, &picture, Mode::Final);
        let without = CaptionList {
            width: None,
            frames: list.frames.clone(),
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        undrawn.captions = Some((&folder, &without));
        assert_eq!(
            Problem::of(&build(&undrawn, &settings()).unwrap_err()).code,
            Code::NoCaptions
        );
        let logo = with_recipe(
            json!({"name": "x", "ending": {"card": {"seconds": 1.0, "image": "/nowhere/logo.png"}}}),
        );
        assert_eq!(
            Problem::of(&build(&wanted(&logo, &picture, Mode::Final), &settings()).unwrap_err())
                .code,
            Code::BadInput
        );
    }

    #[test]
    fn logos_and_pop_ups_are_patched_on_the_source_picture_before_the_layout_copies_it() {
        use crate::clips::Patch;
        let mut clip = planned();
        clip.parts[0].layout = FULL_FRAME_ON_BLUR.into();
        clip.parts[0]
            .crop
            .insert("picture".into(), rect(0, 0, 1920, 1080));
        clip.layout_settings.insert(
            FULL_FRAME_ON_BLUR.into(),
            serde_json::from_value(
                json!({"placement": {"picture": {"x": 0, "y": 576, "width": 1080, "height": 608}}}),
            )
            .unwrap(),
        );
        let (start, end) = (clip.kept[0].start, clip.kept[0].end);
        clip.patches = vec![
            Patch {
                rect: rect(1662, 30, 246, 186),
                from: None,
                to: None,
            },
            Patch {
                rect: rect(600, 852, 756, 228),
                from: Some(start - 1.0),
                to: Some(end + 1.0),
            },
            // On long after the clip: nothing is drawn for it.
            Patch {
                rect: rect(10, 10, 100, 100),
                from: Some(end + 100.0),
                to: Some(end + 104.0),
            },
        ];
        let plan = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(graph.contains("delogo=x=1662:y=30:w=246:h=186"), "{graph}");
        assert!(
            graph.contains("delogo=x=600:y=852:w=756:h=226:enable='between(t,0.000,"),
            "{graph}"
        );
        assert!(!graph.contains("delogo=x=10:"), "{graph}");
        // Before the layout splits the picture into the picture and its blurred copy, so that the copy is clean too.
        assert!(
            graph.find("delogo").unwrap() < graph.find("split=2").unwrap(),
            "{graph}"
        );
        // A clip with nothing to patch has the graph it always had.
        clip.patches.clear();
        let plain = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        assert!(!graph_of(&plain).contains("delogo"));
    }

    #[test]
    fn the_dark_layout_draws_the_picture_on_plain_black_with_no_copy_of_it_behind() {
        let mut clip = planned();
        clip.parts[0].layout = FULL_FRAME_ON_DARK.into();
        clip.parts[0]
            .crop
            .insert("picture".into(), rect(0, 0, 1920, 1080));
        clip.layout_settings.insert(
            FULL_FRAME_ON_DARK.into(),
            serde_json::from_value(
                json!({"placement": {"picture": {"x": 0, "y": 576, "width": 1080, "height": 608}}}),
            )
            .unwrap(),
        );
        let plan = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        // The picture is padded onto black at its place; there is no darkened or blurred copy behind it, above or below.
        assert!(graph.contains("pad=1080:1920:0:576:color=black"), "{graph}");
        assert!(
            !graph.contains("lutyuv") && !graph.contains("boxblur") && !graph.contains("split=2"),
            "{graph}"
        );
    }

    #[test]
    fn a_picture_name_with_a_line_break_cannot_add_a_line_to_the_concat_list() {
        let (clip, picture) = (planned(), picture());
        let list = CaptionList {
            width: None,
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 0.5,
                file: "x.png'\nfile '/etc/passwd".into(),
            }],
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.captions = Some((Path::new("/c"), &list));
        assert!(build(&job, &settings()).is_err());
        let fine = CaptionList {
            width: None,
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 0.5,
                file: "x.png".into(),
            }],
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        job.captions = Some((Path::new("/c\nfile '/etc/passwd"), &fine));
        assert!(build(&job, &settings()).is_err());
    }

    #[test]
    fn the_gaming_layouts_are_drawn_with_rounded_corners_and_a_background_and_the_round_window_is_a_circle_with_a_ring(
    ) {
        let mut clip = planned();
        clip.kept = vec![Span {
            start: 10.0,
            end: 11.0,
        }];
        clip.cuts.clear();
        // A game panel with the camera as a window over its corner, and the style's rounded pictures: staged, the window cut to a circle with its ring.
        clip.parts[0].layout = GAME_WITH_WINDOW.into();
        clip.parts[0].crop.clear();
        clip.parts[0]
            .crop
            .insert("window".into(), rect(100, 480, 270, 270));
        clip.parts[0]
            .crop
            .insert("game".into(), rect(480, 0, 845, 1080));
        let settings_of = clip
            .layout_settings
            .entry(GAME_WITH_WINDOW.into())
            .or_default();
        settings_of.insert("placement".into(), json!({"window": {"x": 24, "y": 1346, "width": 340, "height": 340}, "game": {"x": 0, "y": 330, "width": 1080, "height": 1380}}));
        settings_of.insert("corners".into(), json!({"window": 170}));
        settings_of.insert("rings".into(), json!({"window": 8}));
        let plan = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(
            graph.contains("crop=844:1080:480:0")
                && graph.contains("crop=270:270:100:480")
                && graph.contains("alphamerge")
                && graph.contains("overlay=24:1346"),
            "{graph}"
        );
        // The two others that put a camera beside or over the game are staged the same way once the style gives the picture a card's corners.
        for (layout, pieces) in [
            (GAMEPLAY_ABOVE_FACECAM, ["face", "game"]),
            (GAME_WITH_INSET, ["game", "face"]),
        ] {
            clip.parts[0].layout = layout.into();
            clip.parts[0].crop.clear();
            clip.parts[0]
                .crop
                .insert("face".into(), rect(0, 470, 390, 220));
            clip.parts[0]
                .crop
                .insert("game".into(), rect(390, 0, 1216, 1080));
            let settings_of = clip.layout_settings.entry(layout.into()).or_default();
            settings_of.insert("placement".into(), json!({"face": {"x": 0, "y": 1150, "width": 1080, "height": 560}, "game": {"x": 0, "y": 330, "width": 1080, "height": 820}}));
            settings_of.insert("corners".into(), json!({"face": 48, "game": 48}));
            assert_eq!(pieces_of(layout), Some(&pieces[..]));
            let plan = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
            let graph = graph_of(&plan);
            assert!(
                graph.contains("crop=390:220:0:470") && graph.contains("crop=1216:1080:390:0"),
                "{layout}: {graph}"
            );
        }
        // The game's own picture is one piece, drawn as the solo frame is; so is the camera alone as a band.
        assert_eq!(pieces_of(GAME_ONLY), Some(&["picture"][..]));
        assert_eq!(pieces_of(CAMERA_BAND), Some(&["picture"][..]));
        // The game as a box with the camera's box over its corner is staged: the game first, the camera over it, each in its place on black.
        clip.parts[0].layout = GAME_BOX_WITH_CAMERA.into();
        clip.parts[0].crop.clear();
        clip.parts[0]
            .crop
            .insert("inset".into(), rect(0, 460, 480, 270));
        clip.parts[0]
            .crop
            .insert("game".into(), rect(552, 0, 1296, 1080));
        clip.layout_settings.entry(GAME_BOX_WITH_CAMERA.into()).or_default().insert("placement".into(), json!({"inset": {"x": 0, "y": 1280, "width": 700, "height": 394}, "game": {"x": 0, "y": 510, "width": 1080, "height": 900}}));
        let plan = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(
            graph.contains("crop=1296:1080:552:0")
                && graph.contains("crop=480:270:0:460")
                && graph.contains("overlay=0:1280"),
            "{graph}"
        );
        assert!(
            graph.find("overlay=0:510").unwrap() < graph.find("overlay=0:1280").unwrap(),
            "the camera is put on after the game: {graph}"
        );
    }

    #[test]
    fn facecam_and_blur_layouts_are_drawn_from_the_clip_files_own_placements() {
        let mut clip = planned();
        clip.parts[0].layout = FACECAM_ABOVE_GAMEPLAY.into();
        clip.parts[0].crop.clear();
        clip.parts[0]
            .crop
            .insert("face".into(), rect(0, 470, 390, 220));
        clip.parts[0]
            .crop
            .insert("game".into(), rect(390, 0, 1216, 1080));
        clip.layout_settings.entry(FACECAM_ABOVE_GAMEPLAY.into()).or_default().insert("placement".into(), json!({"face": {"x": 0, "y": 290, "width": 1080, "height": 608}, "game": {"x": 0, "y": 898, "width": 1080, "height": 959}}));
        clip.kept = vec![Span {
            start: 10.0,
            end: 11.0,
        }];
        clip.cuts.clear();
        let plan = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(graph.contains("crop=390:220:0:470,scale=1080:608:flags=lanczos+accurate_rnd+full_chroma_int,pad=1080:1920:0:290:color=black[f0]"), "{graph}");
        assert!(
            graph.contains("crop=1216:1080:390:0,scale=1080:958:flags=lanczos")
                && graph.contains("[f0][g0]overlay=0:898,setsar=1[s0]"),
            "{graph}"
        );

        clip.parts[0].layout = FULL_FRAME_ON_BLUR.into();
        clip.parts[0].crop.clear();
        clip.parts[0]
            .crop
            .insert("picture".into(), rect(0, 0, 1920, 1080));
        clip.layout_settings
            .entry(FULL_FRAME_ON_BLUR.into())
            .or_default()
            .insert(
                "placement".into(),
                json!({"picture": {"x": 0, "y": 656, "width": 1080, "height": 608}}),
            );
        let plan = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(
            graph.contains("boxblur=3:1")
                && graph.contains("[bg0][fg0]overlay=0:656,setsar=1[s0]")
                && graph.contains("scale=1080:608:flags=lanczos"),
            "{graph}"
        );
    }

    #[test]
    fn a_clip_without_a_background_or_rounded_corners_is_drawn_as_it_always_was_and_with_them_by_the_stage(
    ) {
        let mut clip = planned();
        clip.parts[0].layout = BAND_ON_BLACK.into();
        clip.parts[0].crop.clear();
        clip.parts[0]
            .crop
            .insert("picture".into(), rect(0, 0, 1920, 1080));
        clip.layout_settings
            .entry(BAND_ON_BLACK.into())
            .or_default()
            .insert(
                "placement".into(),
                json!({"picture": {"x": 54, "y": 656, "width": 972, "height": 547}}),
            );
        clip.kept = vec![Span {
            start: 10.0,
            end: 11.0,
        }];
        clip.cuts.clear();
        let plain = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        assert!(graph_of(&plain).contains("scale=972:546:flags=lanczos+accurate_rnd+full_chroma_int,pad=1080:1920:54:656:color=black"), "{}", graph_of(&plain));
        assert!(!graph_of(&plain).contains("alphamerge"));
        // Rounded corners and a background of the clip's style: the stage puts the picture on it.
        clip.layout_settings
            .get_mut(BAND_ON_BLACK)
            .unwrap()
            .insert("corners".into(), json!({"picture": 48}));
        clip.recipe = Some(serde_json::from_value(json!({"name": "x", "bg": {"kind": "colour", "colour": "#1f3a5f"}, "pad": "rounded"})).unwrap());
        let staged = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        let graph = graph_of(&staged);
        assert!(
            graph.contains("color=c=0x1f3a5f:s=1080x1920")
                && graph.contains("alphamerge")
                && graph.contains("overlay=54:656"),
            "{graph}"
        );
        // At 4K the corners are twice as round.
        let big = build(
            &Wanted {
                size: Size::P2160,
                ..wanted(&clip, &picture(), Mode::Final)
            },
            &settings(),
        )
        .unwrap();
        assert!(graph_of(&big).contains("W/2-96"), "{}", graph_of(&big));
        // A square clip is a square frame: the colour source and the caption pictures are as tall as it is wide.
        clip.recipe = Some(
            serde_json::from_value(json!({"name": "x", "bg": {"kind": "black"}, "size": "1:1"}))
                .unwrap(),
        );
        let square = build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap();
        assert!(
            graph_of(&square).contains("s=1080x1080"),
            "{}",
            graph_of(&square)
        );
    }

    #[test]
    fn a_size_scales_the_places_on_the_frame_and_keeps_touching_pieces_touching() {
        let mut clip = planned();
        clip.parts[0].layout = FACECAM_ABOVE_GAMEPLAY.into();
        clip.parts[0].crop.clear();
        clip.parts[0]
            .crop
            .insert("face".into(), rect(0, 470, 390, 220));
        clip.parts[0]
            .crop
            .insert("game".into(), rect(390, 0, 1216, 1080));
        clip.layout_settings.entry(FACECAM_ABOVE_GAMEPLAY.into()).or_default().insert("placement".into(), json!({"face": {"x": 0, "y": 290, "width": 1080, "height": 608}, "game": {"x": 0, "y": 898, "width": 1080, "height": 959}}));
        clip.kept = vec![Span {
            start: 10.0,
            end: 11.0,
        }];
        clip.cuts.clear();
        let at = |piece, size| placement(&clip, FACECAM_ABOVE_GAMEPLAY, piece, size).unwrap();
        assert_eq!(at("face", Size::P1080), (0, 290, 1080, 608));
        assert_eq!(
            (at("face", Size::P2160), at("game", Size::P2160)),
            ((0, 580, 2160, 1216), (0, 1796, 2160, 1916))
        );
        // At 720 the face ends where the game starts, however each is rounded.
        let (face, game) = (at("face", Size::P720), at("game", Size::P720));
        assert_eq!((face.0, face.2, game.2), (0, 720, 720));
        assert_eq!(face.1 + face.3, game.1);
        assert!(game.1 + game.3 <= 1280 && face.1 % 2 == 0 && face.3 % 2 == 0 && game.3 % 2 == 0);
        let pic = picture();
        let wanted = Wanted {
            size: Size::P720,
            ..wanted(&clip, &pic, Mode::Final)
        };
        let plan = build(&wanted, &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(
            graph.contains(&format!("scale=720:{}:flags=lanczos", face.3))
                && graph.contains(&format!("pad=720:1280:0:{}:color=black", face.1)),
            "{graph}"
        );
        assert!(
            graph.contains(&format!("overlay=0:{},setsar=1[s0]", game.1)),
            "{graph}"
        );
    }

    #[test]
    fn a_size_scales_the_whole_frame_the_blur_the_captions_and_the_bitrate() {
        let mut clip = planned();
        clip.parts[0].layout = FULL_FRAME_ON_BLUR.into();
        clip.parts[0].crop.clear();
        clip.parts[0]
            .crop
            .insert("picture".into(), rect(0, 0, 1920, 1080));
        clip.layout_settings
            .entry(FULL_FRAME_ON_BLUR.into())
            .or_default()
            .insert(
                "placement".into(),
                json!({"picture": {"x": 0, "y": 576, "width": 1080, "height": 608}}),
            );
        let list = CaptionList {
            width: None,
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 1.0,
                file: "0000.png".into(),
            }],
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        let pic = picture();
        let mut job = wanted(&clip, &pic, Mode::Preview);
        job.captions = Some((Path::new("/c"), &list));
        job.size = Size::P2160;
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        // The blur is made small as it always was, then enlarged to the frame; the sharp picture is scaled to its place.
        assert!(
            graph.contains(
                "[a0]crop='min(iw,trunc(ih*1080/3840)*2)':ih,scale=108:192:flags=bilinear,boxblur=3:1,scale=2160:3840:flags=bicubic,drawbox=x=0:y=2368:w=iw:h=ih-2368:color=black:t=fill[bg0]"
            ),
            "{graph}"
        );
        assert!(
            graph.contains("scale=2160:1216:flags=bicubic")
                && graph.contains("overlay=0:1152,setsar=1[s0]"),
            "{graph}"
        );
        // The caption pictures, drawn at 1080 x 1920, are scaled to the frame with their colours weighted by their opacity.
        assert!(graph.contains("format=gbrap,premultiply=inplace=1,scale=2160:3840:flags=lanczos,unpremultiply=inplace=1,format=rgba"), "{graph}");
        // Preview's 9000 kbit/s is for 1080 x 1920: four times the pixels, four times the rate.
        assert!(
            plan.args
                .windows(2)
                .any(|pair| pair[0] == "-b:v" && pair[1] == "36000k"),
            "{:?}",
            plan.args
        );
        job.size = Size::P720;
        assert!(build(&job, &settings())
            .unwrap()
            .args
            .windows(2)
            .any(|pair| pair[0] == "-b:v" && pair[1] == "4000k"));
    }

    fn args_of(plan: &Plan, name: &str) -> Option<String> {
        plan.args
            .windows(2)
            .find(|pair| pair[0] == name)
            .map(|pair| pair[1].clone())
    }

    #[test]
    fn a_4k_export_uses_the_hardware_encoder_at_a_level_phones_play_and_hevc_only_above_30_frames()
    {
        let (clip, mut pic) = (planned(), picture());
        let mut job = wanted(&clip, &pic, Mode::Final);
        job.size = Size::P2160;
        let plan = build(&job, &settings()).unwrap();
        // 25 frames a second: H.264 High at level 5.1, a bitrate for the size (not 24 Mbps times four), tagged avc1 for QuickTime.
        for (name, value) in [
            ("-c:v", "h264_videotoolbox"),
            ("-b:v", "16000k"),
            ("-profile:v", "high"),
            ("-level", "5.1"),
            ("-tag:v", "avc1"),
            ("-g", "50"),
        ] {
            assert_eq!(
                args_of(&plan, name).as_deref(),
                Some(value),
                "{name}: {:?}",
                plan.args
            );
        }
        assert!(
            !plan.args.iter().any(|arg| arg == "-crf"),
            "x264 is not used at 4K"
        );
        // The 4K recipe is for the final file only: a preview or a draft at that size is made as it always was.
        for mode in [Mode::Preview, Mode::Draft] {
            let mut other = wanted(&clip, &pic, mode);
            other.size = Size::P2160;
            let plan = build(&other, &settings()).unwrap();
            assert_eq!(args_of(&plan, "-level"), None, "{mode:?}");
            assert_ne!(
                args_of(&plan, "-b:v").as_deref(),
                Some("16000k"),
                "{mode:?}"
            );
        }
        // The size of every other final export is as it was: x264 at a constant quality.
        job.size = Size::P1080;
        let usual = build(&job, &settings()).unwrap();
        assert_eq!(
            (
                args_of(&usual, "-c:v").as_deref(),
                args_of(&usual, "-crf").as_deref()
            ),
            (Some("libx264"), Some("15"))
        );
        // Above 30 frames a second H.264 needs level 5.2; the Mac's H.265 holds it as hvc1, which QuickTime and Safari play.
        pic.fps = (60, 1);
        let mut fast = wanted(&clip, &pic, Mode::Final);
        fast.size = Size::P2160;
        let plan = build(&fast, &settings()).unwrap();
        for (name, value) in [
            ("-c:v", "hevc_videotoolbox"),
            ("-b:v", "11000k"),
            ("-tag:v", "hvc1"),
        ] {
            assert_eq!(
                args_of(&plan, name).as_deref(),
                Some(value),
                "{name}: {:?}",
                plan.args
            );
        }
        fast.encoders.hevc_videotoolbox = false;
        let plan = build(&fast, &settings()).unwrap();
        assert_eq!(
            (
                args_of(&plan, "-c:v").as_deref(),
                args_of(&plan, "-level").as_deref(),
                args_of(&plan, "-tag:v").as_deref()
            ),
            (Some("h264_videotoolbox"), Some("5.2"), Some("avc1"))
        );
        // Without any hardware encoder the usual way is used, as it was.
        fast.encoders.videotoolbox = false;
        assert_eq!(
            args_of(&build(&fast, &settings()).unwrap(), "-c:v").as_deref(),
            Some("libx264")
        );
    }

    #[test]
    fn caption_pictures_drawn_at_the_frames_width_are_laid_on_as_they_are() {
        let (clip, pic) = (planned(), picture());
        let list = |width| CaptionList {
            width,
            frames: vec![CaptionFrame {
                start: 0.0,
                end: 1.0,
                file: "0000.png".into(),
            }],
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        let (usual, big) = (list(None), list(Some(2160)));
        let mut job = wanted(&clip, &pic, Mode::Final);
        job.size = Size::P2160;
        job.captions = Some((Path::new("/c"), &usual));
        let enlarged = build(&job, &settings()).unwrap();
        assert!(
            graph_of(&enlarged).contains("premultiply=inplace=1,scale=2160:3840:flags=lanczos"),
            "{}",
            graph_of(&enlarged)
        );
        job.captions = Some((Path::new("/c"), &big));
        let drawn = build(&job, &settings()).unwrap();
        assert!(graph_of(&drawn).contains("[1:v]format=rgba,scale=out_color_matrix=bt709:out_range=tv:flags=bicubic,format=yuva420p,fps=25/1[cap]"), "{}", graph_of(&drawn));
        assert!(
            !graph_of(&drawn).contains("premultiply"),
            "{}",
            graph_of(&drawn)
        );
    }

    #[test]
    fn a_clip_whose_layout_is_not_planned_is_refused_with_the_plain_problem() {
        let mut clip = planned();
        clip.parts[0].layout = "auto".into();
        let problem =
            Problem::of(&build(&wanted(&clip, &picture(), Mode::Final), &settings()).unwrap_err());
        assert_eq!(problem.code, Code::NoLayouts);
    }

    #[test]
    fn a_smaller_picture_file_is_cropped_in_its_own_pixels() {
        let (clip, mut small) = (planned(), picture());
        small.width = 1280;
        small.height = 720;
        let plan = build(&wanted(&clip, &small, Mode::Preview), &settings()).unwrap();
        assert!(
            graph_of(&plan).contains("crop=404:720:558:0"),
            "{}",
            graph_of(&plan)
        );
    }

    #[test]
    fn every_input_of_the_export_may_open_files_and_nothing_on_the_network() {
        let (clip, picture) = (planned(), picture());
        let plan = build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap();
        let inputs: Vec<usize> = plan
            .args
            .iter()
            .enumerate()
            .filter(|(_, arg)| *arg == "-i")
            .map(|(at, _)| at)
            .collect();
        assert!(!inputs.is_empty());
        for at in inputs {
            assert_eq!(
                &plan.args[at - 2..at],
                ["-protocol_whitelist", "file,crypto,data,pipe"],
                "{:?}",
                plan.args
            );
        }
    }

    #[test]
    fn every_generated_source_and_every_repeated_still_of_a_plan_is_bounded() {
        use super::super::bound::unbounded;
        let pic = picture();
        let mut staged = planned();
        staged.parts[0].layout = BAND_ON_BLACK.into();
        staged.parts[0].crop.clear();
        staged.parts[0]
            .crop
            .insert("picture".into(), rect(0, 0, 1920, 1080));
        staged
            .layout_settings
            .entry(BAND_ON_BLACK.into())
            .or_default()
            .insert(
                "placement".into(),
                json!({"picture": {"x": 54, "y": 656, "width": 972, "height": 547}}),
            );
        staged
            .layout_settings
            .get_mut(BAND_ON_BLACK)
            .unwrap()
            .insert("corners".into(), json!({"picture": 48}));
        staged.effects.push(crate::clips::Effect::new(
            crate::clips::EffectKind::ProgressBar,
            9.88,
            16.12,
        ));
        let recipes = [
            json!({"name": "x", "bg": {"kind": "colour", "colour": "#1f3a5f"}, "pad": "rounded", "opening": {"kind": "vertical_open", "seconds": 1.0, "start_height": 0.1}}),
            json!({"name": "x", "bg": {"kind": "gradient", "from": "#ff7a18", "to": "#af002d"}, "pad": "rounded", "opening": {"kind": "vertical_open", "seconds": 1.0, "start_height": 0.1, "start_width": 0.4}}),
            json!({"name": "x", "bg": {"kind": "colour", "colour": "#1f3a5f"}, "opening": {"kind": "scale_up", "seconds": 0.5, "start_height": 0.3, "start_width": 0.3}}),
            json!({"name": "x", "bg": {"kind": "black"}, "ending": {"fade_out": 0.3, "card": {"seconds": 2.0, "text": "@me"}}}),
            json!({"name": "x", "cuts": "slide", "ending": {"fade_out": 0.166, "card": {"seconds": 2.55, "fade_in": 0.47, "fade_out": 0.5, "look": "mark", "text": "@me"}}}),
            json!({"name": "x", "cuts": "dissolve"}),
            json!({"name": "x", "cuts": "dip"}),
            // A line round the speaker with a darker room, and words behind the speaker: the line's colour and the shade are generated.
            json!({"name": "x", "cutout": {"outline": "#ffffff", "dim": 0.45}, "captions": {"place": "behind"}}),
        ];
        let standing = Standing {
            file: Path::new("/v/mattes/a.mp4"),
            width: 960,
            height: 540,
            poor: &[],
        };
        let folder = crate::process::scratch("plan-bounded");
        std::fs::write(folder.join("endcard.png"), b"x").unwrap();
        std::fs::write(folder.join("0000.png"), b"x").unwrap();
        std::fs::write(folder.join("ticker.png"), b"x").unwrap();
        let strip = TickerStrip {
            file: "ticker.png".into(),
            y: 1524.0,
            height: 66.0,
            speed: 180.0,
            period: 1473.5,
            fps: 25.0,
        };
        for (n, recipe) in recipes.iter().enumerate() {
            let mut clip = staged.clone();
            clip.recipe = Some(serde_json::from_value(recipe.clone()).unwrap());
            for with_captions in [false, true] {
                // The end card's words are a caption picture: it needs them drawn.
                if (n == 3 || n == 4) && !with_captions {
                    continue;
                }
                let list = CaptionList {
                    width: None,
                    frames: vec![CaptionFrame {
                        start: 0.0,
                        end: 1.0,
                        file: "0000.png".into(),
                    }],
                    behind: vec![CaptionFrame {
                        start: 0.0,
                        end: 1.0,
                        file: "0000.png".into(),
                    }],
                    endcard: Some("endcard.png".into()),
                    ticker: Some(strip.clone()),
                    ..Default::default()
                };
                let mut job = wanted(&clip, &pic, Mode::Final);
                job.matte = Some(standing);
                if with_captions {
                    job.captions = Some((&folder, &list));
                }
                let plan = build(&job, &settings()).unwrap();
                assert_eq!(
                    unbounded(&plan.args),
                    Vec::<String>::new(),
                    "recipe {n}, captions {with_captions}: {}",
                    graph_of(&plan)
                );
                // The progress bar's source is one of those checked.
                assert!(graph_of(&plan).contains("[bar]"), "{}", graph_of(&plan));
            }
        }
    }

    #[test]
    fn words_behind_the_speaker_and_a_line_round_them_go_under_the_speaker_from_the_matte_and_any_other_clip_has_the_same_job_as_ever(
    ) {
        let picture = picture();
        let plain = build(&wanted(&planned(), &picture, Mode::Final), &settings()).unwrap();
        let standing = Standing {
            file: Path::new("/v/mattes/a.mp4"),
            width: 960,
            height: 540,
            poor: &[(1.0, 2.0)],
        };
        // A clip whose style draws with no matte is made as it always was, whatever matte is at hand.
        let usual = planned();
        let mut job = wanted(&usual, &picture, Mode::Final);
        job.matte = Some(standing);
        assert_eq!(build(&job, &settings()).unwrap(), plain);

        // Words behind the speaker: their pictures are laid on the picture, and the speaker is put back over them from the matte, before the effects.
        let whole = |file: &str| {
            vec![CaptionFrame {
                start: 0.0,
                end: 3.52,
                file: file.into(),
            }]
        };
        let list = CaptionList {
            frames: whole("blank.png"),
            behind: whole("b0000.png"),
            ..Default::default()
        };
        let behind = with_recipe(json!({"name": "x", "captions": {"place": "behind"}}));
        let mut job = wanted(&behind, &picture, Mode::Final);
        (job.captions, job.matte) = (Some((Path::new("/c"), &list)), Some(standing));
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(
            plan.behind
                .as_deref()
                .is_some_and(|listing| listing.contains("file '/c/b0000.png'")),
            "{:?}",
            plan.behind
        );
        for part in [
            "format=yuv420p[laid]",
            "[laid]split=2[lb][lp]",
            "[mat]null[mat0]",
            "[lp][mat0]alphamerge[person]",
            "[lb][capb]overlay=0:0:eof_action=pass",
            "[worded][person]overlay=0:0:eof_action=pass",
        ] {
            assert!(graph.contains(part), "{part} is not in {graph}");
        }
        // The matte is laid out as the picture is, each piece softened and made firm before it is put in its place, and black through the stretch where it
        // is poor: the frames from 1 s up to, not including, 2 s.
        assert!(
            graph.contains("gblur=sigma=1.40,lutyuv=y='clip((val-84)*3,0,255)',pad=1080:1920:"),
            "{graph}"
        );
        assert!(
            graph.contains("fps=25/1,format=gray,lutyuv=y=0:enable='between(t,0.980,1.980)'[mat]"),
            "{graph}"
        );
        // The matte's file is read inside the graph, from the start for the whole clip, and each stretch is cut by the clip's own frames (13, 44 and 31 of them).
        assert!(graph.contains("movie=filename=/v/mattes/a.mp4:seek_point=0.000,trim=end_frame=120,split=3[mv0][mv1][mv2]"), "{graph}");
        assert!(
            graph.contains("[mv1]trim=start=0.500000:end=2.260000,setpts=PTS-STARTPTS,format=gray"),
            "{graph}"
        );
        assert!(
            graph.contains("[ms0][ms1][ms2]concat=n=3:v=1:a=0") && !graph.contains("drawbox"),
            "{graph}"
        );
        // The list of the pictures behind is the last thing read; the matte is no input of the job.
        let args = plan.args.join(" ");
        assert!(
            args.contains("-i /tmp/list.txt.behind -filter_complex")
                && !args.contains("-i /v/mattes/a.mp4"),
            "{args}"
        );
        assert_eq!(plan.frames, plain.frames);

        // With no matte the same pictures are laid on the picture, under the others, and nobody is cut out.
        job.matte = None;
        let alone = build(&job, &settings()).unwrap();
        assert!(
            graph_of(&alone).contains("[laid][capb]overlay")
                && graph_of(&alone).contains("[worded]null")
                && !graph_of(&alone).contains("alphamerge"),
            "{}",
            graph_of(&alone)
        );

        // A stretch of a draft reads the matte from where the stretch starts, and its poor stretch is on the stretch's own clock.
        (job.matte, job.window, job.sound) =
            (Some(standing), Some(Window { from: 25, to: 60 }), None);
        let piece = build(&job, &settings()).unwrap();
        assert!(
            graph_of(&piece)
                .contains("movie=filename=/v/mattes/a.mp4:seek_point=0.780,trim=end_frame=67,")
                && graph_of(&piece).contains("trim=start=0.980000:end="),
            "{}",
            graph_of(&piece)
        );
        assert!(
            graph_of(&piece).contains("lutyuv=y=0:enable='between(t,0.000,0.980)'[mat]"),
            "{}",
            graph_of(&piece)
        );
        // The picture alone (the first half of a draft's piece) has none of it.
        (job.stage, job.window) = (Stage::Base, Some(Window { from: 25, to: 60 }));
        assert!(!graph_of(&build(&job, &settings()).unwrap()).contains("[mat]"));

        // A line round the speaker, and what is behind them darker: the line is the matte made fatter, under the speaker; where the matte is poor nothing is darker.
        let lined =
            with_recipe(json!({"name": "x", "cutout": {"outline": "#ffffff", "dim": 0.45}}));
        let mut job = wanted(&lined, &picture, Mode::Final);
        job.matte = Some(standing);
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        // The pictures' own area is drawn as boxes, one for each stretch on its frames (the first is frames 0 to 12), and is black where the matte is poor;
        // the line is the speaker made fatter and kept to that area, and so is the dark.
        for part in [
            "[mat]split=3[mat0][mat1][mat2]",
            "[mat2]lutyuv=y=0,format=yuv420p,drawbox=x=0:y=0:w=1080:h=1920:color=white:t=fill:enable='between(t,0.0000,0.4999)',",
            "lutyuv=y='gte(val,128)*255',lutyuv=y=0:enable='between(t,0.980,1.980)',split=2[area0][area1]",
            "[mat1]gblur=sigma=3.30,lutyuv=y='clip((val-14)*14,0,255)'[fat0]",
            "[fat0][area0]blend=all_mode=multiply,split=2[fat][inked]",
            "[blacked]format=yuv420p,drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill[shade]",
            "[shaded0]lutyuv=y=val*0.450[shaded]",
            "[shade][shaded]alphamerge[dark]",
            "[lb][dark]overlay",
            "[inked]format=yuv420p,drawbox=x=0:y=0:w=iw:h=ih:color=0xffffff:t=fill[ink]",
            "[ink][fat]alphamerge[line]",
            "[dimmed][line]overlay",
            "[lined][person]overlay",
        ] {
            assert!(graph.contains(part), "{part} is not in {graph}");
        }
        assert_eq!(plan.behind, None);
        // Nothing of it is a picture ffmpeg makes by itself: such a source would run on after the last frame.
        assert!(!graph.contains("color=c="), "{graph}");
        // The same clip with no matte is the picture as filmed.
        job.matte = None;
        assert_eq!(
            graph_of(&build(&job, &settings()).unwrap()),
            graph_of(&plain)
        );
    }

    #[test]
    fn the_poor_stretches_of_a_matte_are_told_on_the_clock_of_what_is_being_made() {
        assert_eq!(poor_in(&[], 0.0, 10.0, 25.0), "");
        // The frames from 1 s up to, not including, 2 s: at 25 frames a second the last of them is at 1.96 s, and the frame at 2 s is good again.
        assert_eq!(
            poor_in(&[(1.0, 2.0), (8.0, 12.0)], 0.0, 10.0, 25.0),
            "between(t,0.980,1.980)+between(t,7.980,11.980)"
        );
        // A stretch that starts 5 seconds in and is 2 seconds long: only what falls in it, from its own zero.
        assert_eq!(
            poor_in(&[(1.0, 2.0), (4.0, 5.5), (9.0, 12.0)], 5.0, 2.0, 25.0),
            "between(t,0.000,0.480)"
        );
    }

    #[test]
    fn a_blurred_background_fills_the_frame_for_a_clip_whose_style_says_how_it_is_framed_and_cut_outs_are_sharpened(
    ) {
        // The engine's own fallback (no style): black under the picture, as it always was.
        let mut clip = made();
        assert!(!blur_fills(&clip));
        let recipe = |value: serde_json::Value| {
            Some(serde_json::from_value::<crate::clips::Recipe>(value).unwrap())
        };
        clip.recipe = recipe(serde_json::json!({"name": "x"}));
        assert!(!blur_fills(&clip));
        // A gaming clip has no black under its picture, whatever its captions do: the blur is behind everything.
        for name in ["gaming_nocam", "gaming_seam"] {
            clip.recipe = recipe(serde_json::json!({"name": name}));
            assert!(blur_fills(&clip), "{name}");
        }
        clip.recipe = recipe(serde_json::json!({"name": "x"}));
        // A style that says the background is blurred, or how the clip is framed: the blur is behind everything.
        for style in [
            serde_json::json!({"name": "x", "bg": {"kind": "blur"}}),
            serde_json::json!({"name": "x", "frame": "solo"}),
            serde_json::json!({"name": "x", "several": {"two": "stacked"}}),
        ] {
            clip.recipe = recipe(style);
            assert!(blur_fills(&clip));
        }
        assert!(
            stage::blurred((1080, 3840), (108, 192), 3, (1080, 1920), Some(1340))
                .contains("drawbox=x=0:y=1340")
        );
        assert!(
            !stage::blurred((1080, 3840), (108, 192), 3, (1080, 1920), None).contains("drawbox")
        );
        // A piece shown at more than 2.75 times its size is sharpened; the usual close crop (a 608 wide crop to 1080) and the gaming layout never are.
        let crop = |width: u32| Rect {
            x: 0,
            y: 0,
            width,
            height: 400,
        };
        assert!(sharpens(
            TWO_UP,
            crop(270),
            (0, 0, 1080, 954),
            Size::default()
        ));
        assert!(!sharpens(
            SPEAKER_FOCUS,
            crop(608),
            (0, 0, 1080, 1920),
            Size::default()
        ));
        assert!(!sharpens(
            FACECAM_ABOVE_GAMEPLAY,
            crop(270),
            (0, 0, 1080, 954),
            Size::default()
        ));
        for layout in crate::layouts::slot::GAMING_FRAMES {
            assert!(
                !sharpens(layout, crop(270), (0, 0, 1080, 954), Size::default()),
                "{layout} is sharpened"
            );
        }
        // The filter that places a piece says so itself: scaled, sharpened, then put on black.
        assert_eq!(
            place_filter((0, 100, 1080, 600), "lanczos", Size::default(), 1920, true),
            format!(
                "scale=1080:600:flags=lanczos,{},pad=1080:1920:0:100:color=black",
                stage::SHARPEN
            )
        );
        assert_eq!(
            place_filter((0, 0, 1080, 1920), "lanczos", Size::default(), 1920, true),
            format!("scale=1080:1920:flags=lanczos,{}", stage::SHARPEN)
        );
        assert!(
            !place_filter((0, 0, 1080, 1920), "lanczos", Size::default(), 1920, false)
                .contains("unsharp")
        );
    }

    /// A clip of 20 seconds (frames 25 to 525 of the picture) that opens with its best moment, 20.00 to 26.00 s: the lead is 150 frames, from frame 275.
    fn leading() -> ClipFile {
        let mut clip = planned();
        clip.kept = vec![Span {
            start: 10.0,
            end: 30.0,
        }];
        clip.cuts.clear();
        clip.recipe =
            Some(serde_json::from_value(json!({"name": "x", "best_first": true})).unwrap());
        clip.best_moment = Some(crate::clips::BestMoment {
            start: 20.0,
            end: 26.0,
            by: crate::clips::MomentBy::Manual,
        });
        clip
    }

    /// The same clip with its switch off: what the video is without the lead.
    fn without_lead(mut clip: ClipFile) -> ClipFile {
        clip.recipe.as_mut().unwrap().best_first = false;
        clip
    }

    fn has(plan: &Plan, a: &str, b: &str) -> bool {
        plan.args
            .windows(2)
            .any(|pair| pair[0] == a && pair[1] == b)
    }

    #[test]
    fn the_lead_is_cut_from_the_best_moment_with_the_clips_own_layout_and_the_whole_job_reads_the_picture_twice(
    ) {
        let (clip, picture) = (leading(), picture());
        let plan = build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        // 150 frames of the lead, 500 of the clip.
        assert_eq!(plan.frames, 150 + 500);
        assert!(has(&plan, "-t", "26.000000"), "{:?}", plan.args);
        // The lead is the first branch of the join, read from an input of its own that is the last (after the sound), from just before frame 275.
        assert!(graph.starts_with("[0:v]null[v1];[2:v]null[v0];[v0]trim=start=0.000000:end=6.000000,setpts=PTS-STARTPTS[t0];"), "{graph}");
        assert!(
            graph.contains("[v1]trim=start=0.000000:end=20.000000,setpts=PTS-STARTPTS[t1];"),
            "{graph}"
        );
        assert!(
            graph.contains("[s0][s1]concat=n=2:v=1:a=0,fps=25/1"),
            "{graph}"
        );
        let args = plan.args.join(" ");
        assert!(args.contains("-ss 0.980000 -t 20.080000 -protocol_whitelist file,crypto,data,pipe -i /v/section.mp4"), "{args}");
        assert!(args.contains("-i /tmp/sound.wav -ss 10.980000 -t 6.080000 -protocol_whitelist file,crypto,data,pipe -i /v/section.mp4 -filter_complex"), "{args}");
        assert_eq!(
            plan.args
                .iter()
                .filter(|arg| *arg == "/v/section.mp4")
                .count(),
            2
        );
        // The sound is still the second input.
        assert!(has(&plan, "-map", "1:a"));
        // The lead is drawn as the clip is at that moment: the same crop and placement as the clip's stretch there.
        assert_eq!(graph.matches("crop=606:1080:838:0,scale=1080:1920:flags=lanczos+accurate_rnd+full_chroma_int,setsar=1").count(), 2);
    }

    #[test]
    fn a_window_inside_the_lead_reads_the_lead_and_a_window_of_the_clip_is_made_as_it_is_without_a_lead(
    ) {
        let (clip, picture) = (leading(), picture());
        let off = without_lead(leading());
        let job = |clip: &ClipFile, stage: Stage, window: Window| {
            let mut job = wanted(clip, &picture, Mode::Draft);
            job.stage = stage;
            job.window = Some(window);
            job.base = (stage == Stage::Finish).then_some(Path::new("/x/base.mp4"));
            job.sound = None;
            build(&job, &settings()).unwrap()
        };
        // A window of the lead is read from the moment (frame 275 plus the 10 frames in) with the one input.
        let inside = job(&clip, Stage::Base, Window { from: 10, to: 40 });
        assert_eq!(inside.frames, 30);
        assert!(
            has(&inside, "-ss", "11.380000") && has(&inside, "-t", "1.280000"),
            "{:?}",
            inside.args
        );
        assert_eq!(
            inside
                .args
                .iter()
                .filter(|arg| *arg == "/v/section.mp4")
                .count(),
            1
        );
        assert!(
            graph_of(&inside).contains("[v0]trim=start=0.000000:end=1.200000"),
            "{}",
            graph_of(&inside)
        );
        // A window of the clip is what the same window of the clip is without a lead, moved by the lead's length: the same picture, the same job of everything
        // after it (this clip has no bar and no fade).
        for stage in [Stage::Base, Stage::Finish] {
            let (with, plain) = (
                job(
                    &clip,
                    stage,
                    Window {
                        from: 150 + 25,
                        to: 150 + 75,
                    },
                ),
                job(&off, stage, Window { from: 25, to: 75 }),
            );
            assert_eq!(with, plain, "{stage:?}");
        }
        // No window runs from the lead into the clip in a draft, but a job that does reads both, each from where it starts.
        let across = job(&clip, Stage::Whole, Window { from: 135, to: 165 });
        assert_eq!(across.frames, 30);
        assert!(
            graph_of(&across).starts_with("[0:v]null[v1];[1:v]null[v0];"),
            "{}",
            graph_of(&across)
        );
    }

    #[test]
    fn a_clip_with_no_lead_has_the_same_job_as_ever_whatever_its_best_moment_says() {
        let picture = picture();
        let plain = planned();
        // The switch is off, the moment is in the clip's first seconds, the clip is short, the moment is cut: none of them plays, none changes the job.
        let mut off = leading();
        off.recipe.as_mut().unwrap().best_first = false;
        let mut early = leading();
        early.best_moment = Some(crate::clips::BestMoment {
            start: 11.0,
            end: 17.0,
            by: crate::clips::MomentBy::Manual,
        });
        let mut short = leading();
        short.kept = vec![Span {
            start: 10.0,
            end: 20.0,
        }];
        let mut cut = leading();
        cut.kept = vec![
            Span {
                start: 10.0,
                end: 21.0,
            },
            Span {
                start: 25.0,
                end: 34.0,
            },
        ];
        cut.cuts = made().cuts.into_iter().take(1).collect();
        for clip in [&off, &early, &short, &cut] {
            assert!(clip.lead().is_none());
            let mut twin = clip.clone();
            twin.best_moment = None;
            for mode in [Mode::Final, Mode::Draft] {
                assert_eq!(
                    build(&wanted(clip, &picture, mode), &settings()).unwrap(),
                    build(&wanted(&twin, &picture, mode), &settings()).unwrap()
                );
            }
        }
        // And a clip without the fields is the graph it was.
        assert_eq!(
            build(&wanted(&plain, &picture, Mode::Final), &settings())
                .unwrap()
                .frames,
            13 + 44 + 31
        );
    }

    #[test]
    fn the_progress_bar_and_a_look_run_over_the_lead_too_and_a_zoom_stays_in_the_clip() {
        let picture = picture();
        let mut clip = leading();
        clip.effects = vec![
            crate::clips::Effect::new(crate::clips::EffectKind::ProgressBar, 10.0, 30.0),
            crate::clips::Effect::new(crate::clips::EffectKind::Zoom, 15.0, 15.8),
        ];
        let bar_of = |clip: &ClipFile, window: Option<Window>| {
            let mut job = wanted(clip, &picture, Mode::Final);
            job.window = window;
            let plan = build(&job, &settings()).unwrap();
            graph_of(&plan).to_string()
        };
        // The bar slides from the video's first frame to its last: 26 seconds, and the zoom is 5 s into the clip, so 11 s into the video.
        let graph = bar_of(&clip, None);
        assert!(
            graph.contains("overlay=x='-1080+1080*clip((t-0.00000)/26.00000,0,1)'"),
            "{graph}"
        );
        assert!(
            graph.contains("enable='between(t,11.0000,11.8000)'"),
            "{graph}"
        );
        // Without the lead it is the clip's own.
        let graph = bar_of(&without_lead(clip.clone()), None);
        assert!(
            graph.contains("clip((t-0.00000)/20.00000,0,1)")
                && graph.contains("enable='between(t,5.0000,5.8000)'"),
            "{graph}"
        );
        // A window of the lead has the bar part of the way and no zoom; a window of the clip has the zoom where it was in the clip, on its own clock.
        let lead = bar_of(&clip, Some(Window { from: 0, to: 150 }));
        assert!(
            lead.contains("clip((t-0.00000)/26.00000,0,1)") && !lead.contains("perspective"),
            "{lead}"
        );
        let later = bar_of(
            &clip,
            Some(Window {
                from: 150 + 100,
                to: 150 + 200,
            }),
        );
        // (The window starts 10 s into the video, which is 100 frames into the clip: the bar is 10 s of 26 s along when it starts.)
        assert!(
            later.contains("clip((t--10.00000)/26.00000,0,1)"),
            "{later}"
        );
        assert!(
            later.contains("enable='between(t,1.0000,1.8000)'"),
            "{later}"
        );
    }

    #[test]
    fn the_cuts_of_the_clip_are_drawn_where_they_fall_in_the_video_and_the_join_is_a_plain_cut() {
        let picture = picture();
        let mut clip = leading();
        // Two kept parts: 10 to 20 s and 22 to 32 s. The lead is in the second, 26.0 to 32.0 s.
        clip.kept = vec![
            Span {
                start: 10.0,
                end: 20.0,
            },
            Span {
                start: 22.0,
                end: 32.0,
            },
        ];
        clip.cuts = made().cuts.into_iter().take(1).collect();
        clip.best_moment = Some(crate::clips::BestMoment {
            start: 26.0,
            end: 32.0,
            by: crate::clips::MomentBy::Manual,
        });
        clip.recipe = Some(
            serde_json::from_value(json!({"name": "x", "best_first": true, "cuts": "dissolve"}))
                .unwrap(),
        );
        let plan = build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        // The cut is 250 frames into the clip: 400 into the video; the join at frame 150 has no move.
        assert!(
            graph.contains("overlay=enable='between(t,15.98000,16.06000)'"),
            "{graph}"
        );
        assert_eq!(graph.matches("between(t,").count(), 1, "{graph}");
        assert!(graph.contains("tmix=frames=3"));
        // A job for the lead alone has no cut to draw.
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.window = Some(Window { from: 0, to: 150 });
        assert!(!graph_of(&build(&job, &settings()).unwrap()).contains("tmix"));
    }

    #[test]
    fn the_vertical_open_is_left_out_when_a_lead_plays_and_a_fade_up_stays_at_the_first_frame() {
        let picture = picture();
        let opened = |opening: serde_json::Value, window: Option<Window>| {
            let mut clip = leading();
            clip.recipe = Some(
                serde_json::from_value(
                    json!({"name": "x", "best_first": true, "opening": opening}),
                )
                .unwrap(),
            );
            let mut job = wanted(&clip, &picture, Mode::Final);
            job.window = window;
            graph_of(&build(&job, &settings()).unwrap()).to_string()
        };
        let vertical = json!({"kind": "vertical_open", "seconds": 1.0, "start_height": 0.1});
        assert!(!opened(vertical.clone(), None).contains("[k0]"));
        // (The same clip with no lead draws it.)
        let mut clip = without_lead(leading());
        clip.recipe.as_mut().unwrap().opening = Some(serde_json::from_value(vertical).unwrap());
        let drawn = graph_of(&build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap())
            .to_string();
        assert!(drawn.contains("[k0]"), "{drawn}");
        assert_eq!(recipe_frames(&clip, 25.0).opening, 27);
        clip.recipe.as_mut().unwrap().best_first = true;
        assert_eq!(recipe_frames(&clip, 25.0).opening, 0);
        // The fade up is on the lead's first frame, and not on a window of the clip.
        let fade = json!({"kind": "fade_up", "seconds": 0.8, "lead": 0.0});
        assert!(opened(fade.clone(), Some(Window { from: 0, to: 150 }))
            .contains("fade=t=in:st=0:d=0.8000"));
        assert!(!opened(fade, Some(Window { from: 150, to: 250 })).contains("fade=t=in"));
    }

    #[test]
    fn the_matte_of_the_lead_is_read_from_its_own_source_at_the_frames_the_moment_has_in_the_clip()
    {
        let picture = picture();
        let mut clip = leading();
        clip.recipe = Some(serde_json::from_value(json!({"name": "x", "best_first": true, "cutout": {"outline": "#ffffff", "dim": 0.45}})).unwrap());
        let standing = Standing {
            file: Path::new("/v/mattes/a.mp4"),
            width: 960,
            height: 540,
            poor: &[(10.0, 11.0), (19.0, 21.0)],
        };
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.matte = Some(standing);
        let plan = build(&job, &settings()).unwrap();
        let graph = graph_of(&plan);
        // The lead is the clip's frames 250 to 400: its source starts a fifth of a second before the first of them (9.98 s), the clip's from the start.
        assert!(
            graph.contains("movie=filename=/v/mattes/a.mp4:seek_point=9.780,trim=end_frame=")
                && graph.contains(
                    "[mv0];movie=filename=/v/mattes/a.mp4:seek_point=0.000,trim=end_frame="
                ),
            "{graph}"
        );
        assert!(
            graph
                .contains("[mv0]trim=start=9.980000:end=15.980000,setpts=PTS-STARTPTS,format=gray"),
            "{graph}"
        );
        assert!(
            graph
                .contains("[mv1]trim=start=0.000000:end=19.980000,setpts=PTS-STARTPTS,format=gray"),
            "{graph}"
        );
        assert!(graph.contains("[ms0][ms1]concat=n=2:v=1:a=0"), "{graph}");
        // The matte's file is no input of the job, and the pictures' areas are on the video's clock: the lead's, then the clip's.
        assert!(!plan.args.join(" ").contains("-i /v/mattes/a.mp4"));
        assert!(
            graph.contains("enable='between(t,0.0000,5.9799)'")
                && graph.contains("enable='between(t,5.9800,25.9799)'"),
            "{graph}"
        );
        // A window of the clip reads the matte where it did without a lead, and a window of the lead reads the moment's frames from the one source.
        let piece = |clip: &ClipFile, window: Window| {
            let mut job = wanted(clip, &picture, Mode::Draft);
            (job.matte, job.window, job.sound, job.stage, job.base) = (
                Some(standing),
                Some(window),
                None,
                Stage::Finish,
                Some(Path::new("/x/base.mp4")),
            );
            graph_of(&build(&job, &settings()).unwrap()).to_string()
        };
        assert_eq!(
            piece(
                &clip,
                Window {
                    from: 150 + 25,
                    to: 150 + 75
                }
            ),
            piece(&without_lead(clip.clone()), Window { from: 25, to: 75 })
        );
        let in_lead = piece(&clip, Window { from: 10, to: 40 });
        assert!(
            in_lead.contains("movie=filename=/v/mattes/a.mp4:seek_point=10.180,trim=end_frame=")
                && in_lead.matches("movie=").count() == 1,
            "{in_lead}"
        );
        assert!(
            in_lead.contains("[mv0]trim=start=10.380000:end=11.580000"),
            "{in_lead}"
        );
        // Where the matte is poor: the clip's 10 to 11 s is the lead's first second (the lead starts 10 s into the clip), and is 6 s later in the video
        // too; the clip's 19 to 21 s is only there.
        assert!(graph.contains("lutyuv=y=0:enable='between(t,0.000,0.980)+between(t,15.980,16.980)+between(t,24.980,26.980)'"), "{graph}");
    }

    #[test]
    fn a_one_frame_stretch_at_the_start_of_the_clip_reads_the_clips_first_matte_frame_and_not_the_one_after_the_lead(
    ) {
        let picture = picture();
        let mut clip = leading();
        clip.recipe = Some(serde_json::from_value(json!({"name": "x", "best_first": true, "cutout": {"outline": "#ffffff", "dim": 0.45}})).unwrap());
        // A zoom that is on for the clip's first frame only (frame 25 of the picture).
        clip.zooms = vec![
            Zoom {
                at: 10.0,
                zoom: 1.12,
            },
            Zoom {
                at: 10.03,
                zoom: 1.0,
            },
        ];
        let shown = stretches(&clip, &frame_spans(&clip, &picture), 25.0);
        assert_eq!(
            shown
                .iter()
                .map(|stretch| (stretch.first, stretch.frames))
                .collect::<Vec<_>>(),
            [(25, 1), (26, 499)]
        );
        let standing = Standing {
            file: Path::new("/v/mattes/a.mp4"),
            width: 960,
            height: 540,
            poor: &[],
        };
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.matte = Some(standing);
        let graph = graph_of(&build(&job, &settings()).unwrap()).to_string();
        // The clip's matte is read from its first frame to its last (the one-frame stretch goes with the stretch after it), and the lead's is as it was:
        // the lead's last run takes no frame of the clip.
        assert!(
            graph
                .contains("[mv1]trim=start=0.000000:end=19.980000,setpts=PTS-STARTPTS,format=gray"),
            "{graph}"
        );
        assert!(
            graph
                .contains("[mv0]trim=start=9.980000:end=15.980000,setpts=PTS-STARTPTS,format=gray"),
            "{graph}"
        );
        assert!(graph.contains("[ms0][ms1]concat=n=2:v=1:a=0"), "{graph}");
    }

    #[test]
    fn the_lead_is_read_from_the_last_input_whatever_the_job_reads_before_it() {
        let picture = picture();
        let mut clip = leading();
        clip.recipe = Some(serde_json::from_value(json!({"name": "x", "best_first": true, "captions": {"place": "behind"}, "ending": {"card": {"seconds": 1.0, "image": "/etc/hosts"}}})).unwrap());
        let whole = |file: &str| {
            vec![CaptionFrame {
                start: 0.0,
                end: 26.0,
                file: file.into(),
            }]
        };
        let list = CaptionList {
            frames: whole("blank.png"),
            behind: whole("b0000.png"),
            ..Default::default()
        };
        let mut job = wanted(&clip, &picture, Mode::Final);
        job.captions = Some((Path::new("/c"), &list));
        let plan = build(&job, &settings()).unwrap();
        // The picture (0), the captions (1), the sound (2), the end card's still (3), the pictures behind the speaker (4), and then the lead's: 5.
        assert!(
            graph_of(&plan).starts_with("[0:v]null[v1];[5:v]null[v0];"),
            "{}",
            graph_of(&plan)
        );
        let args = plan.args.join(" ");
        assert!(args.contains("-i /tmp/list.txt.behind -ss 10.980000 -t 6.080000 -protocol_whitelist file,crypto,data,pipe -i /v/section.mp4 -filter_complex"), "{args}");
        assert_eq!(plan.frames, 150 + 500 + 25);
    }

    #[test]
    fn the_poor_stretches_of_a_matte_are_told_on_the_video_s_clock_with_a_lead() {
        assert_eq!(poor_on_video(&[(1.0, 2.0)], 0.0, 0.0), [(1.0, 2.0)]);
        // The lead starts 10 s into the clip and is 6 s long: the part of a poor stretch that is in it is there too, and every one is 6 s later.
        assert_eq!(
            poor_on_video(&[(9.0, 11.0), (20.0, 21.0)], 10.0, 6.0),
            [(0.0, 1.0), (15.0, 17.0), (26.0, 27.0)]
        );
    }

    /// `leading()` with two 18+ parts: 21.0 to 23.0 s of the stream (inside the lead, which plays 20 to 26) and 12.0 to 13.0 s (in the clip, which plays 10 to 30).
    fn mature_clip() -> ClipFile {
        let mut clip = leading();
        let part = |start: f64, end: f64| crate::clips::Mature {
            start,
            end,
            kind: "nudity".into(),
            reason: "bare".into(),
        };
        clip.mature = vec![part(21.0, 23.0), part(12.0, 13.0)];
        clip
    }

    #[test]
    fn the_gameplay_is_blurred_only_for_the_seconds_of_an_18_plus_part_in_the_lead_and_in_the_clip_and_in_no_other_job(
    ) {
        let picture = picture();
        let clip = mature_clip();
        let plan = build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        // The lead (stretch 0, from 20 s of the stream) is blurred from its 1st to its 3rd second; the clip (stretch 1, from 10 s) from its 2nd to its 3rd and, where the
        // lead's own part is, from its 11th to its 13th (the same source seconds are in both); the picture the layout crops is the blurred one, so the preview, the
        // final and the lead all get it from this one place.
        assert!(
            graph.contains("[v0]trim=start=0.000000:end=6.000000,setpts=PTS-STARTPTS[w0];"),
            "{graph}"
        );
        assert!(
            graph.contains("[v1]trim=start=0.000000:end=20.000000,setpts=PTS-STARTPTS[w1];"),
            "{graph}"
        );
        assert!(graph.contains("[w0]split=2[mk0][mb0];[mb0]crop=606:1080:838:0,scale=36:66:flags=area,boxblur=3:2,scale=606:1080:flags=bilinear[mz0];[mk0][mz0]overlay=838:0:enable='between(t,1.000,3.000)'[t0];"), "{graph}");
        assert!(
            graph.contains(
                "overlay=838:0:enable='between(t,2.000,3.000)+between(t,11.000,13.000)'[t1];"
            ),
            "{graph}"
        );
        // The layout then crops and places the blurred picture as it always did.
        assert!(
            graph.contains("[t0]crop=606:1080:838:0,scale=1080:1920"),
            "{graph}"
        );
        // A clip with no 18+ part, with the blur turned off, or with the parts and a stretch that meets none: no blur filter, and the job is the one it was.
        let plain = build(&wanted(&leading(), &picture, Mode::Final), &settings()).unwrap();
        assert!(!graph_of(&plain).contains("boxblur"));
        let mut off = mature_clip();
        off.blur_mature = Some(false);
        assert_eq!(
            build(&wanted(&off, &picture, Mode::Final), &settings()).unwrap(),
            plain
        );
        assert_eq!(
            plain,
            build(&wanted(&leading(), &picture, Mode::Final), &settings()).unwrap()
        );
        let job = |clip: &ClipFile, window: Window| {
            let mut job = wanted(clip, &picture, Mode::Draft);
            job.stage = Stage::Base;
            job.window = Some(window);
            job.sound = None;
            build(&job, &settings()).unwrap()
        };
        // The clip's frames 200 to 225 of the video (source 12 to 13 s) have it; 8 to 10 s of the clip (frames 350 to 400 of the video) do not.
        assert!(graph_of(&job(
            &clip,
            Window {
                from: 150 + 50,
                to: 150 + 75
            }
        ))
        .contains("boxblur"));
        let outside = Window {
            from: 150 + 200,
            to: 150 + 250,
        };
        assert_eq!(job(&clip, outside), job(&leading(), outside));
        // A piece in the lead that has the blur says so on its own clock, from the piece's first frame.
        let piece = job(&clip, Window { from: 10, to: 100 });
        assert!(
            graph_of(&piece).contains("enable='between(t,0.600,2.600)'"),
            "{}",
            graph_of(&piece)
        );
    }

    /// A gaming clip of one second (10 to 11 s of the stream) in `layout`, with 18+ parts at 10.2 to 10.6 s, with the crops and placements of the layout's tests.
    fn gaming_with_mature(layout: &str) -> ClipFile {
        let mut clip = planned();
        clip.kept = vec![Span {
            start: 10.0,
            end: 11.0,
        }];
        clip.cuts.clear();
        clip.mature = vec![crate::clips::Mature {
            start: 10.2,
            end: 10.6,
            kind: "nudity".into(),
            reason: "bare".into(),
        }];
        clip.parts[0].layout = layout.into();
        clip.parts[0].crop.clear();
        let (crops, placement): (Vec<(&str, Rect)>, serde_json::Value) = match layout {
            FACECAM_ABOVE_GAMEPLAY => (
                vec![
                    ("face", rect(0, 470, 390, 220)),
                    ("game", rect(390, 0, 1216, 1080)),
                ],
                json!({"face": {"x": 0, "y": 290, "width": 1080, "height": 608}, "game": {"x": 0, "y": 898, "width": 1080, "height": 959}}),
            ),
            GAME_WITH_WINDOW => (
                vec![
                    ("window", rect(100, 480, 270, 270)),
                    ("game", rect(480, 0, 845, 1080)),
                ],
                json!({"window": {"x": 24, "y": 1346, "width": 340, "height": 340}, "game": {"x": 0, "y": 330, "width": 1080, "height": 1380}}),
            ),
            GAME_BOX_WITH_CAMERA => (
                vec![
                    ("inset", rect(0, 460, 480, 270)),
                    ("game", rect(552, 0, 1296, 1080)),
                ],
                json!({"inset": {"x": 0, "y": 1280, "width": 700, "height": 394}, "game": {"x": 0, "y": 510, "width": 1080, "height": 900}}),
            ),
            GAME_ONLY => (
                vec![("picture", rect(390, 0, 1216, 1080))],
                json!({"picture": {"x": 0, "y": 330, "width": 1080, "height": 960}}),
            ),
            _ => (
                vec![("picture", rect(0, 0, 606, 400))],
                json!({"picture": {"x": 0, "y": 400, "width": 1080, "height": 713}}),
            ),
        };
        for (name, crop) in crops {
            clip.parts[0].crop.insert(name.into(), crop);
        }
        clip.layout_settings
            .entry(layout.into())
            .or_default()
            .insert("placement".into(), placement);
        clip
    }

    #[test]
    fn a_layout_with_a_camera_of_its_own_cuts_the_camera_from_the_sharp_picture_and_the_gameplay_from_the_blurred_one_whether_it_is_staged_or_not(
    ) {
        let picture = picture();
        // Plain: the camera and the gameplay are the two pictures, with no split of one.
        let clip = gaming_with_mature(FACECAM_ABOVE_GAMEPLAY);
        let plan = build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap();
        let graph = graph_of(&plan);
        assert!(graph.contains("[w0]split=3[t0][mk0][mb0];[mb0]crop=1216:1080:390:0,scale=76:66:flags=area,boxblur=3:2,scale=1216:1080:flags=bilinear[mz0];[mk0][mz0]overlay=390:0:enable='between(t,0.200,0.600)'[tg0];"), "{graph}");
        assert!(
            graph.contains("[t0]crop=390:220:0:470,")
                && graph.contains("[tg0]crop=1216:1080:390:0,"),
            "{graph}"
        );
        assert!(
            !graph.contains("[a0]") && !graph.contains("[b0]"),
            "{graph}"
        );
        // Staged (a game box with a camera, a window, or any frame given a background): the same two pictures, each split for the pieces cut from it.
        for layout in [GAME_BOX_WITH_CAMERA, GAME_WITH_WINDOW] {
            let clip = gaming_with_mature(layout);
            let graph =
                graph_of(&build(&wanted(&clip, &picture, Mode::Final), &settings()).unwrap())
                    .to_string();
            assert!(
                graph.contains("[w0]split=3[t0][mk0][mb0];") && graph.contains("overlay="),
                "{layout}: {graph}"
            );
            assert!(
                graph.contains("[tg0]split=1[i0_0];") || graph.contains("[tg0]split=1[i0_0]"),
                "{layout}: {graph}"
            );
            assert!(graph.contains("[t0]split=1[i0_1]"), "{layout}: {graph}");
            // The game (the first piece) is read from the blurred picture and the camera from the sharp one.
            assert!(
                graph.contains("[i0_0]crop=") && graph.contains("[i0_1]crop="),
                "{layout}: {graph}"
            );
        }
        let staged = {
            let mut clip = gaming_with_mature(FACECAM_ABOVE_GAMEPLAY);
            clip.recipe =
                Some(serde_json::from_value(json!({"name": "x", "bg": {"kind": "blur"}})).unwrap());
            clip
        };
        let graph = graph_of(&build(&wanted(&staged, &picture, Mode::Final), &settings()).unwrap())
            .to_string();
        // With a blurred background there is a copy of the picture for it too: from the blurred picture, so that the background shows nothing either.
        assert!(
            graph.contains("[t0]split=1[i0_0]") && graph.contains("[tg0]split=2[i0_1][i0_2]"),
            "{graph}"
        );
        // A layout that is only the gameplay has one picture, blurred; the camera band has no gameplay and nothing is blurred.
        let graph = graph_of(
            &build(
                &wanted(&gaming_with_mature(GAME_ONLY), &picture, Mode::Final),
                &settings(),
            )
            .unwrap(),
        )
        .to_string();
        assert!(
            graph.contains("[w0]split=2[mk0][mb0];")
                && graph.contains("[mk0][mz0]overlay=390:0:enable='between(t,0.200,0.600)'[t0];")
                && !graph.contains("[tg0]"),
            "{graph}"
        );
        let band = graph_of(
            &build(
                &wanted(&gaming_with_mature(CAMERA_BAND), &picture, Mode::Final),
                &settings(),
            )
            .unwrap(),
        )
        .to_string();
        assert!(!band.contains("boxblur"), "{band}");
        // With no `game` and no `picture` crop the whole picture is the region.
        let mut bare = gaming_with_mature(GAME_ONLY);
        bare.parts[0].crop.clear();
        assert_eq!(
            mature::region(&bare.parts[0], (0, 0, 1920, 1080), |_| (0, 0, 0, 0)),
            (0, 0, 1920, 1080)
        );
        // A clip with no 18+ part is the graph it was in every one of these layouts.
        for layout in [
            FACECAM_ABOVE_GAMEPLAY,
            GAME_BOX_WITH_CAMERA,
            GAME_WITH_WINDOW,
            GAME_ONLY,
        ] {
            let mut plain = gaming_with_mature(layout);
            plain.mature.clear();
            let graph =
                graph_of(&build(&wanted(&plain, &picture, Mode::Final), &settings()).unwrap())
                    .to_string();
            assert!(
                !graph.contains("[w0]") && !graph.contains("[tg0]") && !graph.contains("boxblur"),
                "{layout}: {graph}"
            );
        }
    }

    /// The gray pixels of the crop `w`:`h`:`x`:`y` of the frame at `at` seconds of `video`.
    fn gray(video: &Path, at: f64, (w, h, x, y): (u32, u32, u32, u32)) -> Vec<u8> {
        let out = std::process::Command::new(crate::intake::media::tool("ffmpeg").unwrap())
            .args(["-v", "error", "-ss", &format!("{at}"), "-i"])
            .arg(video)
            .args([
                "-frames:v",
                "1",
                "-vf",
                &format!("crop={w}:{h}:{x}:{y},format=gray"),
                "-f",
                "rawvideo",
                "-",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success() && out.stdout.len() == (w * h) as usize,
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    /// How far apart two pictures are, as the mean difference of their pixels.
    fn apart(a: &[u8], b: &[u8]) -> f64 {
        a.iter()
            .zip(b)
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / a.len() as f64
    }

    #[test]
    fn ffmpeg_runs_the_blur_of_every_layout_and_only_the_gameplay_is_blurred_only_in_the_range_while_the_camera_stays_as_it_was(
    ) {
        let Ok(ffmpeg) = crate::intake::media::tool("ffmpeg") else {
            return;
        };
        let Ok(encoders) = super::super::encode::encoders() else {
            return;
        };
        if !encoders.x264 {
            return;
        }
        let folder = std::env::temp_dir().join(format!("clipkit-blur-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let source = folder.join("section.mp4");
        // Four seconds of busy picture, from 9 s of the stream.
        let made = std::process::Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=1920x1080:rate=25:duration=4",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "5",
            ])
            .arg(&source)
            .status()
            .unwrap();
        assert!(made.success());
        let mut picture = picture();
        picture.file = source;
        // Each layout, once with the blur and once without: the gameplay's pixels differ at 0.4 s (in the range, 0.2 to 0.6 s of the clip) and not at 0.9 s; where the
        // camera is (the staged layouts put it at other places) it does not differ at all.
        let layouts = [
            (
                FACECAM_ABOVE_GAMEPLAY,
                (1000, 400, 40, 1000),
                (1000, 400, 40, 320),
            ),
            (
                GAME_BOX_WITH_CAMERA,
                (1000, 400, 40, 700),
                (600, 300, 40, 1300),
            ),
            (
                GAME_WITH_WINDOW,
                (1000, 400, 40, 700),
                (200, 200, 100, 1400),
            ),
            (GAME_ONLY, (1000, 400, 40, 700), (0, 0, 0, 0)),
        ];
        for (layout, game, camera) in layouts {
            let clip = gaming_with_mature(layout);
            let mut off = clip.clone();
            off.blur_mature = Some(false);
            let render = |clip: &ClipFile, name: &str| {
                let out = folder.join(format!("{layout}-{name}.mp4"));
                let mut job = wanted(clip, &picture, Mode::Final);
                job.sound = None;
                job.out = &out;
                let plan = build(&job, &settings()).unwrap();
                super::super::encode::run_plan(
                    &plan,
                    &super::super::Cancel::default(),
                    &mut |_| {},
                )
                .unwrap_or_else(|error| panic!("{layout}: {error:#}\n{}", plan.args.join(" ")));
                out
            };
            let (blurred, sharp) = (render(&clip, "on"), render(&off, "off"));
            let moved = apart(&gray(&blurred, 0.4, game), &gray(&sharp, 0.4, game));
            let still = apart(&gray(&blurred, 0.9, game), &gray(&sharp, 0.9, game));
            assert!(
                moved > 8.0,
                "{layout}: the gameplay is blurred in the range ({moved})"
            );
            assert!(still < 3.0, "{layout}: and as it was outside it ({still})");
            if camera.0 > 0 {
                let kept = apart(&gray(&blurred, 0.4, camera), &gray(&sharp, 0.4, camera));
                assert!(kept < 3.0, "{layout}: the camera is not blurred ({kept})");
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
}
