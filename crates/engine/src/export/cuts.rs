//! What the picture does at its cuts, as ffmpeg filters: a quick dissolve, a quick slide, a dip to black (`clips::Cuts`; the light leak is drawn with
//! the captions). The numbers are measured from the founder's reels at 30 frames a second:
//!
//! * the dissolve (nathanazareth, DRedcmSDA_7 at 6.33 s): three blended frames between the old picture and the new one, a quarter, a half and three
//!   quarters of the new: 133 ms, in a straight line;
//! * the slide (prime.thinkers, De9oG8eyFba at 13.37 s): the new picture comes up from below over the old one, which stays where it is; about two
//!   thirds of the way on its first frame, nearly there on the second, home on the third: 100 ms, fast and slowing;
//! * the dip (novxy.hq, DYUehyePQHf at 4.82 s): one black frame of a thirtieth of a second, over everything.
//!
//! A cut is where the source really jumps or the shot changes: a stretch of the video was cut out, the layout changes, the crop moves to someone else. A
//! zoom toward the face is the same shot a little closer, and is no cut here (the light leak, which has its own list, flares at one). The moves
//! are on the picture only (the captions are laid over it afterwards), except the dip, which is over the captions too. Nothing here touches the sound or
//! the length of the clip: the frames are the ones a hard cut shows, drawn differently for a few frames after the cut. A clip with no choice, or with the
//! light leak, gets no filter from here.

use super::plan::Stretch;
use crate::clips::{ClipFile, Cuts};

/// How long the dissolve and the slide take, and how long the dip is black, in seconds.
pub const DISSOLVE_SECONDS: f64 = 0.133;
pub const SLIDE_SECONDS: f64 = 0.1;
pub const DIP_SECONDS: f64 = 1.0 / 30.0;
/// A cut this close to either end of the clip, or to the cut before it, is left hard.
const EDGE_SECONDS: f64 = 0.4;
/// How far the crop must move across the picture between two parts for it to be a cut (a share of the crop's width).
const JUMP: f64 = 0.2;

/// The steps a move takes at `fps`: the frame after the last step shows the new picture alone (so a move of `n` steps draws `n - 1` frames). 0 for a
/// move that has no steps (the dip, and the light leak, which is drawn elsewhere). It is also how many frames before a cut, and after it, the move needs in
/// the same job: a piece of a draft that starts or ends nearer a cut than this cannot draw it.
pub fn reach(kind: Cuts, fps: f64) -> i64 {
    let seconds = match kind {
        Cuts::Dissolve => DISSOLVE_SECONDS,
        Cuts::Slide => SLIDE_SECONDS,
        Cuts::Dip | Cuts::Leak => return 0,
    };
    ((seconds * fps).round() as i64).max(2)
}

/// How many frames a dip is black for at `fps`.
fn dip_frames(fps: f64) -> i64 {
    ((DIP_SECONDS * fps).round() as i64).max(1)
}

/// The cuts of the clip, in order: for each, the number of the first frame after it, counting the frames of the finished clip from 0.
pub fn frames_of(clip: &ClipFile, all: &[Stretch], fps: f64) -> Vec<i64> {
    let total: i64 = all.iter().map(|stretch| stretch.frames).sum();
    let edge = (EDGE_SECONDS * fps).round() as i64;
    let mut found: Vec<i64> = Vec::new();
    let mut at = 0;
    for pair in all.windows(2) {
        let (before, after) = (&pair[0], &pair[1]);
        at += before.frames;
        let jumped = after.first != before.first + before.frames;
        let (from, to) = (clip.parts.get(before.part), clip.parts.get(after.part));
        let moved = match (from, to) {
            (Some(from), Some(to)) if before.part != after.part => {
                from.layout != to.layout
                    || matches!((from.crop.get("picture"), to.crop.get("picture")), (Some(a), Some(b)) if f64::from(a.x.abs_diff(b.x)) >= JUMP * f64::from(b.width))
            }
            _ => false,
        };
        let far = found.last().is_none_or(|last| at - last >= edge);
        if (jumped || moved) && at >= edge && at <= total - edge && far {
            found.push(at);
        }
    }
    found
}

/// The cuts of `cuts` that a job for the frames `from..from + frames` of the clip can draw, on the job's own clock.
fn inside(kind: Cuts, cuts: &[i64], from: i64, frames: i64, fps: f64) -> Vec<i64> {
    let reach = reach(kind, fps);
    cuts.iter()
        .map(|at| at - from)
        .filter(|at| *at >= reach && *at + reach.max(1) <= frames)
        .collect()
}

/// 1 on the frames `at ..= at + last` of one cut and 0 elsewhere, as an ffmpeg expression in `t`: from half a frame before the first to half a frame after
/// the last. (The time is used and not the frame's number, which the filters do not all count from the same frame.)
fn on(at: i64, last: i64, fps: f64) -> String {
    format!(
        "between(t,{:.5},{:.5})",
        (at as f64 - 0.5) / fps,
        ((at + last) as f64 + 0.5) / fps
    )
}

/// The same for every cut, added up.
fn during(cuts: &[i64], last: i64, fps: f64) -> String {
    cuts.iter()
        .map(|at| on(*at, last, fps))
        .collect::<Vec<_>>()
        .join("+")
}

/// What a job is drawn on.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub fps: f64,
    /// The size of the frame, and the picture's rectangle on it `(x, y, width, height)`: the slide stays inside it.
    pub size: (u32, u32),
    pub area: (u32, u32, u32, u32),
    /// The job is for the frames `from..from + frames` of the finished clip.
    pub from: i64,
    pub frames: i64,
}

/// The graph lines that draw the dissolve or the slide on `[input]` as `[output]`, before the captions go over it; `None` when there is nothing to draw
/// (a hard cut, a move drawn elsewhere, no cut in these frames). The lines in between are named `cut` and a letter.
pub fn picture(
    kind: Cuts,
    cuts: &[i64],
    frame: Frame,
    input: &str,
    output: &str,
) -> Option<Vec<String>> {
    let steps = reach(kind, frame.fps);
    let cuts = inside(kind, cuts, frame.from, frame.frames, frame.fps);
    if cuts.is_empty() {
        return None;
    }
    let drawn = steps - 1;
    match kind {
        // The mean of the last `steps` frames is the old picture and the new one blended, a step more of the new at each frame after the cut. It is laid over
        // the picture for those frames only.
        Cuts::Dissolve => Some(vec![
            format!("[{input}]split[cuta][cutb]"),
            format!("[cutb]tmix=frames={steps}[cutm]"),
            format!(
                "[cuta][cutm]overlay=enable='{}':format=yuv420,format=yuv420p[{output}]",
                during(&cuts, drawn - 1, frame.fps)
            ),
        ]),
        // A copy of the picture that runs as many frames late as the slide draws is still the old picture while the new one slides. The picture is laid over
        // that copy, lower by what is left of the way; after the slide it covers it.
        Cuts::Slide => {
            let (x, y, w, h) = frame.area;
            let whole = (w, h) == frame.size;
            // What is left of the way at the frame `j` after the cut: (1 - (j + 1) / steps) cubed of the height.
            let left: String = cuts
                .iter()
                .map(|at| {
                    format!(
                        "{}*pow(1-(t*{:.5}-{at}+1)/{steps},3)",
                        on(*at, drawn - 1, frame.fps),
                        frame.fps
                    )
                })
                .collect::<Vec<_>>()
                .join("+");
            let down = format!(
                "overlay=x=0:y='2*round({h}*({left})/2)':eval=frame:shortest=1:format=yuv420"
            );
            let mut graph = vec![
                format!(
                    "[{input}]split={}[cuta][cutb]{}",
                    if whole { 2 } else { 3 },
                    if whole { "" } else { "[cutc]" }
                ),
                format!("[cutb]tpad=start={drawn}:start_mode=clone[cutz]"),
            ];
            if whole {
                graph.push(format!("[cutz][cuta]{down},format=yuv420p[{output}]"));
            } else {
                graph.push(format!("[cutz]crop={w}:{h}:{x}:{y}[cuto]"));
                graph.push(format!("[cutc]crop={w}:{h}:{x}:{y}[cutn]"));
                graph.push(format!("[cuto][cutn]{down}[cutp]"));
                // The window is laid back on the frame only while it slides: every other frame passes as it is.
                graph.push(format!("[cuta][cutp]overlay=x={x}:y={y}:enable='{}':format=yuv420,format=yuv420p[{output}]", during(&cuts, drawn - 1, frame.fps)));
            }
            Some(graph)
        }
        Cuts::Dip | Cuts::Leak => None,
    }
}

/// The filter that makes the frame black at each cut, for the end of the chain that lays the captions on; `None` when the clip has no dip in these frames.
pub fn over_all(kind: Cuts, cuts: &[i64], frame: Frame) -> Option<String> {
    if kind != Cuts::Dip {
        return None;
    }
    let cuts = inside(kind, cuts, frame.from, frame.frames, frame.fps);
    (!cuts.is_empty()).then(|| {
        format!(
            "drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='{}'",
            during(&cuts, dip_frames(frame.fps) - 1, frame.fps)
        )
    })
}

/// How far the slide has left to go on the frame `after` the cut (0 for its first frame), as a share of the height: the filter's expression worked out in
/// Rust, for the tests here to hold the filter to. The window's copy (`cutMoveAt` in `apps/desktop/src/lib/studioFrame.ts`) has the same numbers in a test
/// of its own; where the cuts are is what the guard file ties the window to (`cutTimes` against `frames_of`).
#[cfg(test)]
pub fn slide_left(after: i64, fps: f64) -> f64 {
    let steps = reach(Cuts::Slide, fps);
    if after < 0 || after >= steps - 1 {
        return 0.0;
    }
    (1.0 - (after + 1) as f64 / steps as f64).powi(3)
}

/// Where the cuts of `clip` are, in seconds of the finished clip, for a picture of `fps` (a fraction) that starts with the video: `frames_of` on the clip's own
/// stretches, for the file the studio's window is checked against.
#[cfg(test)]
pub(crate) fn seconds_of(clip: &ClipFile, fps: (u32, u32)) -> Vec<f64> {
    use super::source::{frame_spans, Colour, Picture};
    let picture = Picture {
        file: "p.mp4".into(),
        source_start: 0.0,
        width: clip.video.width,
        height: clip.video.height,
        fps,
        first_frame_at: 0.0,
        colour: Colour::standard(),
    };
    let rate = picture.fps_value();
    let all = super::plan::stretches(clip, &frame_spans(clip, &picture), rate);
    frames_of(clip, &all, rate)
        .into_iter()
        .map(|frame| frame as f64 / rate)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::{Part, Rect};

    fn stretch(first: i64, frames: i64, part: usize, zoom: f64) -> Stretch {
        Stretch {
            first,
            frames,
            part,
            zoom,
        }
    }

    fn clip_with(parts: Vec<Part>) -> ClipFile {
        let mut clip = crate::clips::tests::made();
        clip.parts = parts;
        clip
    }

    fn part(start: f64, layout: &str, x: u32) -> Part {
        let mut part = crate::clips::tests::made().parts[0].clone();
        (part.start, part.layout) = (start, layout.into());
        part.crop.insert(
            "picture".into(),
            Rect {
                x,
                y: 0,
                width: 600,
                height: 1080,
            },
        );
        part
    }

    const FRAME: Frame = Frame {
        fps: 30.0,
        size: (720, 1280),
        area: (0, 0, 720, 1280),
        from: 0,
        frames: 900,
    };

    #[test]
    fn a_cut_is_a_stretch_cut_out_another_layout_or_a_crop_that_moved_far_and_a_zoom_punch_is_none()
    {
        let clip = clip_with(vec![
            part(0.0, "speaker_focus", 100),
            part(4.0, "speaker_focus", 130),
            part(8.0, "speaker_focus", 700),
            part(12.0, "full_frame_on_blur", 700),
        ]);
        let all = [
            stretch(0, 120, 0, 1.0),
            // The crop moved by 30 of 600: the same person, not a cut.
            stretch(120, 120, 1, 1.0),
            // Moved to someone else.
            stretch(240, 120, 2, 1.0),
            // Another layout.
            stretch(360, 90, 3, 1.0),
            // A zoom toward the face: the same shot, no cut.
            stretch(450, 90, 3, 1.12),
            // A stretch of the video cut out.
            stretch(900, 120, 3, 1.12),
        ];
        assert_eq!(frames_of(&clip, &all, 30.0), [240, 360, 540]);
        // A cut right at the start or the end, or right after another, stays hard.
        let close = [
            stretch(0, 6, 0, 1.0),
            stretch(100, 100, 0, 1.0),
            stretch(300, 8, 0, 1.0),
            stretch(400, 100, 0, 1.0),
            stretch(600, 5, 0, 1.0),
        ];
        assert_eq!(frames_of(&clip, &close, 30.0), [106]);
        assert!(frames_of(&clip, &all[..1], 30.0).is_empty());
    }

    #[test]
    fn the_dissolve_is_three_blended_frames_at_30_a_second_and_the_slide_two_moving_ones() {
        let graph = picture(Cuts::Dissolve, &[240, 450], FRAME, "in", "out")
            .unwrap()
            .join(";");
        assert_eq!(graph, "[in]split[cuta][cutb];[cutb]tmix=frames=4[cutm];[cuta][cutm]overlay=enable='between(t,7.98333,8.08333)+between(t,14.98333,15.08333)':format=yuv420,format=yuv420p[out]");
        let graph = picture(Cuts::Slide, &[240], FRAME, "in", "out")
            .unwrap()
            .join(";");
        assert!(
            graph.contains("[cutb]tpad=start=2:start_mode=clone[cutz]"),
            "{graph}"
        );
        assert!(
            graph.contains("between(t,7.98333,8.05000)*pow(1-(t*30.00000-240+1)/3,3)"),
            "{graph}"
        );
        assert!(
            !graph.contains("crop="),
            "the whole frame slides when the picture fills it: {graph}"
        );
        // A picture in a window slides inside its window.
        let window = picture(
            Cuts::Slide,
            &[240],
            Frame {
                area: (0, 300, 720, 600),
                ..FRAME
            },
            "in",
            "out",
        )
        .unwrap()
        .join(";");
        assert!(
            window.contains("crop=720:600:0:300")
                && window.contains("overlay=x=0:y=300:enable='between(t,7.98333,8.05000)':"),
            "{window}"
        );
        // About two thirds of the way on the first frame and nearly there on the second, as the reel has it.
        assert!(
            (slide_left(0, 30.0) - 0.296).abs() < 0.001
                && (slide_left(1, 30.0) - 0.037).abs() < 0.001
                && slide_left(2, 30.0) == 0.0
        );
        // Hard cuts, the light leak and the dip draw nothing on the picture; the dip is one black frame over everything, two at 60 frames a second.
        assert!(
            picture(Cuts::Leak, &[240], FRAME, "in", "out").is_none()
                && picture(Cuts::Dip, &[240], FRAME, "in", "out").is_none()
        );
        assert!(picture(Cuts::Dissolve, &[], FRAME, "in", "out").is_none());
        assert_eq!(over_all(Cuts::Dip, &[240, 450], FRAME).unwrap(), "drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='between(t,7.98333,8.01667)+between(t,14.98333,15.01667)'");
        assert!(over_all(Cuts::Dip, &[240], Frame { fps: 60.0, ..FRAME })
            .unwrap()
            .contains("between(t,3.99167,4.02500)"));
        assert!(over_all(Cuts::Dissolve, &[240], FRAME).is_none());
    }

    #[test]
    fn a_piece_of_a_draft_draws_the_cuts_it_holds_on_its_own_clock() {
        // Frames 200..500 of the clip: the cut at 240 is 40 frames in, the one at 500 is not in it, and one 2 frames in has no frame before it to blend.
        let piece = Frame {
            from: 200,
            frames: 300,
            ..FRAME
        };
        let graph = picture(Cuts::Dissolve, &[202, 240, 500], piece, "in", "out")
            .unwrap()
            .join(";");
        assert!(
            graph.contains("enable='between(t,1.31667,1.41667)'"),
            "{graph}"
        );
        assert_eq!(over_all(Cuts::Dip, &[200, 240, 500], piece).unwrap(), "drawbox=x=0:y=0:w=iw:h=ih:color=black:t=fill:enable='between(t,-0.01667,0.01667)+between(t,1.31667,1.35000)'");
        assert_eq!(
            (
                reach(Cuts::Dissolve, 30.0),
                reach(Cuts::Slide, 30.0),
                reach(Cuts::Dip, 30.0),
                reach(Cuts::Leak, 30.0)
            ),
            (4, 3, 0, 0)
        );
    }

    /// The mean brightness of each frame of `graph` (from `[raw]` to `[out]`) run on a picture that is black for a second and then white, and of the top and
    /// the bottom quarter of each. `None` when this Mac has no ffmpeg.
    fn seen(graph: &[String]) -> Option<Vec<(f64, f64, f64)>> {
        let ffmpeg = crate::intake::media::tool("ffmpeg").ok()?;
        let source = "color=c=black:s=64x128:r=30:d=1,format=yuv420p[k];color=c=white:s=64x128:r=30:d=1,format=yuv420p[w];[k][w]concat=n=2:v=1:a=0,fps=30[raw]";
        let out = std::process::Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-filter_complex",
                &format!("{source};{}", graph.join(";")),
            ])
            .args(["-map", "[out]", "-pix_fmt", "gray", "-f", "rawvideo", "-"])
            .output()
            .ok()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mean = |pixels: &[u8]| {
            pixels.iter().map(|value| f64::from(*value)).sum::<f64>() / pixels.len() as f64 / 255.0
        };
        Some(
            out.stdout
                .chunks(64 * 128)
                .map(|frame| {
                    (
                        mean(frame),
                        mean(&frame[..64 * 32]),
                        mean(&frame[64 * 96..]),
                    )
                })
                .collect(),
        )
    }

    #[test]
    fn the_filters_really_blend_slide_and_dip_at_the_cut_and_leave_every_other_frame_and_the_length_alone(
    ) {
        let frame = Frame {
            size: (64, 128),
            area: (0, 0, 64, 128),
            frames: 60,
            ..FRAME
        };
        let near = |a: f64, b: f64| (a - b).abs() < 0.03;
        let Some(dissolved) = seen(&picture(Cuts::Dissolve, &[30], frame, "raw", "out").unwrap())
        else {
            return;
        };
        assert_eq!(dissolved.len(), 60);
        let levels: Vec<f64> = dissolved[28..34].iter().map(|frame| frame.0).collect();
        assert!(
            near(levels[0], 0.0)
                && near(levels[1], 0.0)
                && near(levels[2], 0.25)
                && near(levels[3], 0.5)
                && near(levels[4], 0.75)
                && near(levels[5], 1.0),
            "{levels:?}"
        );
        // The slide: the new (white) picture is at the bottom first, and the top is still the old one.
        let slid = seen(&picture(Cuts::Slide, &[30], frame, "raw", "out").unwrap()).unwrap();
        assert_eq!(slid.len(), 60);
        assert!(
            near(slid[29].0, 0.0)
                && near(slid[30].0, 1.0 - slide_left(0, 30.0))
                && near(slid[31].0, 1.0 - slide_left(1, 30.0))
                && near(slid[32].0, 1.0),
            "{:?}",
            &slid[28..34]
        );
        assert!(
            near(slid[30].1, 0.0) && near(slid[30].2, 1.0),
            "{:?}",
            slid[30]
        );
        assert!(
            slid[..29].iter().all(|frame| near(frame.0, 0.0))
                && slid[33..].iter().all(|frame| near(frame.0, 1.0))
        );
        // Inside a window, only the window's rows move.
        let window = Frame {
            area: (0, 32, 64, 64),
            ..frame
        };
        let inside = seen(&picture(Cuts::Slide, &[30], window, "raw", "out").unwrap()).unwrap();
        assert!(
            near(inside[30].1, 1.0)
                && near(inside[30].2, 1.0)
                && inside[30].0 < 0.95
                && near(inside[32].0, 1.0),
            "{:?}",
            &inside[29..33]
        );
        // The dip: one black frame, and the frames round it as they were.
        let dip = over_all(Cuts::Dip, &[45], frame).unwrap();
        let dipped = seen(&[format!("[raw]{dip}[out]")]).unwrap();
        assert!(
            near(dipped[44].0, 1.0)
                && near(dipped[45].0, 0.0)
                && near(dipped[46].0, 1.0)
                && dipped.len() == 60,
            "{:?}",
            &dipped[43..48]
        );
    }
}
