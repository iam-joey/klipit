//! Staging: pieces of the picture put on a frame that has something behind them, some with rounded corners, some in a ring.
//!
//! The export's layouts say where each piece goes. When the frame is plain black and the pieces are plain rectangles, `plan` places them
//! with `scale` and `pad`, as it always did. Anything else comes here: a background of a colour, a gradient, the person's own picture or a
//! blurred copy of the video; a picture with rounded corners (a card); a round window with a ring round it. One function takes a list of
//! pieces, each a part of the source, a rectangle on the frame and how round its corners are, and makes the filters that put them on the
//! background, so that a card for a post or a news banner later is only another list of pieces.

use std::path::Path;

use crate::clips::Background;

/// One piece of the picture: where it comes from, where it goes on the frame (its pixels), how round its corners are and the ring round it.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    /// The part of the source that is shown: a `crop` filter.
    pub crop: String,
    /// Its place on the frame: left, top, width, height.
    pub at: (u32, u32, u32, u32),
    /// How round its corners are, in pixels; half its width makes it a circle. 0 for square corners.
    pub radius: u32,
    /// The width of the white ring round it; 0 for none.
    pub ring: u32,
}

/// What is behind the pieces.
#[derive(Debug, Clone, PartialEq)]
pub enum Behind {
    Black,
    Colour(String),
    Gradient(String, String),
    /// The person's own picture, scaled to cover the frame.
    Image(String),
    /// A blurred copy of the video, as the settings blur it (`shrink` and `radius`); black from `plain_from` down, where the captions sit.
    Blur { shrink: u32, radius: u32, plain_from: u32 },
}

impl Behind {
    /// What a clip's `recipe.bg` says; `None` when the layout's own is to be used.
    pub fn of(background: Option<&Background>, shrink: u32, radius: u32, plain_from: u32) -> Option<Self> {
        Some(match background? {
            Background::Black => Behind::Black,
            Background::Blur => Behind::Blur { shrink, radius, plain_from },
            Background::Colour { colour } => Behind::Colour(colour.clone()),
            Background::Gradient { from, to } => Behind::Gradient(from.clone(), to.clone()),
            Background::Image { file } => Behind::Image(file.clone()),
        })
    }
}

/// The frame the pieces go on and the clock it runs on.
#[derive(Debug, Clone, Copy)]
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    /// The frame rate as ffmpeg is told it (`30000/1001`).
    pub fps_text: &'a str,
    /// How many frames the stretch has.
    pub frames: i64,
    /// How the pieces are scaled (`lanczos+accurate_rnd+full_chroma_int`).
    pub resize: &'a str,
}

/// `0xrrggbb` for a colour written `#rgb` or `#rrggbb`, which is how ffmpeg is told it.
fn colour(text: &str) -> String {
    let hex = text.trim_start_matches('#');
    let full: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.to_string() };
    format!("0x{full}")
}

/// The red, green and blue (0 to 255) of a colour written `#rgb` or `#rrggbb`.
fn rgb(text: &str) -> (u32, u32, u32) {
    let full = colour(text);
    let part = |at: usize| u32::from_str_radix(&full[2 + at..4 + at], 16).unwrap_or(0);
    (part(0), part(2), part(4))
}

/// A path as a filter argument: its characters that mean something to a filter graph are escaped.
fn filter_path(path: &str) -> String {
    path.chars()
        .flat_map(|c| match c {
            '\\' | '\'' | ':' | ',' | '[' | ']' | ';' | '=' | ' ' => vec!['\\', '\\', c],
            c => vec![c],
        })
        .collect()
}

/// The soft edge of a rounded rectangle, as a brightness (255 inside, 0 outside, the edge pixel in between), for a `geq` over a
/// `w` x `h` picture with corners of `radius`.
fn corner_mask(radius: u32) -> String {
    format!(
        "255*clip(0.5-(hypot(max(abs(X-W/2+0.5)-(W/2-{radius}),0),max(abs(Y-H/2+0.5)-(H/2-{radius}),0))-{radius}),0,1)"
    )
}

/// A picture the size of a piece that is white where the piece shows and black where its rounded corners cut it away. The expression is
/// worked out for one frame only and that frame is repeated, which is a tenth of the work of working it out for every frame.
fn mask(label: &str, (w, h): (u32, u32), radius: u32, frame: &Frame) -> String {
    format!(
        "color=c=black:s={w}x{h}:r=1:d=1,format=gray,geq=lum='{}',loop=loop=-1:size=1,fps={},trim=end_frame={},setpts=PTS-STARTPTS[{label}]",
        corner_mask(radius.min(w.min(h) / 2)),
        frame.fps_text,
        frame.frames.max(1)
    )
}

/// The background, from nothing to `[{out}]`. `source` is the label of a copy of the whole picture for a blurred background.
fn background(out: &str, behind: &Behind, source: Option<&str>, frame: &Frame) -> Vec<String> {
    let (w, h) = (frame.width, frame.height);
    let end = format!("trim=end_frame={},setpts=PTS-STARTPTS,format=yuv420p,setsar=1", frame.frames.max(1));
    match behind {
        Behind::Black => vec![format!("color=c=black:s={w}x{h}:r={},{end}[{out}]", frame.fps_text)],
        Behind::Colour(text) => vec![format!("color=c={}:s={w}x{h}:r={},{end}[{out}]", colour(text), frame.fps_text)],
        Behind::Gradient(from, to) => {
            // From the top left to the bottom right: the colour at each pixel is the share of the way along that line, worked out for one
            // frame and repeated.
            let ((r0, g0, b0), (r1, g1, b1)) = (rgb(from), rgb(to));
            let along = format!("(X*{w}+Y*{h})/({w}*{w}+{h}*{h})");
            let channel = |from: u32, to: u32| format!("{from}+({to}-{from})*{along}");
            vec![format!(
                "color=c=black:s={w}x{h}:r=1:d=1,format=gbrp,geq=r='{}':g='{}':b='{}',loop=loop=-1:size=1,fps={},{end}[{out}]",
                channel(r0, r1),
                channel(g0, g1),
                channel(b0, b1),
                frame.fps_text
            )]
        }
        Behind::Image(file) => vec![format!(
            "movie=filename={},loop=loop=-1:size=1,setpts=N/({fps})/TB,scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},fps={fps},{end}[{out}]",
            filter_path(file),
            fps = frame.fps_text
        )],
        Behind::Blur { shrink, radius, plain_from } => {
            let Some(source) = source else {
                return background(out, &Behind::Black, None, frame);
            };
            // The picture's middle in the shape of the frame, made small, blurred and made big again; black under the picture, where the captions are.
            let (num, den) = (w, h * 2);
            vec![format!(
                "[{source}]crop='min(iw,trunc(ih*{num}/{den})*2)':ih,scale={}:{}:flags=bilinear,boxblur={radius}:1,scale={w}:{h}:flags=bicubic,drawbox=x=0:y={plain_from}:w=iw:h=ih-{plain_from}:color=black:t=fill,setsar=1[{out}]",
                (w / (*shrink).max(1)).max(2),
                (h / (*shrink).max(1)).max(2)
            )]
        }
    }
}

/// The filters that put `pieces` on `behind`, from the label `[{input}]` (the stretch's picture) to `[{output}]`. `n` makes the labels its own.
pub fn compose(n: usize, input: &str, output: &str, pieces: &[Piece], behind: &Behind, frame: &Frame) -> Vec<String> {
    let blurs = matches!(behind, Behind::Blur { .. });
    let copies = pieces.len() + usize::from(blurs);
    let mut graph = Vec::new();
    let labels: Vec<String> = (0..copies).map(|k| format!("i{n}_{k}")).collect();
    graph.push(format!(
        "[{input}]split={copies}{}",
        labels.iter().map(|label| format!("[{label}]")).collect::<String>()
    ));
    let canvas = format!("bg{n}");
    graph.extend(background(&canvas, behind, blurs.then(|| labels[pieces.len()].as_str()), frame));
    let mut under = canvas;
    for (k, piece) in pieces.iter().enumerate() {
        let (x, y, w, h) = piece.at;
        let shown = format!("p{n}_{k}");
        let scaled = format!("{},scale={w}:{h}:flags={}", piece.crop, frame.resize);
        if piece.radius == 0 {
            graph.push(format!("[{}]{scaled},setsar=1[{shown}]", labels[k]));
        } else {
            graph.push(format!("[{}]{scaled},format=yuva420p[r{n}_{k}]", labels[k]));
            graph.push(mask(&format!("m{n}_{k}"), (w, h), piece.radius, frame));
            graph.push(format!("[r{n}_{k}][m{n}_{k}]alphamerge[{shown}]"));
        }
        // A ring is a white disc a little bigger than the piece, under it.
        if piece.ring > 0 {
            let (rw, rh) = (w + 2 * piece.ring, h + 2 * piece.ring);
            graph.push(mask(&format!("rm{n}_{k}"), (rw, rh), piece.radius + piece.ring, frame));
            graph.push(format!(
                "color=c=white:s={rw}x{rh}:r={},format=yuva420p,trim=end_frame={},setpts=PTS-STARTPTS[rw{n}_{k}]",
                frame.fps_text,
                frame.frames.max(1)
            ));
            graph.push(format!("[rw{n}_{k}][rm{n}_{k}]alphamerge[ring{n}_{k}]"));
            graph.push(format!(
                "[{under}][ring{n}_{k}]overlay={}:{}:format=yuv420[g{n}_{k}]",
                x.saturating_sub(piece.ring),
                y.saturating_sub(piece.ring)
            ));
            under = format!("g{n}_{k}");
        }
        let last = k + 1 == pieces.len();
        let onto = if last { output.to_string() } else { format!("o{n}_{k}") };
        graph.push(format!("[{under}][{shown}]overlay={x}:{y}:format=yuv420{}[{onto}]", if last { ",setsar=1" } else { "" }));
        under = onto;
    }
    graph
}

/// Whether `file` is something the filter graph can open as a background: it is checked here so that a missing picture is a plain problem
/// before the export starts, not an ffmpeg error halfway.
pub fn readable(file: &str) -> bool {
    Path::new(file).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame() -> Frame<'static> {
        Frame { width: 1080, height: 1350, fps_text: "25", frames: 50, resize: "bicubic" }
    }

    #[test]
    fn colours_are_told_to_ffmpeg_in_full() {
        assert_eq!(colour("#1f3a5f"), "0x1f3a5f");
        assert_eq!(colour("#fa0"), "0xffaa00");
    }

    #[test]
    fn a_path_has_what_a_filter_graph_reads_as_its_own_escaped() {
        assert_eq!(filter_path("/a b/c:d.jpg"), "/a\\\\ b/c\\\\:d.jpg");
    }

    #[test]
    fn a_square_piece_goes_on_a_colour_and_a_rounded_one_is_cut_by_a_mask_worked_out_once() {
        let piece = |radius| Piece { crop: "crop=100:50:0:0".into(), at: (54, 200, 972, 546), radius, ring: 0 };
        let square = compose(0, "t0", "s0", &[piece(0)], &Behind::Colour("#1f3a5f".into()), &frame()).join(";");
        assert!(square.contains("color=c=0x1f3a5f:s=1080x1350:r=25") && square.contains("overlay=54:200") && !square.contains("geq"), "{square}");
        let round = compose(0, "t0", "s0", &[piece(48)], &Behind::Black, &frame()).join(";");
        assert!(round.contains("geq=lum=") && round.contains("loop=loop=-1:size=1") && round.contains("alphamerge"), "{round}");
        assert!(round.ends_with("[s0]") || round.contains("[s0]"), "{round}");
    }

    #[test]
    fn a_window_has_a_ring_under_it_and_a_blurred_background_is_made_from_a_copy_of_the_picture() {
        let window = Piece { crop: "crop=300:300:0:0".into(), at: (680, 1000, 340, 340), radius: 170, ring: 8 };
        let graph = compose(1, "t1", "s1", &[window], &Behind::Blur { shrink: 10, radius: 3, plain_from: 1340 }, &frame()).join(";");
        assert!(graph.contains("split=2") && graph.contains("boxblur=3:1") && graph.contains("overlay=672:992"), "{graph}");
        assert!(graph.contains("color=c=white:s=356x356"), "{graph}");
    }

    #[test]
    fn a_gradient_and_a_picture_of_the_persons_own_are_backgrounds_too() {
        let piece = Piece { crop: "crop=1:1:0:0".into(), at: (0, 0, 10, 10), radius: 0, ring: 0 };
        let gradient = compose(0, "t0", "s0", &[piece.clone()], &Behind::Gradient("#2b1055".into(), "#7597de".into()), &frame()).join(";");
        assert!(gradient.contains("geq=r='43+(117-43)*(X*1080+Y*1350)/(1080*1080+1350*1350)'"), "{gradient}");
        let image = compose(0, "t0", "s0", &[piece], &Behind::Image("/my pics/a.jpg".into()), &frame()).join(";");
        assert!(image.contains("movie=filename=/my\\\\ pics/a.jpg") && image.contains("force_original_aspect_ratio=increase,crop=1080:1350"), "{image}");
    }
}
