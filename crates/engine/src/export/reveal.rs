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

use super::size::Size;
use crate::clips::{Ease, EndCard, Opening, OpeningKind, Shape};

/// The frame the filters are for.
#[derive(Clone, Copy)]
pub struct Canvas<'a> {
    pub size: Size,
    pub shape: Shape,
    pub fps: f64,
    /// The frame rate as ffmpeg is told it (`30000/1001` for 29.97).
    pub fps_text: &'a str,
}

impl Canvas<'_> {
    fn width(&self) -> u32 {
        self.size.width()
    }

    fn height(&self) -> u32 {
        self.size.frame_height(self.shape)
    }

    /// A black frame, as many frames long as `seconds` (and at least one).
    fn black(&self, seconds: f64) -> String {
        format!(
            "color=c=black:s={}x{}:r={},format=yuv420p,setsar=1,trim=end_frame={}",
            self.width(),
            self.height(),
            self.fps_text,
            self.frames(seconds).max(1)
        )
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
    format!("if(lt(t,{:.4}),0,{start:.4}+(1-{start:.4})*{})", open.lead, progress(open))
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
pub fn opening(open: &Opening, area: Area, canvas: Canvas, input: &str, output: &str) -> Option<Vec<String>> {
    match open.kind {
        OpeningKind::VerticalOpen => Some(vertical_open(open, area, canvas, input, output)),
        OpeningKind::ScaleUp => Some(scale_up(open, canvas, input, output)),
        OpeningKind::FadeUp => None,
    }
}

fn vertical_open(open: &Opening, (x, y, w, h): Area, canvas: Canvas, input: &str, output: &str) -> Vec<String> {
    let (width, height) = (f64::from(canvas.width()), f64::from(canvas.height()));
    let (cx, cy) = (f64::from(x) + f64::from(w) / 2.0, f64::from(y) + f64::from(h) / 2.0);
    // The band's half height and half width, as they are at the frame being drawn.
    let (half_h, half_w) = (
        format!("({}/2)", scaled(f64::from(h), &share(open, open.start_height))),
        format!("({}/2)", scaled(f64::from(w), &share(open, open.start_width))),
    );
    let sides = open.start_width < 1.0;
    let boxes = if sides { 4 } else { 2 };
    let until = open.lead + open.seconds + 0.001;
    let enable = format!("enable='lt(t,{until:.4})'");
    let mut graph = vec![format!(
        "{},split={boxes}{}",
        canvas.black(until + 0.5),
        (0..boxes).map(|n| format!("[k{n}]")).collect::<String>()
    )];
    // Each box is a whole black frame sliding off the band: above it, below it, and (for a band that is narrower than the picture) beside it.
    let moves = [
        ("0".to_string(), format!("{cy:.2}-{half_h}-{height}")),
        ("0".to_string(), format!("{cy:.2}+{half_h}")),
        (format!("{cx:.2}-{half_w}-{width}"), "0".to_string()),
        (format!("{cx:.2}+{half_w}"), "0".to_string()),
    ];
    let mut last = input.to_string();
    for (n, (bx, by)) in moves.iter().take(boxes).enumerate() {
        let out = if n + 1 == boxes { output.to_string() } else { format!("{output}{n}") };
        graph.push(format!("[{last}][k{n}]overlay=x='{bx}':y='{by}':eof_action=pass:{enable}[{out}]"));
        last = out;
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
    let (w, h) = (share(open, open.start_width), share(open, open.start_height));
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
        content,
    });
    let chain = fades(fade_up, fade_out, 0.0, seconds, seconds);
    (!chain.is_empty() || card.is_some()).then(|| Tail {
        chain,
        card,
        fade_up,
        fade_out,
    })
}

/// The fades on a stretch of a clip that is `clip_seconds` long: the stretch starts `shift` seconds into it and is `length` long, and the
/// filters are on the stretch's own clock. Only a fade that reaches the stretch is in them.
fn fades(
    fade_up: Option<f64>,
    fade_out: Option<f64>,
    shift: f64,
    length: f64,
    clip_seconds: f64,
) -> String {
    let mut chain = Vec::new();
    if let Some(d) = fade_up.filter(|d| shift < *d) {
        let st = if shift == 0.0 {
            "0".to_string()
        } else {
            format!("{:.4}", 0.0 - shift)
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
    /// The fades of the stretch that starts `shift` seconds into the clip and is `length` long, on its own clock, with no card.
    pub fn within(&self, shift: f64, length: f64, clip_seconds: f64) -> Tail {
        Tail {
            chain: fades(self.fade_up, self.fade_out, shift, length, clip_seconds),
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
pub fn finish(tail: &Tail, canvas: Canvas, input: &str, output: &str, image: Option<usize>, matrix: &str) -> Vec<String> {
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
                Content::Text(_) if canvas.size == Size::default() => String::new(),
                Content::Text(_) => format!("format=gbrap,premultiply=inplace=1,scale={width}:{height}:flags=lanczos,unpremultiply=inplace=1,"),
                Content::Logo(_) => format!("scale=w='min(iw,{})':h='min(ih,{})':force_original_aspect_ratio=decrease:flags=lanczos,", f64::from(width) * 0.7, f64::from(height) * 0.4),
            };
            let fade = if card.fade_in > 0.0 { format!(",fade=t=in:st=0:d={:.4}:alpha=1", card.fade_in) } else { String::new() };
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
        let steps: Vec<f64> = (1..5).map(|n| share_at(&novxy, 0.033 + 0.4 * f64::from(n)).0).collect();
        let gaps: Vec<f64> = steps.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(gaps.windows(2).all(|pair| (pair[0] - pair[1]).abs() < 1e-9), "{gaps:?}");
        // glazemind's squashed box widens as it grows.
        let glaze = open(OpeningKind::VerticalOpen, 1.849, 0.04, 0.45);
        assert_eq!(share_at(&glaze, 0.033), (0.04, 0.45));
        assert_eq!(share_at(&glaze, 2.0), (1.0, 1.0));
    }

    #[test]
    fn the_vertical_open_is_two_boxes_for_a_band_as_wide_as_the_picture_and_four_for_a_narrow_one() {
        let area = (0, 656, 1080, 608);
        let graph = opening(&open(OpeningKind::VerticalOpen, 1.766, 0.033, 1.0), area, canvas(), "a", "b").unwrap();
        let text = graph.join(";");
        assert_eq!(text.matches("overlay=").count(), 2, "{text}");
        assert!(text.starts_with("color=c=black:s=1080x1920:r=30,"), "{text}");
        assert!(text.contains("split=2[k0][k1]"), "{text}");
        // Only for the opening's own time.
        assert!(text.contains("enable='lt(t,1.8000)'"), "{text}");
        // The band's middle is the picture's middle: 656 + 304.
        assert!(text.contains("y='960.00-"), "{text}");
        let narrow = opening(&open(OpeningKind::VerticalOpen, 1.849, 0.04, 0.45), area, canvas(), "a", "b").unwrap().join(";");
        assert_eq!(narrow.matches("overlay=").count(), 4, "{narrow}");
        assert!(narrow.contains("split=4[k0][k1][k2][k3]"));
        assert!(narrow.ends_with("[b]"));
    }

    #[test]
    fn the_scale_up_scales_only_the_first_frames_and_joins_the_rest_on() {
        let graph = opening(&open(OpeningKind::ScaleUp, 0.5, 0.3, 0.3), (0, 0, 1080, 1920), canvas(), "a", "b").unwrap().join(";");
        // 0.033 + 0.5 seconds is 16 frames at 30 a second.
        assert!(graph.contains("trim=end_frame=16"), "{graph}");
        assert!(graph.contains("trim=start_frame=16"), "{graph}");
        assert!(graph.contains("eval=frame"), "{graph}");
        assert!(graph.contains("concat=n=2:v=1:a=0[b]"), "{graph}");
        assert!(opening(&open(OpeningKind::FadeUp, 0.5, 1.0, 1.0), (0, 0, 1, 1), canvas(), "a", "b").is_none());
    }

    #[test]
    fn the_tail_fades_and_joins_a_card_of_whole_frames() {
        let card = EndCard {
            seconds: 1.85,
            text: Some("@clipkit".into()),
            image: None,
            colour: None,
            fade_in: 0.333,
        };
        let made = tail(Some(0.5), Some(0.3), Some((&card, Some(Content::Text("/x/endcard.png".into())))), 10.0, canvas()).unwrap();
        assert_eq!(made.chain, "fade=t=in:st=0:d=0.5000:color=black,fade=t=out:st=9.7000:d=0.3000:color=black");
        assert_eq!(made.card_frames(), 56);
        let graph = finish(&made, canvas(), "comp", "vout", Some(3), "bt709").join(";");
        assert!(graph.contains("[3:v]fps=30,format=rgba,"), "{graph}");
        assert!(graph.contains("fade=t=in:st=0:d=0.3330:alpha=1"), "{graph}");
        assert!(graph.contains("trim=end_frame=56"), "{graph}");
        assert!(graph.ends_with("[voutf][voutc]concat=n=2:v=1:a=0[vout]"), "{graph}");
        // A hard cut to black has no picture on it, and a static card no fade.
        let plain = EndCard { seconds: 0.5, text: None, image: None, colour: None, fade_in: 0.0 };
        let black = tail(None, None, Some((&plain, None)), 10.0, canvas()).unwrap();
        let graph = finish(&black, canvas(), "comp", "vout", None, "bt709").join(";");
        assert_eq!(graph, "color=c=black:s=1080x1920:r=30,format=yuv420p,setsar=1,trim=end_frame=15[voutc];[comp][voutc]concat=n=2:v=1:a=0[vout]");
        // Fades alone end with the output's own name; nothing at all is no tail.
        let fades = tail(None, Some(0.4), None, 10.0, canvas()).unwrap();
        assert_eq!(finish(&fades, canvas(), "comp", "vout", None, "bt709"), ["[comp]fade=t=out:st=9.6000:d=0.4000:color=black,format=yuv420p[vout]"]);
        assert!(tail(None, None, None, 10.0, canvas()).is_none());
    }

    /// Runs `graph` (from `[raw]` to `[out]`) on 3 seconds of white at 25 frames a second, 720 x 1280, and says how many rows of each of the frames
    /// `at` are lit (not black), and how many columns of `row`. `None` when this Mac has no ffmpeg.
    fn lit(graph: &[String], at: &[usize], row: usize) -> Option<Vec<(usize, usize)>> {
        let ffmpeg = crate::intake::media::tool("ffmpeg").ok()?;
        let out = std::process::Command::new(ffmpeg)
            .args(["-v", "error", "-f", "lavfi", "-i", "color=c=white:s=720x1280:r=25:d=3"])
            .args(["-filter_complex", &format!("[0:v]format=yuv420p[raw];{}", graph.join(";"))])
            .args(["-map", "[out]", "-pix_fmt", "gray", "-f", "rawvideo", "-"])
            .output()
            .ok()?;
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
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
        Canvas { size: Size::P720, shape: Shape::Tall, fps: 25.0, fps_text: "25" }
    }

    #[test]
    fn the_vertical_open_really_is_black_then_a_thin_band_then_a_linear_growth_to_the_full_height() {
        let novxy = open(OpeningKind::VerticalOpen, 1.766, 0.033, 1.0);
        let graph = opening(&novxy, (0, 0, 720, 1280), small(), "raw", "out").unwrap();
        // Frames at 0, 0.04, 1.0, 1.4 and 2.0 seconds.
        let Some(seen) = lit(&graph, &[0, 1, 25, 35, 50], 640) else { return };
        assert_eq!(seen[0].0, 0, "the first frame is black");
        for (n, (rows, columns)) in [1usize, 25, 35].into_iter().zip(&seen[1..4]) {
            let expected = share_at(&novxy, n as f64 / 25.0).0 * 1280.0;
            assert!((*rows as f64 - expected).abs() <= 4.0, "frame {n}: {rows} rows lit, {expected} expected");
            assert_eq!(*columns, 720);
        }
        assert_eq!(seen[4].0, 1280);
        // Straight: the same time between frames is the same growth.
        assert!(((seen[3].0 - seen[2].0) as f64 - 0.4 / 1.766 * 0.967 * 1280.0).abs() <= 6.0);
    }

    #[test]
    fn a_band_of_a_picture_in_the_middle_of_the_frame_opens_about_its_own_middle_and_a_narrow_one_widens() {
        // A picture 400 rows tall, 200 from the top: the band is centred on row 400 and stays inside the picture's rows.
        let open = open(OpeningKind::VerticalOpen, 1.0, 0.1, 0.5);
        let graph = opening(&open, (0, 200, 720, 400), small(), "raw", "out").unwrap();
        let Some(seen) = lit(&graph, &[2, 13, 40], 400) else { return };
        // At 0.08 s: 10% + a little of 400 rows and half the width.
        assert!(seen[0].0 <= 60 && seen[0].1 >= 330 && seen[0].1 <= 400, "{seen:?}");
        assert!(seen[1].1 > seen[0].1 && seen[1].0 > seen[0].0, "{seen:?}");
        assert_eq!(seen[2], (1280, 720), "after the opening nothing is covered");
    }

    #[test]
    fn the_scale_up_grows_from_a_small_box_in_the_middle_to_the_whole_frame_and_the_rest_is_untouched() {
        let up = open(OpeningKind::ScaleUp, 0.8, 0.3, 0.3);
        let graph = opening(&up, (0, 0, 720, 1280), small(), "raw", "out").unwrap();
        let Some(seen) = lit(&graph, &[0, 1, 10, 21, 22, 60], 640) else { return };
        assert_eq!(seen[0].0, 0);
        assert!((seen[1].0 as f64 - 0.3 * 1280.0).abs() <= 8.0 && (seen[1].1 as f64 - 0.3 * 720.0).abs() <= 8.0, "{seen:?}");
        assert!(seen[2].0 > seen[1].0 && seen[3].0 >= seen[2].0);
        assert_eq!(seen[4], (1280, 720), "from the frame after the opening the whole picture is shown");
        assert_eq!(seen[5], (1280, 720));
    }
}
