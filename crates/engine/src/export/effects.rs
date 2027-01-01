//! Effects at render time: the clip's effects as ffmpeg filters on the one pass that makes the video.
//!
//! The effects are on the source video's clock in the clip file; here they are moved onto the finished video's clock
//! ([`Clock`]), so that a cut in the middle of a zoom is a zoom that carries on across it. Each one becomes a filter that
//! works only while it is on (ffmpeg's `enable`), so a clip with none pays nothing and a clip with a few pays for the
//! frames they cover and no more:
//!
//! * zoom, push-in, shake and whip are `perspective`, which moves the four corners of the picture it takes to the four
//!   corners of the frame, with the sub-pixel accuracy a slow push-in needs (a crop that rounds to whole pixels shivers).
//!   A zoom holds the face still and grows everything else away from it; a shake and a whip stay inside the picture
//!   by being zoomed in as far as they move it. A whip adds horizontal blur (`gblur`) in a few steps of strength;
//! * a flash is `eq`, which pulls every pixel toward white;
//! * a colour look is a chain of colour filters from the export settings;
//! * the progress bar is a thin picture slid across the bottom of everything, captions included.
//!
//! Captions and stickers are not here: they are pictures drawn by the captions library, which reads the same effects.

use super::bound::end_frames;
use std::fmt::Write;

use super::plan::{part_at, placement};
use super::settings::Effects;
use super::size::Size;
use super::source::FrameSpan;
use anyhow::Result;

use super::looks;
use crate::clips::{first_run, ClipFile, Effect, EffectKind, Shape, Span, Timeline};

/// The finished video's clock against the source video's: the kept parts as frames, laid end to end.
pub struct Clock {
    /// For each part: where it starts in the source, how long it is, and where it starts in the finished video (seconds).
    parts: Vec<(f64, f64, f64)>,
    pub seconds: f64,
}

impl Clock {
    pub fn new(spans: &[FrameSpan], fps: f64) -> Self {
        let mut at = 0.0;
        let parts = spans
            .iter()
            .map(|span| {
                let part = (span.from, span.count as f64 / fps, at);
                at += part.1;
                part
            })
            .collect();
        Self { parts, seconds: at }
    }

    /// Seconds into the finished video for a moment of the source video. A moment that was cut out is where the cut closes.
    pub fn at(&self, source: f64) -> f64 {
        for (from, length, start) in &self.parts {
            if source < from + length {
                return start + (source - from).max(0.0);
            }
        }
        self.seconds
    }

    /// Where the stretch `start` to `end` of the source video is in the finished video. In a clip whose parts play in the video's order that is from
    /// where its start plays to where its end does; in one that was put in another order, the first unbroken run of it (`clips::first_run`).
    pub fn span(&self, start: f64, end: f64) -> (f64, f64) {
        if self.parts.windows(2).all(|pair| pair[0].0 < pair[1].0) {
            return (self.at(start), self.at(end));
        }
        let parts: Vec<Span> = self.parts.iter().map(|&(from, length, _)| Span { start: from, end: from + length }).collect();
        first_run(&parts, start, end).map_or((self.seconds, self.seconds), |run| (run.from, run.to))
    }
}

/// What the effects add to the plan.
#[derive(Debug, Default, PartialEq)]
pub struct Built {
    /// Filters to put on the video after the parts are joined, in order, as one chain with commas between them.
    pub chain: String,
    /// The progress bar, drawn over the captions.
    pub bar: Option<Bar>,
}

/// The pieces of the graph that draw the progress bar over a video: `track` is a filter on that video, `source` makes the
/// bar's own picture as `[bar]`, and `overlay` is the filter that lays `[bar]` on the video.
#[derive(Debug, PartialEq)]
pub struct Bar {
    pub track: String,
    pub source: String,
    pub overlay: String,
}

/// Where the effects are drawn: the frame, and how fast it runs.
#[derive(Clone, Copy)]
pub struct Frame {
    pub size: Size,
    pub shape: Shape,
    pub fps: f64,
}

impl Frame {
    fn width(self) -> f64 {
        f64::from(self.size.width())
    }

    fn height(self) -> f64 {
        f64::from(self.size.frame_height(self.shape))
    }

    /// The frame's width against the 1080 the settings' pixels are for.
    fn scale(self) -> f64 {
        self.size.scale()
    }

    /// The time of the frame being drawn, in seconds, as `perspective` knows it (it has no `t`, only the frame's number).
    fn time(self) -> String {
        format!("(on/{:.6})", self.fps)
    }
}

/// A stretch of the finished video that is made on its own (a piece of a draft), for its effects: they are drawn on its clock,
/// which starts at 0 where the stretch starts, and only those that reach it are drawn at all.
#[derive(Clone, Copy)]
pub struct Window {
    /// Where the stretch starts on the clip's own clock, in seconds: before 0 for a stretch of the lead, which is shown before the clip starts.
    pub shift: f64,
    pub seconds: f64,
}

/// Whether an effect of this kind that is on for the whole clip is on for the lead too, when the clip opens with its best moment: the colour look and the
/// progress bar are the video's, and so run from its first frame. The others (a zoom, a shake, a flash) happen once, in the clip, and are not shown again.
fn covers_lead(kind: EffectKind) -> bool {
    matches!(kind, EffectKind::Look | EffectKind::ProgressBar)
}

/// How long after its end an effect can still change the picture, in seconds: a push-in lets go; the others stop at their end.
fn after(kind: EffectKind, fx: &Effects, fps: f64) -> f64 {
    let release = if kind == EffectKind::PushIn {
        fx.push_in.release
    } else {
        0.0
    };
    release + 1.0 / fps
}

/// An effect on the finished video's clock (the window's, when there is one).
struct Placed<'a> {
    effect: &'a Effect,
    start: f64,
    end: f64,
    /// It is on for the whole clip, so it needs no `enable`.
    whole_clip: bool,
}

impl Placed<'_> {
    fn seconds(&self) -> f64 {
        self.end - self.start
    }

    /// ffmpeg's `enable`, from `before` seconds before it to `after` seconds after.
    fn enable(&self, before: f64, after: f64) -> String {
        format!(
            "enable='between(t,{:.4},{:.4})'",
            self.start - before,
            self.end + after
        )
    }
}

fn smooth(x: &str) -> String {
    format!("(clip({x},0,1)*clip({x},0,1)*(3-2*clip({x},0,1)))")
}

/// The four options of `perspective` that make its corners the given points of the picture: top left, top right, bottom
/// left, bottom right, each as the two expressions of its x and y. `prelude` is run first in each, to store what they share.
fn perspective(prelude: &str, corners: [(String, String); 4], enable: &str) -> String {
    let mut out = String::from("perspective=");
    for (index, (x, y)) in corners.iter().enumerate() {
        let _ = write!(out, "x{index}='{prelude};{x}':y{index}='{prelude};{y}':");
    }
    out.push_str("eval=frame:interpolation=cubic:sense=source:");
    out.push_str(enable);
    out
}

/// A piece of `width` x `height` going from `from` times its size to `to` times over its first `frames` frames, the point
/// `(px, py)` of it staying put.
pub(super) fn ease_zoom((width, height): (u32, u32), (px, py): (f64, f64), (from, to): (f64, f64), frames: i64) -> String {
    let (w, h) = (width, height);
    let prelude = format!("st(0,1-1/({from:.5}+({to:.5}-{from:.5})*{}))", smooth(&format!("(on/{})", frames.max(1))));
    perspective(
        &prelude,
        [
            (format!("{px:.2}*ld(0)"), format!("{py:.2}*ld(0)")),
            (format!("{w}-({w}-{px:.2})*ld(0)"), format!("{py:.2}*ld(0)")),
            (format!("{px:.2}*ld(0)"), format!("{h}-({h}-{py:.2})*ld(0)")),
            (format!("{w}-({w}-{px:.2})*ld(0)"), format!("{h}-({h}-{py:.2})*ld(0)")),
        ],
        "enable=1",
    )
}

/// The point of the frame (in its pixels) the picture zooms toward for a moment of the source: the speaker's face when the
/// layout has one on show, else the middle of the picture.
pub fn focus(clip: &ClipFile, at: f64, size: Size) -> (f64, f64) {
    let middle = (
        f64::from(size.width()) / 2.0,
        f64::from(size.frame_height(clip.shape())) / 2.0,
    );
    let Some(part) = clip.parts.get(part_at(&clip.parts, at)) else {
        return middle;
    };
    let (piece, face) = match part.layout.as_str() {
        "facecam_above_gameplay" | "gameplay_above_facecam" | "game_with_inset" => ("face", None),
        "game_with_window" => ("window", None),
        "game_box_with_camera" => ("inset", None),
        _ => ("picture", part.crop.get("focus")),
    };
    let Ok((x, y, w, h)) = placement(clip, &part.layout, piece, size) else {
        return middle;
    };
    let (x, y, w, h) = (f64::from(x), f64::from(y), f64::from(w), f64::from(h));
    let (Some(crop), Some(face)) = (part.crop.get(piece), face) else {
        return (x + w / 2.0, y + h / 2.0);
    };
    let inside = |at: f64, from: u32, length: u32| {
        ((at - f64::from(from)) / f64::from(length)).clamp(0.0, 1.0)
    };
    (
        x + w * inside(
            f64::from(face.x) + f64::from(face.width) / 2.0,
            crop.x,
            crop.width,
        ),
        y + h * inside(
            f64::from(face.y) + f64::from(face.height) / 2.0,
            crop.y,
            crop.height,
        ),
    )
}

/// A zoom or a push-in: the picture grows toward `(px, py)` by `peak` and comes back. `env` is how far it has got, from 0 to 1.
fn zoom(
    placed: &Placed,
    frame: Frame,
    (px, py): (f64, f64),
    peak: f64,
    env: &str,
    tail: f64,
) -> String {
    let (w, h) = (frame.width(), frame.height());
    // The zoom as it is at this frame; the corners are where the picture's own corners go: a point at (px, py) stays.
    let prelude = format!("st(0,1-1/(1+{peak:.5}*{env}))");
    perspective(
        &prelude,
        [
            (format!("{px:.2}*ld(0)"), format!("{py:.2}*ld(0)")),
            (format!("{w}-({w}-{px:.2})*ld(0)"), format!("{py:.2}*ld(0)")),
            (format!("{px:.2}*ld(0)"), format!("{h}-({h}-{py:.2})*ld(0)")),
            (
                format!("{w}-({w}-{px:.2})*ld(0)"),
                format!("{h}-({h}-{py:.2})*ld(0)"),
            ),
        ],
        &placed.enable(0.0, tail),
    )
}

fn punch(placed: &Placed, frame: Frame, fx: &Effects, at: (f64, f64)) -> String {
    let (d, strength) = (placed.seconds(), placed.effect.strength);
    let tt = format!("({}-{:.5})", frame.time(), placed.start);
    let ein = fx.zoom.ease_in.min(d * 0.4);
    let eout = fx.zoom.ease_out.min(d * 0.5);
    // Slams in (fast at first, slowing), holds, and eases out.
    let env = format!(
        "((1-pow(1-clip({tt}/{ein:.5},0,1),3))*(1-{}))",
        smooth(&format!("(({tt}-{:.5})/{eout:.5})", d - eout))
    );
    zoom(placed, frame, at, fx.zoom.peak * strength, &env, 0.0)
}

fn push_in(placed: &Placed, frame: Frame, fx: &Effects, at: (f64, f64)) -> String {
    let (d, strength) = (placed.seconds(), placed.effect.strength);
    let release = fx.push_in.release;
    let tt = format!("({}-{:.5})", frame.time(), placed.start);
    // Creeps in over the stretch, as slowly at the start as at the end of it, then lets go quickly.
    let env = format!(
        "({}*(1-{}))",
        smooth(&format!("({tt}/{d:.5})")),
        smooth(&format!("(({tt}-{d:.5})/{release:.5})"))
    );
    zoom(placed, frame, at, fx.push_in.peak * strength, &env, release)
}

fn shake(placed: &Placed, frame: Frame, fx: &Effects) -> String {
    let (w, h) = (frame.width(), frame.height());
    let (d, strength) = (placed.seconds(), placed.effect.strength);
    let amplitude = fx.shake.pixels * strength * frame.scale();
    let turn = (fx.shake.degrees * strength).to_radians();
    let (t, tt) = (
        frame.time(),
        format!("({}-{:.5})", frame.time(), placed.start),
    );
    // Shaken hardest at once, then dying away. Two sines for each way make a motion that does not repeat in a beat.
    let env = format!("pow(clip(1-{tt}/{d:.5},0,1),{:.3})", fx.shake.decay);
    let wobble = |a: f64, b: f64, phase: f64| {
        format!(
            "(0.6*sin(2*PI*{a}*{t}+{phase:.2})+0.4*sin(2*PI*{b}*{t}+{:.2}))",
            phase * 2.7
        )
    };
    // 0: how far across, 1: how far down, 2: how far turned (radians), 3 and 4: half the width and height of what is shown,
    // which is zoomed in as far as the shake moves the picture, so that no edge ever shows.
    let prelude = format!(
        "st(5,{env});st(0,{amplitude:.4}*ld(5)*{});st(1,{:.4}*ld(5)*{});st(2,{turn:.6}*ld(5)*sin(2*PI*5.3*{t}+0.9));st(6,1+2*({:.4}*ld(5))/{w});st(3,{}/2/ld(6));st(4,{}/2/ld(6))",
        wobble(6.1, 10.3, 1.3),
        amplitude * 1.15,
        wobble(7.7, 11.3, 0.4),
        amplitude * 1.3 + turn * h / 2.0,
        w,
        h
    );
    let (cx, cy) = (format!("({}/2+ld(0))", w), format!("({}/2+ld(1))", h));
    let corner = |sx: i32, sy: i32| {
        let (sx, sy) = (f64::from(sx), f64::from(sy));
        (
            format!("{cx}+{sx}*ld(3)*cos(ld(2))-({sy})*ld(4)*sin(ld(2))"),
            format!("{cy}+{sx}*ld(3)*sin(ld(2))+({sy})*ld(4)*cos(ld(2))"),
        )
    };
    perspective(
        &prelude,
        [corner(-1, -1), corner(1, -1), corner(-1, 1), corner(1, 1)],
        &placed.enable(0.0, 0.0),
    )
}

/// The whip: how far into its sweep (0 at the ends, 1 in the middle, where the picture is gone) a frame of the clip is.
fn whip_speed(placed: &Placed, time: f64) -> f64 {
    let x = (time - placed.start) / (placed.seconds() / 2.0);
    (1.0 - (x - 1.0).abs()).clamp(0.0, 1.0).powi(2)
}

fn whip(placed: &Placed, frame: Frame, fx: &Effects) -> Vec<String> {
    let (w, h) = (frame.width(), frame.height());
    let tt = format!("({}-{:.5})", frame.time(), placed.start);
    let half = placed.seconds() / 2.0;
    let zoom = fx.whip.zoom_base + fx.whip.zoom_range * placed.effect.strength;
    // The picture grows as it goes, and its window slides sideways over the room that growth made: out one side up to the middle
    // of the whip, where it is blurred past recognition, and in from the other side after it.
    let toward = if placed.effect.text("direction") == Some("right") {
        -1.0
    } else {
        1.0
    };
    let prelude = format!(
        "st(0,1+{zoom:.5}*pow(clip(1-abs({tt}/{half:.5}-1),0,1),2));st(1,{w}/2+{toward}*if(lt({tt},{half:.5}),1,-1)*0.92*({w}/2)*(1-1/ld(0)));st(2,{w}/2/ld(0));st(3,{h}/2/ld(0))"
    );
    let mut chain = vec![perspective(
        &prelude,
        [
            ("ld(1)-ld(2)".into(), format!("{h}/2-ld(3)")),
            ("ld(1)+ld(2)".into(), format!("{h}/2-ld(3)")),
            ("ld(1)-ld(2)".into(), format!("{h}/2+ld(3)")),
            ("ld(1)+ld(2)".into(), format!("{h}/2+ld(3)")),
        ],
        &placed.enable(0.0, 0.0),
    )];
    // The blur is in a few steps, chosen for each frame here (gblur's strength cannot change from frame to frame), and each
    // run of frames at one strength is one filter that is on for just those frames.
    let blur_for = |speed: f64| {
        fx.whip
            .blur
            .iter()
            .find(|(below, _)| speed < *below)
            .map_or(0.0, |(_, pixels)| pixels * frame.scale())
    };
    let first = (placed.start * frame.fps - 1e-6).ceil() as i64;
    let last = (placed.end * frame.fps).floor() as i64;
    let mut runs: Vec<(f64, i64, i64)> = Vec::new();
    for n in first..=last {
        let sigma = blur_for(whip_speed(placed, n as f64 / frame.fps));
        match runs.last_mut() {
            Some(run) if run.0 == sigma && run.2 == n - 1 => run.2 = n,
            _ => runs.push((sigma, n, n)),
        }
    }
    for (sigma, from, to) in runs.into_iter().filter(|run| run.0 > 0.0) {
        chain.push(format!(
            "gblur=sigma={sigma:.2}:sigmaV=0:steps=2:enable='between(t,{:.4},{:.4})'",
            (from as f64 - 0.5) / frame.fps,
            (to as f64 + 0.5) / frame.fps
        ));
    }
    chain
}

/// A flash that is a hard cut to white: the frame nearest its start, and as many as it says after it, are white, and then the picture is back.
fn flash_cut(placed: &Placed, frame: Frame) -> String {
    let frames = placed.effect.number("frames").map_or(1.0, f64::round);
    let first = (placed.start * frame.fps).round();
    format!(
        "drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='between(t,{:.4},{:.4})'",
        (first - 0.5) / frame.fps,
        (first + frames - 0.5) / frame.fps
    )
}

fn flash(placed: &Placed, fx: &Effects) -> String {
    let peak = (fx.flash.base + fx.flash.range * placed.effect.strength).min(0.95);
    // Every pixel is pulled toward white by `a`, which is all of it at once and then dies away.
    let a = format!(
        "({peak:.4}*pow(clip(1-(t-{:.5})/{:.5},0,1),2))",
        placed.start,
        placed.seconds()
    );
    format!(
        "eq=brightness='0.5*{a}':contrast='1-{a}':saturation='1-{a}':eval=frame:{}",
        placed.enable(0.0, 0.0)
    )
}

/// The filters of the colour looks, each kept to its stretch by `enable` (none when it is on the whole clip). The looks
/// that are lookup tables are drawn at their effect's strength, inside one turn to RGB and back however many there are
/// (that runs on every frame): one `lut3d` for each different table, on for all of its stretches.
fn colour_looks(placed: &[&Placed], fx: &Effects, matrix: &str) -> Result<Vec<String>> {
    let mut chain = Vec::new();
    let mut tables: Vec<([String; 3], Vec<&Placed>)> = Vec::new();
    for p in placed {
        let Some(name) = p.effect.text("name") else {
            continue;
        };
        if let Some(filters) = looks::filters(name, p.effect.strength, matrix)? {
            match tables.iter_mut().find(|(table, _)| *table == filters) {
                Some((_, on)) => on.push(p),
                None => tables.push((filters, vec![p])),
            }
        } else if let Some(filters) = fx.looks.get(name) {
            chain.extend(top_level_commas(filters).into_iter().map(|filter| {
                if p.whole_clip {
                    filter
                } else {
                    format!("{filter}{}{}", if filter.contains('=') { ":" } else { "=" }, p.enable(0.0, 0.0))
                }
            }));
        }
    }
    if let Some(([to_rgb, _, back], _)) = tables.first() {
        chain.push(to_rgb.clone());
        chain.extend(tables.iter().map(|([_, table, _], on)| {
            if on.iter().any(|p| p.whole_clip) {
                table.clone()
            } else {
                let times: Vec<String> = on.iter().map(|p| format!("between(t,{:.4},{:.4})", p.start, p.end)).collect();
                format!("{table}:enable='{}'", times.join("+"))
            }
        }));
        chain.push(back.clone());
    }
    Ok(chain)
}

/// A filter chain split at the commas that are not inside single quotes.
fn top_level_commas(chain: &str) -> Vec<String> {
    let (mut out, mut quoted, mut current) = (Vec::new(), false, String::new());
    for c in chain.chars() {
        match c {
            '\'' => {
                quoted = !quoted;
                current.push(c);
            }
            ',' if !quoted => out.push(std::mem::take(&mut current)),
            _ => current.push(c),
        }
    }
    out.push(current);
    out.into_iter().filter(|part| !part.is_empty()).collect()
}

fn progress_bar(placed: &Placed, frame: Frame, fx: &Effects, matrix: &str, seconds: f64) -> Bar {
    let (w, h) = (frame.size.width(), frame.size.frame_height(frame.shape));
    let bar = (fx.bar.height * frame.scale() / 2.0).round().max(1.0) as u32 * 2;
    let colour = placed
        .effect
        .text("colour")
        .unwrap_or(&fx.bar.colour)
        .trim_start_matches('#');
    let y = if placed.effect.text("position") == Some("bottom") {
        h - bar
    } else {
        0
    };
    let enable = placed.enable(0.0, 0.0);
    Bar {
        track: format!(
            "drawbox=x=0:y={y}:w={w}:h={bar}:color=white@{:.2}:t=fill:{enable}",
            fx.bar.track
        ),
        source: format!(
            "color=c=0x{colour}:s={w}x{bar}:r={:.6},format=rgb24,scale=out_color_matrix={matrix}:out_range=tv:flags=bicubic,format=yuv420p,{}[bar]",
            frame.fps,
            // As long as the clip (a window of it is shorter), so that it ends with the picture and not before or never.
            end_frames((seconds * frame.fps).ceil() as i64 + 1)
        ),
        overlay: format!(
            "overlay=x='-{w}+{w}*clip((t-{:.5})/{:.5},0,1)':y={y}:eof_action=pass:{enable}",
            placed.start,
            placed.seconds()
        ),
    }
}

/// The filters for the clip's effects. `matrix` is the colour matrix of the picture, for the progress bar's colour. `lead` is how long the video's lead is,
/// in seconds (0 for a clip that starts with itself): the effects stay on the clip's own clock, and the video starts that long before it.
pub fn build(
    clip: &ClipFile,
    clock: &Clock,
    frame: Frame,
    fx: &Effects,
    matrix: &str,
    window: Option<Window>,
    lead: f64,
) -> Result<Built> {
    let timeline = Timeline::new(clip);
    let shift = window.map_or(-lead, |window| window.shift);
    let placed: Vec<Placed> = clip
        .effects
        .iter()
        // One that a cut took too much of is gone, as the effects list says; the others are clamped to what is kept by the clock.
        .filter(|effect| timeline.clip_span(effect.start, effect.end).is_some())
        .map(|effect| {
            let (start, end) = clock.span(effect.start, effect.end);
            let whole_clip = start <= 0.05 && end >= clock.seconds - 0.05;
            let start = if lead > 0.0 && whole_clip && covers_lead(effect.kind) { -lead } else { start };
            Placed {
                effect,
                start: start - shift,
                end: end - shift,
                whole_clip,
            }
        })
        .filter(|placed| placed.seconds() >= 0.5 / frame.fps)
        // In a window, only what reaches it: so that an effect elsewhere in the clip changes nothing about this stretch.
        .filter(|placed| {
            window.is_none_or(|window| {
                placed.end + after(placed.effect.kind, fx, frame.fps) > 0.0
                    && placed.start < window.seconds
            })
        })
        .collect();
    let mut chain: Vec<String> = Vec::new();
    for kind in [
        EffectKind::Zoom,
        EffectKind::PushIn,
        EffectKind::Shake,
        EffectKind::Whip,
    ] {
        for p in placed.iter().filter(|p| p.effect.kind == kind) {
            let at = p.effect.point("focus").map_or_else(
                || focus(clip, p.effect.start, frame.size),
                |(x, y)| (x * frame.width(), y * frame.height()),
            );
            match kind {
                EffectKind::Zoom => chain.push(punch(p, frame, fx, at)),
                EffectKind::PushIn => chain.push(push_in(p, frame, fx, at)),
                EffectKind::Shake => chain.push(shake(p, frame, fx)),
                _ => chain.extend(whip(p, frame, fx)),
            }
        }
    }
    let coloured: Vec<&Placed> = placed.iter().filter(|p| p.effect.kind == EffectKind::Look).collect();
    chain.extend(colour_looks(&coloured, fx, matrix)?);
    for p in placed.iter().filter(|p| p.effect.kind == EffectKind::Flash) {
        chain.push(if p.effect.text("mode") == Some("cut") {
            flash_cut(p, frame)
        } else {
            flash(p, fx)
        });
    }
    Ok(Built {
        chain: chain.join(","),
        bar: placed
            .iter()
            .find(|p| p.effect.kind == EffectKind::ProgressBar)
            .map(|p| progress_bar(p, frame, fx, matrix, clock.seconds + lead)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{Effect, EffectKind};
    use crate::export::settings::Settings;
    use serde_json::json;
    use std::path::Path;

    fn fx() -> Effects {
        Settings::load(Path::new("/no/such/home")).unwrap().effects
    }

    fn frame() -> Frame {
        Frame {
            size: Size::P1080,
            shape: Shape::Tall,
            fps: 25.0,
        }
    }

    /// Kept 9.88-10.42, 10.88-12.62, 14.88-16.12 at 25 frames a second: 13, 43 and 31 frames.
    fn clock() -> Clock {
        let spans = [(9.88, 13), (10.88, 43), (14.88, 31)].map(|(from, count)| FrameSpan {
            first: 0,
            count,
            from,
        });
        Clock::new(&spans, 25.0)
    }

    fn built(effects: Vec<Effect>) -> Built {
        let mut clip = made();
        clip.effects = effects;
        build(&clip, &clock(), frame(), &fx(), "bt709", None, 0.0).unwrap()
    }

    #[test]
    fn the_clock_runs_across_a_cut_without_a_gap() {
        let clock = clock();
        assert_eq!(clock.at(9.88), 0.0);
        assert!((clock.at(10.88) - 0.52).abs() < 1e-9);
        // A moment inside the cut is where the cut closes; the two sides of the cut are the same moment.
        assert!((clock.at(12.0) - clock.at(10.88) - 1.12).abs() < 1e-9);
        assert!((clock.at(13.5) - clock.at(14.88)).abs() < 1e-9);
        assert!((clock.at(15.88) - (0.52 + 1.72 + 1.0)).abs() < 1e-9);
        assert!((clock.seconds - 3.48).abs() < 1e-9);
        assert_eq!(clock.at(99.0), clock.seconds);
        assert_eq!(clock.span(10.88, 12.0), (clock.at(10.88), clock.at(12.0)));
        // The same parts, the last first: each moment is found where it plays now.
        let spans = [(14.88, 31), (9.88, 13), (10.88, 43)].map(|(from, count)| FrameSpan { first: 0, count, from });
        let moved = Clock::new(&spans, 25.0);
        assert!((moved.span(10.88, 12.0).0 - (31.0 + 13.0) / 25.0).abs() < 1e-9);
        let (from, to) = moved.span(9.88, 16.12);
        assert!(from == 0.0 && (to - moved.seconds).abs() < 1e-9);
    }

    #[test]
    fn with_a_lead_the_bar_and_a_look_start_with_the_video_and_an_effect_of_the_clip_is_that_much_later() {
        let mut clip = made();
        clip.effects = vec![
            Effect::new(EffectKind::ProgressBar, 9.88, 16.12),
            Effect::new(EffectKind::Look, 9.88, 16.12).with("name", json!("warm")),
            Effect::new(EffectKind::Zoom, 11.0, 11.8),
        ];
        let with = |window: Option<Window>, lead: f64| build(&clip, &clock(), frame(), &fx(), "bt709", window, lead).unwrap();
        // The clip is 3.48 s; the bar runs over the lead (2.5 s) and the clip, 5.98 s, and the zoom, 0.64 s into the clip, is at 3.14 s of the video.
        let whole = with(None, 2.5);
        assert!(whole.bar.as_ref().unwrap().overlay.contains("clip((t-0.00000)/5.98000,0,1)"), "{:?}", whole.bar);
        assert!(whole.chain.contains("enable='between(t,3.1400,3.9400)'"), "{}", whole.chain);
        // A stretch of the lead has the bar and no zoom; one of the clip, which starts 0.5 s into it, has the zoom 0.14 s in.
        let lead = with(Some(Window { shift: -2.5, seconds: 2.5 }), 2.5);
        assert!(lead.bar.is_some() && !lead.chain.contains("perspective"));
        let later = with(Some(Window { shift: 0.5, seconds: 1.0 }), 2.5);
        assert!(later.chain.contains("enable='between(t,0.1400,0.9400)'"), "{}", later.chain);
        // With no lead the same stretch is as it was.
        assert_eq!(with(Some(Window { shift: 0.5, seconds: 1.0 }), 0.0).chain, later.chain);
        assert!(with(None, 0.0).bar.as_ref().unwrap().overlay.contains("clip((t-0.00000)/3.48000,0,1)"));
    }

    #[test]
    fn no_effects_add_nothing_to_the_graph() {
        assert_eq!(built(Vec::new()), Built::default());
    }

    #[test]
    fn a_zoom_is_one_perspective_filter_that_is_on_only_for_its_stretch() {
        let out = built(vec![Effect::new(EffectKind::Zoom, 11.0, 11.8)]);
        assert!(out.chain.starts_with("perspective="), "{}", out.chain);
        assert_eq!(out.chain.matches("perspective=").count(), 1);
        // 11.0 is 0.64 into the video (0.52 + 0.12), and it lasts 0.8 seconds.
        assert!(
            out.chain.contains("enable='between(t,0.6400,1.4400)'"),
            "{}",
            out.chain
        );
        // A zoom of 1.15 by default (strength 0.5 of 0.3), eased by the settings.
        assert!(out.chain.contains("1+0.15000*"), "{}", out.chain);
        assert!(out.chain.contains("interpolation=cubic"));
    }

    #[test]
    fn a_zoom_toward_a_chosen_point_holds_that_point_still() {
        let out = built(vec![
            Effect::new(EffectKind::Zoom, 11.0, 11.8).with("focus", json!([0.25, 0.5]))
        ]);
        // x of the top left corner: 270 * (1 - 1/zoom).
        assert!(
            out.chain.contains("x0='st(0,1-1/(1+0.15000*"),
            "{}",
            out.chain
        );
        assert!(out.chain.contains(";270.00*ld(0)'"), "{}", out.chain);
        assert!(out.chain.contains(";960.00*ld(0)'"), "{}", out.chain);
    }

    #[test]
    fn the_zoom_aims_at_the_face_the_layout_shows() {
        let mut clip = made();
        clip.video.width = 1920;
        clip.video.height = 1080;
        clip.parts[0].layout = "speaker_focus".into();
        clip.parts[0].crop.insert(
            "picture".into(),
            crate::clips::Rect {
                x: 600,
                y: 0,
                width: 606,
                height: 1080,
            },
        );
        clip.parts[0].crop.insert(
            "focus".into(),
            crate::clips::Rect {
                x: 700,
                y: 200,
                width: 200,
                height: 300,
            },
        );
        clip.layout_settings
            .entry("speaker_focus".into())
            .or_default()
            .insert(
                "placement".into(),
                json!({"picture": {"x": 0, "y": 0, "width": 1080, "height": 1920}}),
            );
        // The face's middle is 150 pixels across the 606 wide crop and 350 down the 1080 tall one.
        let (x, y) = focus(&clip, 11.0, Size::P1080);
        assert!((x - (800.0 - 600.0) / 606.0 * 1080.0).abs() < 1e-6, "{x}");
        assert!((y - 350.0 / 1080.0 * 1920.0).abs() < 1e-6, "{y}");
        // At another size the point is on that size's frame.
        let (x2, _) = focus(&clip, 11.0, Size::P720);
        assert!((x2 - x * 2.0 / 3.0).abs() < 1e-6);
        // A layout with nothing planned is the middle.
        assert_eq!(focus(&made(), 11.0, Size::P1080), (540.0, 960.0));
    }

    #[test]
    fn a_push_in_lets_go_after_its_stretch_and_a_shake_stays_inside_its_own() {
        let out = built(vec![Effect::new(EffectKind::PushIn, 10.9, 12.0)]);
        // Its stretch is 0.54 to 1.64 and the let go is the settings' quarter second after it.
        assert!(
            out.chain.contains("enable='between(t,0.5400,1.8900)'"),
            "{}",
            out.chain
        );
        let out = built(vec![Effect::new(EffectKind::Shake, 11.0, 11.4)]);
        assert!(
            out.chain.contains("enable='between(t,0.6400,1.0400)'"),
            "{}",
            out.chain
        );
        assert!(out.chain.contains("sin(2*PI"), "{}", out.chain);
        assert_eq!(out.chain.matches("perspective=").count(), 1);
    }

    #[test]
    fn a_whip_blurs_hardest_in_the_middle_and_not_at_all_at_the_ends() {
        let out = built(vec![Effect::new(EffectKind::Whip, 15.0, 15.4)]);
        let filters = top_level_commas(&out.chain);
        let blurs: Vec<&String> = filters
            .iter()
            .filter(|part| part.starts_with("gblur="))
            .collect();
        assert!(blurs.len() >= 3, "{}", out.chain);
        let sigma = |text: &String| {
            text.split("sigma=")
                .nth(1)
                .unwrap()
                .split(':')
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        };
        let strongest = blurs.iter().map(|b| sigma(b)).fold(0.0, f64::max);
        assert_eq!(strongest, 30.0);
        // The picture is not blurred at the frames at either end of the whip, where it has not started to move.
        let first = 0.52 + 1.72 + 0.12; // where 15.0 lands
        let starts: Vec<f64> = blurs
            .iter()
            .map(|b| {
                b.split("between(t,")
                    .nth(1)
                    .unwrap()
                    .split(',')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap()
            })
            .collect();
        assert!(starts.iter().all(|at| *at > first + 0.05), "{starts:?}");
        // Both ways of whipping.
        assert!(built(vec![
            Effect::new(EffectKind::Whip, 15.0, 15.4).with("direction", json!("right"))
        ])
        .chain
        .contains("+-1*"));
    }

    #[test]
    fn a_flash_pulls_toward_white_and_dies_away() {
        let out = built(vec![Effect::new(EffectKind::Flash, 15.0, 15.3)]);
        assert!(
            out.chain
                .starts_with("eq=brightness='0.5*(0.9500*pow(clip(1-(t-"),
            "{}",
            out.chain
        );
        assert!(
            out.chain.contains(":eval=frame:enable='between(t,"),
            "{}",
            out.chain
        );
    }

    #[test]
    fn a_flash_that_is_a_cut_is_white_for_whole_frames_and_then_gone() {
        let out = built(vec![Effect::new(EffectKind::Flash, 15.0, 15.3).with("mode", json!("cut"))]);
        // 15.0 is 2.36 seconds into the video: frame 59 at 25 a second, white from half a frame before it to half a frame after.
        assert_eq!(out.chain, "drawbox=x=0:y=0:w=iw:h=ih:color=white:t=fill:enable='between(t,2.3400,2.3800)'");
        let two = built(vec![Effect::new(EffectKind::Flash, 15.0, 15.3).with("mode", json!("cut")).with("frames", json!(2))]);
        assert!(two.chain.contains("between(t,2.3400,2.4200)"), "{}", two.chain);
    }

    #[test]
    fn a_look_over_the_whole_clip_has_no_enable_and_over_a_part_has_one_on_every_filter() {
        let whole = built(vec![
            Effect::new(EffectKind::Look, 9.88, 16.12).with("name", json!("warm"))
        ]);
        assert!(
            whole.chain.starts_with("lutyuv=") && !whole.chain.contains("enable"),
            "{}",
            whole.chain
        );
        let part = built(vec![
            Effect::new(EffectKind::Look, 11.0, 15.5).with("name", json!("film"))
        ]);
        let filters = top_level_commas(&part.chain);
        assert!(filters.len() >= 3, "{filters:?}");
        assert!(
            filters.iter().all(|f| f.contains("enable='between(t,")),
            "{filters:?}"
        );
        // The commas inside a filter's quotes do not split it.
        assert_eq!(
            top_level_commas("a=1,curves=all='0/0 1/1',b"),
            ["a=1", "curves=all='0/0 1/1'", "b"]
        );
        // Every look the clip file allows has filters or a lookup table.
        for name in crate::clips::LOOKS {
            assert!(fx().looks.contains_key(name) || looks::LUTS.iter().any(|(table, _)| *table == name), "{name}");
        }
    }

    #[test]
    fn a_table_look_is_drawn_through_its_table_and_kept_to_its_stretch() {
        let look = |start, end, strength: f64| {
            let mut effect = Effect::new(EffectKind::Look, start, end).with("name", json!("cinema"));
            effect.strength = strength;
            built(vec![effect]).chain
        };
        let whole = look(9.88, 16.12, 0.6);
        assert!(whole.starts_with("scale=in_color_matrix=bt709:in_range=tv,format=gbrp,lut3d=file=") && whole.contains("cinema-60-"), "{whole}");
        assert!(whole.ends_with("scale=out_color_matrix=bt709:out_range=tv,format=yuv420p") && !whole.contains("enable"), "{whole}");
        // Over a stretch only the table is switched, so the picture stays in one format.
        let part = look(10.88, 12.62, 1.0);
        assert!(part.contains("cinema-100-") && part.matches("enable=").count() == 1 && part.contains(":interp=tetrahedral:enable="), "{part}");
    }

    // Security review (SECURITY-REVIEW-looks.md, L1). Fails until fixed.
    #[test]
    fn review_many_table_looks_convert_the_picture_once() {
        // An edit document may hold hundreds of looks, one after the other. The conversions to RGB and back run on every frame,
        // whether their look is on or not.
        let looks = (0..20).map(|n| {
            let start = 9.9 + f64::from(n) * 0.3;
            let mut effect = Effect::new(EffectKind::Look, start, start + 0.2).with("name", json!("cinema"));
            effect.strength = 1.0;
            effect
        });
        let chain = built(looks.collect()).chain;
        assert!(chain.contains("lut3d="), "{chain}");
        let conversions = chain.matches("format=gbrp").count();
        assert!(conversions <= 1, "{conversions} conversions to RGB on every frame");
    }

    #[test]
    fn the_progress_bar_slides_across_its_stretch_at_the_edge() {
        let out = built(vec![Effect::new(EffectKind::ProgressBar, 9.88, 16.12)]);
        let bar = out.bar.unwrap();
        assert!(out.chain.is_empty());
        assert!(
            bar.source
                .starts_with("color=c=0xffe23d:s=1080x10:r=25.000000,"),
            "{}",
            bar.source
        );
        assert!(
            bar.overlay
                .contains("x='-1080+1080*clip((t-0.00000)/3.48000,0,1)':y=0"),
            "{}",
            bar.overlay
        );
        assert!(
            bar.track
                .starts_with("drawbox=x=0:y=0:w=1080:h=10:color=white@0.30"),
            "{}",
            bar.track
        );
        let bottom = built(vec![
            Effect::new(EffectKind::ProgressBar, 9.88, 16.12).with("position", json!("bottom"))
        ]);
        assert!(bottom.bar.unwrap().overlay.contains(":y=1910:"));
    }

    #[test]
    fn an_effect_that_was_cut_out_is_left_out_and_one_across_a_cut_runs_through_it() {
        let mut clip = made();
        clip.cut_range(11.2, 12.0, crate::clips::CutReason::Pause)
            .unwrap();
        clip.add_effect(Effect::new(EffectKind::Flash, 11.3, 11.9))
            .unwrap();
        let spans =
            [(9.88, 13), (10.88, 8), (12.0, 16), (14.88, 31)].map(|(from, count)| FrameSpan {
                first: 0,
                count,
                from,
            });
        let clock = Clock::new(&spans, 25.0);
        assert_eq!(
            build(&clip, &clock, frame(), &fx(), "bt709", None, 0.0).unwrap().chain,
            ""
        );
        clip.effects.clear();
        clip.add_effect(Effect::new(EffectKind::Look, 11.0, 13.0).with("name", json!("cool")))
            .unwrap();
        let out = build(&clip, &clock, frame(), &fx(), "bt709", None, 0.0).unwrap();
        // 11.0 is 0.64 in; 13.0 is where 12.62 ends, 0.52 + 0.32 + 0.64 = 1.48 in.
        assert!(
            out.chain.contains("between(t,0.6400,1.4800)"),
            "{}",
            out.chain
        );
        // One whose end is in a cut ends where the kept picture before the cut ends, when 0.3 seconds or more of it is left (here
        // 12.0 to 12.64 is 0.64); with less (12.4 to 12.64) there is nothing worth drawing.
        clip.effects.clear();
        clip.add_effect(Effect::new(EffectKind::Look, 12.4, 14.0).with("name", json!("cool")))
            .unwrap();
        assert_eq!(
            build(&clip, &clock, frame(), &fx(), "bt709", None, 0.0).unwrap().chain,
            ""
        );
        clip.effects.clear();
        clip.add_effect(Effect::new(EffectKind::Look, 12.0, 14.0).with("name", json!("cool")))
            .unwrap();
        let out = build(&clip, &clock, frame(), &fx(), "bt709", None, 0.0).unwrap();
        // 12.0 is 0.84 in, and the end of that stretch is 0.84 + 0.64 = 1.48.
        assert!(
            out.chain.contains("between(t,0.8400,1.4800)"),
            "{}",
            out.chain
        );
    }
}
