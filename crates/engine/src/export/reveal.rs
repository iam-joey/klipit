//! How a clip comes in and goes out, as ffmpeg filters: the opening (a vertical open, a scale-up, a fade up from black) and the
//! ending (a fade to black, an end card on black). The numbers come from the clip's recipe (`clips::Recipe`).
//!
//! * the vertical open puts four black boxes over the picture, which slide away as a band in the middle grows; they are on
//!   only for the length of the opening, so the rest of the clip pays nothing;
//! * the scale-up cuts the first seconds off, scales them from a small box and lays them on black, and joins the rest on;
//! * the end card is black for its own length, with a picture (a logo, or the handle the captions drew) that fades in over it, after the clip.
//!
//! The opening is on the picture only: the captions are laid over it afterwards, so the words are there from the first frame. The
//! fades and the card are over everything.

use std::path::PathBuf;

use super::bound::end_frames;
use super::size::Size;
use super::stage::{backdrop, Frame};
use crate::clips::{Background, Ease, EndCard, Opening, OpeningKind, Shape};

/// The frame the filters are for.
#[derive(Clone, Copy)]
pub struct Canvas<'a> {
    pub size: Size,
    pub shape: Shape,
    pub fps: f64,
    /// The frame rate as ffmpeg is told it (`30000/1001` for 29.97).
    pub fps_text: &'a str,
    /// The width the caption pictures (and the end card's text) were drawn at: 1080, or the frame's own width for 4K. Pictures drawn at the
    /// frame's width are laid on as they are, the others are scaled to it.
    pub drawn_at: u32,
}

impl Canvas<'_> {
    fn width(&self) -> u32 {
        self.size.width()
    }

    fn height(&self) -> u32 {
        self.size.frame_height(self.shape)
    }

    /// A plain frame of `colour`, `frames` frames long.
    fn plain(&self, colour: &str, frames: i64) -> String {
        format!(
            "color=c={colour}:s={}x{}:r={},format=yuv420p,setsar=1,{}",
            self.width(),
            self.height(),
            self.fps_text,
            end_frames(frames)
        )
    }

    /// A black frame, as many frames long as `seconds` (and at least one).
    fn black(&self, seconds: f64) -> String {
        self.plain("black", self.frames(seconds))
    }

    /// Whole frames for a stretch of seconds.
    pub fn frames(&self, seconds: f64) -> i64 {
        (seconds * self.fps).round() as i64
    }
}

/// How far an opening has got, as an ffmpeg expression in `t` (0 until `lead`, 1 from `lead + seconds`), eased as the opening says.
fn progress(open: &Opening) -> String {
    let linear = format!("clip((t-{:.4})/{:.4},0,1)", open.lead, open.seconds);
    match open.ease {
        Ease::Linear => linear,
        Ease::Out => format!("(1-pow(1-{linear},3))"),
    }
}

/// How big the opening's picture is as a share of its full size: `start` at first, 1 at the end. Nothing at all in the lead.
fn share(open: &Opening, start: f64) -> String {
    format!(
        "if(lt(t,{:.4}),0,{start:.4}+(1-{start:.4})*{})",
        open.lead,
        progress(open)
    )
}

/// The share (of its full height and width) of the opening picture at `t` seconds: what the filter's expressions say, worked out in Rust for tests.
#[cfg(test)]
fn share_at(open: &Opening, t: f64) -> (f64, f64) {
    if t < open.lead {
        return (0.0, 0.0);
    }
    let done = ((t - open.lead) / open.seconds).clamp(0.0, 1.0);
    let done = match open.ease {
        Ease::Linear => done,
        Ease::Out => 1.0 - (1.0 - done).powi(3),
    };
    (
        open.start_height + (1.0 - open.start_height) * done,
        open.start_width + (1.0 - open.start_width) * done,
    )
}

/// The picture's rectangle on the frame, `(x, y, width, height)`, that an opening is for.
pub type Area = (u32, u32, u32, u32);

/// The graph lines that make `input` open as the opening says, as `output`. The opening is on `area` (the picture, where the rest of the
/// frame is black anyway) for the vertical open, and on the whole frame for the scale-up. `None` for a fade up, which is done at the end.
///
/// `frames` is how many frames the picture has: the sources of the boxes are as long as that, not as long as the opening. A source that ends long before the
/// picture does can leave ffmpeg waiting at the end of a long clip. `behind` is what shows round the picture when it is a colour, a gradient or a picture of
/// the person's own (`None`: black): the opening uncovers the picture over that.
pub fn opening(
    open: &Opening,
    area: Area,
    canvas: Canvas,
    frames: i64,
    behind: Option<&Background>,
    input: &str,
    output: &str,
) -> Option<Vec<String>> {
    match open.kind {
        OpeningKind::VerticalOpen => Some(vertical_open(
            open,
            area,
            canvas,
            frames.max(1),
            behind,
            input,
            output,
        )),
        OpeningKind::ScaleUp => Some(scale_up(open, canvas, input, output)),
        OpeningKind::FadeUp => None,
    }
}

fn vertical_open(
    open: &Opening,
    (x, y, w, h): Area,
    canvas: Canvas,
    frames: i64,
    behind: Option<&Background>,
    input: &str,
    output: &str,
) -> Vec<String> {
    let (width, height) = (f64::from(canvas.width()), f64::from(canvas.height()));
    let (cx, cy) = (
        f64::from(x) + f64::from(w) / 2.0,
        f64::from(y) + f64::from(h) / 2.0,
    );
    // The band's half height and half width, as they are at the frame being drawn.
    let (half_h, half_w) = (
        format!(
            "({}/2)",
            scaled(f64::from(h), &share(open, open.start_height))
        ),
        format!(
            "({}/2)",
            scaled(f64::from(w), &share(open, open.start_width))
        ),
    );
    let sides = open.start_width < 1.0;
    let boxes = if sides { 4 } else { 2 };
    let until = open.lead + open.seconds + 0.001;
    let enable = format!("enable='lt(t,{until:.4})'");
    // With a background to show, the boxes are drawn on a mask (white where the background shows) and the picture is merged with the background through it, for
    // the first frames only: the head of the clip is cut off, made as the opening says, and joined to the rest as it is. Without, they are black boxes over the picture.
    let merged =
        behind.is_some_and(|behind| !matches!(behind, Background::Black | Background::Blur));
    let head = if merged {
        (((until * canvas.fps).ceil() as i64) + 1).min(frames)
    } else {
        frames
    };
    let cut = merged && head < frames;
    let stage_frame = Frame {
        width: canvas.width(),
        height: canvas.height(),
        fps_text: canvas.fps_text,
        frames: head,
        resize: "",
    };
    let (colour, from) = if merged {
        ("white", "mask")
    } else {
        ("black", input)
    };
    let mut graph = behind
        .and_then(|behind| backdrop("bgo", behind, &stage_frame))
        .unwrap_or_default();
    if merged {
        graph.push(format!("{}[mask]", canvas.plain("black", head)));
    }
    graph.push(format!(
        "{},split={boxes}{}",
        canvas.plain(colour, head),
        (0..boxes).map(|n| format!("[k{n}]")).collect::<String>()
    ));
    // Each box is a whole black frame sliding off the band: above it, below it, and (for a band that is narrower than the picture) beside it.
    let moves = [
        ("0".to_string(), format!("{cy:.2}-{half_h}-{height}")),
        ("0".to_string(), format!("{cy:.2}+{half_h}")),
        (format!("{cx:.2}-{half_w}-{width}"), "0".to_string()),
        (format!("{cx:.2}+{half_w}"), "0".to_string()),
    ];
    let mut last = from.to_string();
    for (n, (bx, by)) in moves.iter().take(boxes).enumerate() {
        let last_box = n + 1 == boxes;
        let out = if !last_box {
            format!("{output}{n}")
        } else if merged {
            "maskout".to_string()
        } else {
            output.to_string()
        };
        graph.push(format!(
            "[{last}][k{n}]overlay=x='{bx}':y='{by}':eof_action=pass:{enable}[{out}]"
        ));
        last = out;
    }
    if merged {
        // The mask is made in the picture's limited range (white is 235): stretched to the whole range, white is all background and black is all picture.
        graph.push("[maskout]format=gray,lut=y='clip((val-16)*255/219,0,255)'[maskg]".to_string());
        // Each of the picture's three planes is merged with its own part of the mask (the colour planes are half the size).
        graph.push("[maskg]split=3[ma][mb][mc]".to_string());
        graph.push("[mb]scale=iw/2:ih/2:flags=bilinear[mu]".to_string());
        graph.push("[mc]scale=iw/2:ih/2:flags=bilinear[mv]".to_string());
        graph.push("[ma][mu][mv]mergeplanes=0x001020:yuv420p[masky]".to_string());
        if cut {
            graph.push(format!("[{input}]split=2[oa][ob]"));
            graph.push(format!("[oa]{},setpts=PTS-STARTPTS[oh]", end_frames(head)));
            graph.push(format!(
                "[ob]trim=start_frame={head},setpts=PTS-STARTPTS[ot]"
            ));
            graph.push("[oh][bgo][masky]maskedmerge[om]".to_string());
            graph.push(format!("[om][ot]concat=n=2:v=1:a=0[{output}]"));
        } else {
            graph.push(format!("[{input}][bgo][masky]maskedmerge[{output}]"));
        }
    }
    graph
}

fn scaled(full: f64, share: &str) -> String {
    format!("({full:.2}*{share})")
}

fn scale_up(open: &Opening, canvas: Canvas, input: &str, output: &str) -> Vec<String> {
    let (width, height) = (f64::from(canvas.width()), f64::from(canvas.height()));
    // The opening and what comes after it are cut apart on a whole frame.
    let frames = canvas.frames(open.lead + open.seconds).max(1);
    let (w, h) = (
        share(open, open.start_width),
        share(open, open.start_height),
    );
    vec![
        format!("[{input}]split=2[{output}a][{output}b]"),
        format!("[{output}a]trim=end_frame={frames},setpts=PTS-STARTPTS,scale=w='max(2,trunc({width}*{w}/2)*2)':h='max(2,trunc({height}*{h}/2)*2)':eval=frame:flags=bilinear[{output}s]"),
        format!("{}[{output}k]", canvas.black(open.lead + open.seconds + 0.5)),
        format!("[{output}k][{output}s]overlay=x='(W-w)/2':y='(H-h)/2':eof_action=pass:shortest=1,format=yuv420p,setsar=1[{output}h]"),
        format!("[{output}b]trim=start_frame={frames},setpts=PTS-STARTPTS[{output}t]"),
        format!("[{output}h][{output}t]concat=n=2:v=1:a=0[{output}]"),
    ]
}

/// What goes on the end of the clip, once the picture is whole and the captions are laid over it.
#[derive(Debug, Clone, PartialEq)]
pub struct Tail {
    /// Filters on the whole picture, in order, with commas between them: the fade up and the fade to black. Empty when there are none.
    pub chain: String,
    pub card: Option<Card>,
    /// How long the fade up is, and the fade to black; the clip's length they are for.
    fade_up: Option<f64>,
    fade_out: Option<f64>,
}

/// The card on black after the clip.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub frames: i64,
    pub fade_in: f64,
    /// Its content fades away again over this long at the end of the card; 0 for content that stays.
    pub fade_out: f64,
    /// What fades in on the black: nothing for a hard cut to black.
    pub content: Option<Content>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// A 1080 x 1920 transparent picture the captions drew (the handle), laid on the whole frame.
    Text(PathBuf),
    /// A picture file of the person's, shown as large as fits in the middle.
    Logo(PathBuf),
}

/// The fades and the card for a clip of `seconds`.
pub fn tail(
    fade_up: Option<f64>,
    fade_out: Option<f64>,
    card: Option<(&EndCard, Option<Content>)>,
    seconds: f64,
    canvas: Canvas,
) -> Option<Tail> {
    let card = card.map(|(card, content)| Card {
        frames: canvas.frames(card.seconds).max(1),
        fade_in: card.fade_in,
        fade_out: card.fade_out,
        content,
    });
    let chain = fades(fade_up, fade_out, 0.0, 0.0, seconds, seconds);
    (!chain.is_empty() || card.is_some()).then(|| Tail {
        chain,
        card,
        fade_up,
        fade_out,
    })
}

/// The fades on a stretch of a clip that is `clip_seconds` long: the stretch starts `shift` seconds into it and is `length` long, and the
/// filters are on the stretch's own clock. Only a fade that reaches the stretch is in them. A video that starts with a lead has `lead` seconds before
/// the clip: the fade up is at the start of the video, the fade to black at the end of the clip.
fn fades(
    fade_up: Option<f64>,
    fade_out: Option<f64>,
    shift: f64,
    lead: f64,
    length: f64,
    clip_seconds: f64,
) -> String {
    let mut chain = Vec::new();
    let from_start = shift + lead;
    if let Some(d) = fade_up.filter(|d| from_start < *d) {
        let st = if from_start == 0.0 {
            "0".to_string()
        } else {
            format!("{:.4}", 0.0 - from_start)
        };
        chain.push(format!("fade=t=in:st={st}:d={d:.4}:color=black"));
    }
    if let Some(d) = fade_out {
        let start = (clip_seconds - d).max(0.0);
        if shift + length > start {
            chain.push(format!(
                "fade=t=out:st={:.4}:d={d:.4}:color=black",
                start - shift
            ));
        }
    }
    chain.join(",")
}

impl Tail {
    /// The fades of the stretch that starts `shift` seconds into the clip (before 0 for one of the lead, which is `lead` seconds long) and is `length`
    /// long, on its own clock, with no card.
    pub fn within(&self, shift: f64, lead: f64, length: f64, clip_seconds: f64) -> Tail {
        Tail {
            chain: fades(
                self.fade_up,
                self.fade_out,
                shift,
                lead,
                length,
                clip_seconds,
            ),
            card: None,
            fade_up: self.fade_up,
            fade_out: self.fade_out,
        }
    }

    /// How many frames the card adds.
    pub fn card_frames(&self) -> i64 {
        self.card.as_ref().map_or(0, |card| card.frames)
    }
}

/// The graph lines that finish `input` as `output`: the fades, then the card joined on. `image` is the number of the ffmpeg input that holds
/// the card's picture, when it has one; `matrix` is the colour matrix the picture's colours are converted with.
pub fn finish(
    tail: &Tail,
    canvas: Canvas,
    input: &str,
    output: &str,
    image: Option<usize>,
    matrix: &str,
) -> Vec<String> {
    let mut graph = Vec::new();
    // The fades come first; with no card they are the last filters and the output's own name goes on them.
    let faded = match (&tail.card, tail.chain.is_empty()) {
        (_, true) => input.to_string(),
        (Some(_), false) => format!("{output}f"),
        (None, false) => output.to_string(),
    };
    if !tail.chain.is_empty() {
        graph.push(format!("[{input}]{},format=yuv420p[{faded}]", tail.chain));
    }
    let Some(card_graph) = card(tail, canvas, output, image, matrix) else {
        return graph;
    };
    graph.extend(card_graph);
    graph.push(format!("[{faded}][{output}c]concat=n=2:v=1:a=0[{output}]"));
    graph
}

/// The graph lines that make the card as `[<output>c]`: black for its length, with its picture faded in. `image` is the number of the
/// ffmpeg input that holds the card's picture, when it has one. `None` when the tail has no card.
pub fn card(
    tail: &Tail,
    canvas: Canvas,
    output: &str,
    image: Option<usize>,
    matrix: &str,
) -> Option<Vec<String>> {
    let card = tail.card.as_ref()?;
    let mut graph = Vec::new();
    let (width, height) = (canvas.width(), canvas.height());
    let seconds = card.frames as f64 / canvas.fps;
    match (&card.content, image) {
        (Some(content), Some(number)) => {
            // The picture is read as a still, turned into the picture's own colours, faded in on its transparency, and laid on black.
            let fit = match content {
                Content::Text(_) if canvas.drawn_at == canvas.size.width() => String::new(),
                Content::Text(_) => format!("format=gbrap,premultiply=inplace=1,scale={width}:{height}:flags=lanczos,unpremultiply=inplace=1,"),
                Content::Logo(_) => format!("scale=w='min(iw,{})':h='min(ih,{})':force_original_aspect_ratio=decrease:flags=lanczos,", f64::from(width) * 0.7, f64::from(height) * 0.4),
            };
            let mut fade = if card.fade_in > 0.0 {
                format!(",fade=t=in:st=0:d={:.4}:alpha=1", card.fade_in)
            } else {
                String::new()
            };
            if card.fade_out > 0.0 {
                // It is gone on the card's last frame.
                let gone = (card.frames - 1) as f64 / canvas.fps;
                fade.push_str(&format!(
                    ",fade=t=out:st={:.4}:d={:.4}:alpha=1",
                    (gone - card.fade_out).max(0.0),
                    card.fade_out
                ));
            }
            graph.push(format!(
                "[{number}:v]fps={},format=rgba,{fit}scale=out_color_matrix={matrix}:out_range=tv:flags=bicubic,format=yuva420p{fade}[{output}p]",
                canvas.fps_text
            ));
            graph.push(format!("{}[{output}k]", canvas.black(seconds)));
            graph.push(format!(
                "[{output}k][{output}p]overlay=x='(W-w)/2':y='(H-h)/2':eof_action=pass:shortest=1,format=yuv420p,setsar=1,trim=end_frame={},setpts=PTS-STARTPTS[{output}c]",
                card.frames
            ));
        }
        _ => graph.push(format!("{}[{output}c]", canvas.black(seconds))),
    }
    Some(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(kind: OpeningKind, seconds: f64, start_height: f64, start_width: f64) -> Opening {
        Opening {
            kind,
            seconds,
            start_height,
            start_width,
            lead: 0.033,
            ease: Ease::Linear,
        }
    }

    fn canvas<'a>() -> Canvas<'a> {
        Canvas {
            drawn_at: 1080,
            size: Size::P1080,
            shape: Shape::Tall,
            fps: 30.0,
            fps_text: "30",
        }
    }

    #[test]
    fn the_band_is_black_for_the_lead_then_starts_thin_and_grows_in_a_straight_line_to_full() {
        let novxy = open(OpeningKind::VerticalOpen, 1.766, 0.033, 1.0);
        assert_eq!(share_at(&novxy, 0.0), (0.0, 0.0));
        assert_eq!(share_at(&novxy, 0.033), (0.033, 1.0));
        let (middle, _) = share_at(&novxy, 0.033 + 1.766 / 2.0);
        assert!((middle - (0.033 + 0.967 / 2.0)).abs() < 1e-9);
        assert_eq!(share_at(&novxy, 1.799), (1.0, 1.0));
        assert_eq!(share_at(&novxy, 5.0), (1.0, 1.0));
        // Linear: equal steps in time are equal steps in height.
        let steps: Vec<f64> = (1..5)
            .map(|n| share_at(&novxy, 0.033 + 0.4 * f64::from(n)).0)
            .collect();
        let gaps: Vec<f64> = steps.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            gaps.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 1e-9),
            "{gaps:?}"
        );
        // glazemind's squashed box widens as it grows.
        let glaze = open(OpeningKind::VerticalOpen, 1.849, 0.04, 0.45);
        assert_eq!(share_at(&glaze, 0.033), (0.04, 0.45));
        assert_eq!(share_at(&glaze, 2.0), (1.0, 1.0));
    }

    #[test]
    fn the_vertical_open_is_two_boxes_for_a_band_as_wide_as_the_picture_and_four_for_a_narrow_one()
    {
        let area = (0, 656, 1080, 608);
        let graph = opening(
            &open(OpeningKind::VerticalOpen, 1.766, 0.033, 1.0),
            area,
            canvas(),
            1000,
            None,
            "a",
            "b",
        )
        .unwrap();
        let text = graph.join(";");
        assert_eq!(text.matches("overlay=").count(), 2, "{text}");
        assert!(
            text.starts_with("color=c=black:s=1080x1920:r=30,"),
            "{text}"
        );
        assert!(text.contains("split=2[k0][k1]"), "{text}");
        // Only for the opening's own time.
        assert!(text.contains("enable='lt(t,1.8000)'"), "{text}");
        // The band's middle is the picture's middle: 656 + 304.
        assert!(text.contains("y='960.00-"), "{text}");
        let narrow = opening(
            &open(OpeningKind::VerticalOpen, 1.849, 0.04, 0.45),
            area,
            canvas(),
            1000,
            None,
            "a",
            "b",
        )
        .unwrap()
        .join(";");
        assert_eq!(narrow.matches("overlay=").count(), 4, "{narrow}");
        assert!(narrow.contains("split=4[k0][k1][k2][k3]"));
        assert!(narrow.ends_with("[b]"));
    }

    #[test]
    fn the_scale_up_scales_only_the_first_frames_and_joins_the_rest_on() {
        let graph = opening(
            &open(OpeningKind::ScaleUp, 0.5, 0.3, 0.3),
            (0, 0, 1080, 1920),
            canvas(),
            1000,
            None,
            "a",
            "b",
        )
        .unwrap()
        .join(";");
        // 0.033 + 0.5 seconds is 16 frames at 30 a second.
        assert!(graph.contains("trim=end_frame=16"), "{graph}");
        assert!(graph.contains("trim=start_frame=16"), "{graph}");
        assert!(graph.contains("eval=frame"), "{graph}");
        assert!(graph.contains("concat=n=2:v=1:a=0[b]"), "{graph}");
        assert!(opening(
            &open(OpeningKind::FadeUp, 0.5, 1.0, 1.0),
            (0, 0, 1, 1),
            canvas(),
            1000,
            None,
            "a",
            "b"
        )
        .is_none());
    }

    #[test]
    fn the_tail_fades_and_joins_a_card_of_whole_frames() {
        let card = EndCard {
            seconds: 1.85,
            text: Some("@clipkit".into()),
            image: None,
            colour: None,
            fade_in: 0.333,
            fade_out: 0.0,
            look: None,
        };
        let made = tail(
            Some(0.5),
            Some(0.3),
            Some((&card, Some(Content::Text("/x/endcard.png".into())))),
            10.0,
            canvas(),
        )
        .unwrap();
        assert_eq!(
            made.chain,
            "fade=t=in:st=0:d=0.5000:color=black,fade=t=out:st=9.7000:d=0.3000:color=black"
        );
        assert_eq!(made.card_frames(), 56);
        let graph = finish(&made, canvas(), "comp", "vout", Some(3), "bt709").join(";");
        assert!(graph.contains("[3:v]fps=30,format=rgba,"), "{graph}");
        assert!(graph.contains("fade=t=in:st=0:d=0.3330:alpha=1"), "{graph}");
        assert!(graph.contains("trim=end_frame=56"), "{graph}");
        assert!(
            graph.ends_with("[voutf][voutc]concat=n=2:v=1:a=0[vout]"),
            "{graph}"
        );
        // The end card's text drawn at the frame's own width (4K) is laid on as it is; drawn at 1080 it is scaled to a bigger frame.
        let big = Canvas {
            size: Size::P2160,
            drawn_at: 2160,
            ..canvas()
        };
        let on_as_it_is = finish(&made, big, "comp", "vout", Some(3), "bt709").join(";");
        assert!(!on_as_it_is.contains("premultiply"), "{on_as_it_is}");
        let enlarged = finish(
            &made,
            Canvas {
                drawn_at: 1080,
                ..big
            },
            "comp",
            "vout",
            Some(3),
            "bt709",
        )
        .join(";");
        assert!(
            enlarged.contains("premultiply=inplace=1,scale=2160:3840:flags=lanczos"),
            "{enlarged}"
        );
        assert!(!graph.contains("alpha=1,fade=t=out"), "{graph}");
        // A card whose handle breathes in and out again: it fades away over the last half second and is gone on the last frame (2.55 s is 77 frames at 30).
        let breath = EndCard {
            seconds: 2.55,
            fade_in: 0.47,
            fade_out: 0.5,
            ..card.clone()
        };
        let breathing = tail(
            None,
            Some(0.166),
            Some((&breath, Some(Content::Text("/x/endcard.png".into())))),
            10.0,
            canvas(),
        )
        .unwrap();
        let graph = finish(&breathing, canvas(), "comp", "vout", Some(3), "bt709").join(";");
        assert!(
            graph.contains("fade=t=in:st=0:d=0.4700:alpha=1,fade=t=out:st=2.0333:d=0.5000:alpha=1"),
            "{graph}"
        );
        assert!(
            graph.starts_with("[comp]fade=t=out:st=9.8340:d=0.1660:color=black"),
            "{graph}"
        );
        // A hard cut to black has no picture on it, and a static card no fade.
        let plain = EndCard {
            seconds: 0.5,
            text: None,
            image: None,
            colour: None,
            fade_in: 0.0,
            fade_out: 0.0,
            look: None,
        };
        let black = tail(None, None, Some((&plain, None)), 10.0, canvas()).unwrap();
        let graph = finish(&black, canvas(), "comp", "vout", None, "bt709").join(";");
        assert_eq!(graph, "color=c=black:s=1080x1920:r=30,format=yuv420p,setsar=1,trim=end_frame=15[voutc];[comp][voutc]concat=n=2:v=1:a=0[vout]");
        // Fades alone end with the output's own name; nothing at all is no tail.
        let fades = tail(None, Some(0.4), None, 10.0, canvas()).unwrap();
        assert_eq!(
            finish(&fades, canvas(), "comp", "vout", None, "bt709"),
            ["[comp]fade=t=out:st=9.6000:d=0.4000:color=black,format=yuv420p[vout]"]
        );
        assert!(tail(None, None, None, 10.0, canvas()).is_none());
    }

    /// Runs `graph` (from `[raw]` to `[out]`) on 3 seconds of white at 25 frames a second, 720 x 1280, and says how many rows of each of the frames
    /// `at` are lit (not black), and how many columns of `row`. `None` when this Mac has no ffmpeg.
    fn lit(graph: &[String], at: &[usize], row: usize) -> Option<Vec<(usize, usize)>> {
        let ffmpeg = crate::intake::media::tool("ffmpeg").ok()?;
        let out = std::process::Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=white:s=720x1280:r=25:d=3",
            ])
            .args([
                "-filter_complex",
                &format!("[0:v]format=yuv420p[raw];{}", graph.join(";")),
            ])
            .args(["-map", "[out]", "-pix_fmt", "gray", "-f", "rawvideo", "-"])
            .output()
            .ok()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let frame = 720 * 1280;
        assert_eq!(out.stdout.len() % frame, 0);
        Some(
            at.iter()
                .map(|n| {
                    let pixels = &out.stdout[n * frame..(n + 1) * frame];
                    let rows = (0..1280).filter(|y| pixels[y * 720 + 360] > 128).count();
                    let columns = (0..720).filter(|x| pixels[row * 720 + x] > 128).count();
                    (rows, columns)
                })
                .collect(),
        )
    }

    fn small() -> Canvas<'static> {
        Canvas {
            size: Size::P720,
            shape: Shape::Tall,
            fps: 25.0,
            fps_text: "25",
            drawn_at: 1080,
        }
    }

    #[test]
    fn the_vertical_open_really_is_black_then_a_thin_band_then_a_linear_growth_to_the_full_height()
    {
        let novxy = open(OpeningKind::VerticalOpen, 1.766, 0.033, 1.0);
        let graph = opening(&novxy, (0, 0, 720, 1280), small(), 75, None, "raw", "out").unwrap();
        // Frames at 0, 0.04, 1.0, 1.4 and 2.0 seconds.
        let Some(seen) = lit(&graph, &[0, 1, 25, 35, 50], 640) else {
            return;
        };
        assert_eq!(seen[0].0, 0, "the first frame is black");
        for (n, (rows, columns)) in [1usize, 25, 35].into_iter().zip(&seen[1..4]) {
            let expected = share_at(&novxy, n as f64 / 25.0).0 * 1280.0;
            assert!(
                (*rows as f64 - expected).abs() <= 4.0,
                "frame {n}: {rows} rows lit, {expected} expected"
            );
            assert_eq!(*columns, 720);
        }
        assert_eq!(seen[4].0, 1280);
        // Straight: the same time between frames is the same growth.
        assert!(((seen[3].0 - seen[2].0) as f64 - 0.4 / 1.766 * 0.967 * 1280.0).abs() <= 6.0);
    }

    #[test]
    fn a_band_of_a_picture_in_the_middle_of_the_frame_opens_about_its_own_middle_and_a_narrow_one_widens(
    ) {
        // A picture 400 rows tall, 200 from the top: the band is centred on row 400 and stays inside the picture's rows.
        let open = open(OpeningKind::VerticalOpen, 1.0, 0.1, 0.5);
        let graph = opening(&open, (0, 200, 720, 400), small(), 75, None, "raw", "out").unwrap();
        let Some(seen) = lit(&graph, &[2, 13, 40], 400) else {
            return;
        };
        // At 0.08 s: 10% + a little of 400 rows and half the width.
        assert!(
            seen[0].0 <= 60 && seen[0].1 >= 330 && seen[0].1 <= 400,
            "{seen:?}"
        );
        assert!(seen[1].1 > seen[0].1 && seen[1].0 > seen[0].0, "{seen:?}");
        assert_eq!(seen[2], (1280, 720), "after the opening nothing is covered");
    }

    #[test]
    fn the_scale_up_grows_from_a_small_box_in_the_middle_to_the_whole_frame_and_the_rest_is_untouched(
    ) {
        let up = open(OpeningKind::ScaleUp, 0.8, 0.3, 0.3);
        let graph = opening(&up, (0, 0, 720, 1280), small(), 75, None, "raw", "out").unwrap();
        let Some(seen) = lit(&graph, &[0, 1, 10, 21, 22, 60], 640) else {
            return;
        };
        assert_eq!(seen[0].0, 0);
        assert!(
            (seen[1].0 as f64 - 0.3 * 1280.0).abs() <= 8.0
                && (seen[1].1 as f64 - 0.3 * 720.0).abs() <= 8.0,
            "{seen:?}"
        );
        assert!(seen[2].0 > seen[1].0 && seen[3].0 >= seen[2].0);
        assert_eq!(
            seen[4],
            (1280, 720),
            "from the frame after the opening the whole picture is shown"
        );
        assert_eq!(seen[5], (1280, 720));
    }

    #[test]
    fn every_source_of_the_vertical_open_is_as_long_as_the_picture_not_as_long_as_the_opening() {
        // Boxes that end seconds into a long clip, long before the picture does, left ffmpeg waiting at the end of a 45 second clip.
        let graph = opening(
            &open(OpeningKind::VerticalOpen, 1.766, 0.033, 1.0),
            (0, 656, 1080, 608),
            canvas(),
            1353,
            None,
            "a",
            "b",
        )
        .unwrap()
        .join(";");
        let ends: Vec<&str> = graph
            .split("trim=end_frame=")
            .skip(1)
            .map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next().unwrap())
            .collect();
        assert_eq!(ends, ["1353"], "{graph}");
        // And with a background to show, the opening is made on the head of the clip only (cut off, merged with the background through the mask and joined to the
        // rest): every source of it is as long as that head, which is the stretch it goes with, and the rest of the clip passes through untouched.
        let behind = Background::Colour {
            colour: "#1f3a5f".into(),
        };
        let graph = opening(
            &open(OpeningKind::VerticalOpen, 1.766, 0.033, 1.0),
            (0, 656, 1080, 608),
            canvas(),
            1353,
            Some(&behind),
            "a",
            "b",
        )
        .unwrap()
        .join(";");
        let ends: Vec<&str> = graph
            .split("trim=end_frame=")
            .skip(1)
            .map(|rest| rest.split(|c: char| !c.is_ascii_digit()).next().unwrap())
            .collect();
        assert!(
            ends.len() >= 4
                && ends.iter().all(|end| *end == ends[0])
                && ends[0].parse::<i64>().unwrap() < 100,
            "{graph}"
        );
        assert!(
            graph.contains("trim=start_frame=") && graph.contains("concat=n=2:v=1:a=0[b]"),
            "{graph}"
        );
        assert!(
            graph.contains("color=c=0x1f3a5f:s=1080x1920:r=30") && graph.contains("maskedmerge"),
            "{graph}"
        );
    }

    /// The red, green and blue of the pixel `(x, y)` of frame `n` of `graph` (from `[raw]`, white, to `[out]`), 720 x 1280 at 25 frames a second.
    fn pixel(graph: &[String], n: usize, (x, y): (usize, usize)) -> Option<[u8; 3]> {
        let ffmpeg = crate::intake::media::tool("ffmpeg").ok()?;
        let out = std::process::Command::new(ffmpeg)
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=white:s=720x1280:r=25:d=3",
            ])
            .args([
                "-filter_complex",
                &format!("[0:v]format=yuv420p[raw];{}", graph.join(";")),
            ])
            .args(["-map", "[out]", "-pix_fmt", "rgb24", "-f", "rawvideo", "-"])
            .output()
            .ok()?;
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let at = n * 720 * 1280 * 3 + (y * 720 + x) * 3;
        Some([out.stdout[at], out.stdout[at + 1], out.stdout[at + 2]])
    }

    #[test]
    fn over_a_colour_or_a_gradient_the_opening_uncovers_the_picture_with_the_background_round_it_not_black(
    ) {
        let open = open(OpeningKind::VerticalOpen, 1.0, 0.1, 1.0);
        let near = |found: [u8; 3], wanted: [u8; 3]| {
            found.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 6)
        };
        let colour = Background::Colour {
            colour: "#2040c0".into(),
        };
        let graph = opening(
            &open,
            (0, 200, 720, 400),
            small(),
            75,
            Some(&colour),
            "raw",
            "out",
        )
        .unwrap();
        // The first frame is the colour everywhere (the picture has not come in yet); then the band of the picture is white in the middle, the colour above it
        // and below it; and after the opening it is all picture.
        let Some(first) = pixel(&graph, 0, (10, 10)) else {
            return;
        };
        assert!(near(first, [0x20, 0x40, 0xc0]), "{first:?}");
        assert!(near(
            pixel(&graph, 0, (360, 400)).unwrap(),
            [0x20, 0x40, 0xc0]
        ));
        assert!(
            near(pixel(&graph, 10, (360, 400)).unwrap(), [255, 255, 255]),
            "{:?}",
            pixel(&graph, 10, (360, 400))
        );
        assert!(
            near(pixel(&graph, 10, (360, 220)).unwrap(), [0x20, 0x40, 0xc0]),
            "above the band, inside the picture's rows"
        );
        assert!(
            near(pixel(&graph, 10, (360, 900)).unwrap(), [0x20, 0x40, 0xc0]),
            "below the picture"
        );
        assert!(
            near(pixel(&graph, 40, (360, 220)).unwrap(), [255, 255, 255]),
            "after the opening"
        );
        // A gradient is its own colour at each place: the corner it starts in is its first colour.
        let gradient = Background::Gradient {
            from: "#ff0000".into(),
            to: "#0000ff".into(),
        };
        let graph = opening(
            &open,
            (0, 200, 720, 400),
            small(),
            75,
            Some(&gradient),
            "raw",
            "out",
        )
        .unwrap();
        let top = pixel(&graph, 0, (2, 2)).unwrap();
        let bottom = pixel(&graph, 0, (717, 1277)).unwrap();
        assert!(
            top[0] > 230 && top[2] < 30 && bottom[2] > 230 && bottom[0] < 30,
            "{top:?} {bottom:?}"
        );
    }
}
