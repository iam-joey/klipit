//! Staging: pieces of the picture put on a frame that has something behind them, some with rounded corners, some in a ring.
//!
//! The export's layouts say where each piece goes. When the frame is plain black and the pieces are plain rectangles, `plan` places them
//! with `scale` and `pad`. Anything else comes here: a background of a colour, a gradient, the person's own picture or a blurred copy of the
//! video; a picture with rounded corners; a round window with a ring round it. One function takes a list of pieces, each a part of the source, a
//! rectangle on the frame and how round its corners are, and makes the filters that put them on the background. The blurred background is made
//! by [`blurred`], which the layout that blurs the picture uses too.

use std::path::Path;

use super::bound::end_frames;
use crate::clips::Background;

/// How a blurred background is made (the export settings' `blur`), and where the black under the picture starts, where the captions sit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Blur {
    pub shrink: u32,
    pub radius: u32,
    /// Where the black under the picture starts; `None` when the blurred copy fills the whole frame, behind everything.
    pub plain_from: Option<u32>,
}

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
    /// The piece is enlarged a lot (a person cut out of a wide shot): it is sharpened lightly after it is scaled.
    pub sharpen: bool,
    /// The label of the picture the piece is cut from, when it is not the stretch's own (the gameplay of a clip with 18+ parts that are blurred: the camera is
    /// cut from the picture as it is). The blurred background is made from it too.
    pub from: Option<String>,
}

/// A piece shown at more than this many times its size in the source is sharpened lightly: only the cut-outs of people in a wide shot go that far.
pub const SHARPEN_FROM: f64 = 2.75;
/// The light sharpening of such a piece (its brightness only).
pub const SHARPEN: &str = "unsharp=5:5:0.7:5:5:0.0";

/// The filters that make a blurred background out of a copy of the whole picture, from the picture to the frame: the middle of the picture in
/// the shape of the frame (`crop` is that shape as width and twice its height), made `shrunk` small, blurred, made `to` the frame's size again, and black
/// under the picture from `plain_from` down (with `None` the blurred copy fills the whole frame). The caller labels the ends.
pub fn blurred(
    crop: (u32, u32),
    shrunk: (u32, u32),
    radius: u32,
    to: (u32, u32),
    plain_from: Option<u32>,
) -> String {
    let floor = plain_from
        .map(|from| format!(",drawbox=x=0:y={from}:w=iw:h=ih-{from}:color=black:t=fill"))
        .unwrap_or_default();
    format!(
        "crop='min(iw,trunc(ih*{}/{})*2)':ih,scale={}:{}:flags=bilinear,boxblur={radius}:1,scale={}:{}:flags=bicubic{floor}",
        crop.0, crop.1, shrunk.0, shrunk.1, to.0, to.1
    )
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
    let full: String = if hex.len() == 3 {
        hex.chars().flat_map(|c| [c, c]).collect()
    } else {
        hex.to_string()
    };
    format!("0x{full}")
}

/// The red, green and blue (0 to 255) of a colour written `#rgb` or `#rrggbb`.
fn rgb(text: &str) -> (u32, u32, u32) {
    let full = colour(text);
    let part = |at: usize| u32::from_str_radix(&full[2 + at..4 + at], 16).unwrap_or(0);
    (part(0), part(2), part(4))
}

/// A path as a filter argument: its characters that mean something to a filter graph are escaped.
pub(super) fn filter_path(path: &str) -> String {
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
        "color=c=black:s={w}x{h}:r=1:d=1,format=gray,geq=lum='{}',loop=loop=-1:size=1,fps={},{},setpts=PTS-STARTPTS[{label}]",
        corner_mask(radius.min(w.min(h) / 2)),
        frame.fps_text,
        end_frames(frame.frames)
    )
}

/// The background, from nothing to `[{out}]`. `source` is the label of a copy of the whole picture for a blurred background.
fn background(
    out: &str,
    behind: &Background,
    blur: &Blur,
    source: Option<&str>,
    frame: &Frame,
) -> Vec<String> {
    let (w, h) = (frame.width, frame.height);
    let end = format!(
        "{},setpts=PTS-STARTPTS,format=yuv420p,setsar=1",
        end_frames(frame.frames)
    );
    match behind {
        Background::Black => vec![format!("color=c=black:s={w}x{h}:r={},{end}[{out}]", frame.fps_text)],
        Background::Colour { colour: text } => vec![format!("color=c={}:s={w}x{h}:r={},{end}[{out}]", colour(text), frame.fps_text)],
        Background::Gradient { from, to } => {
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
        // The picture is scaled and cropped once, before it is repeated: a large photo is not scaled again for every frame.
        Background::Image { file } => vec![format!(
            "movie=filename={},scale={w}:{h}:force_original_aspect_ratio=increase,crop={w}:{h},loop=loop=-1:size=1,setpts=N/({fps})/TB,fps={fps},{end}[{out}]",
            filter_path(file),
            fps = frame.fps_text
        )],
        Background::Blur => {
            let Some(source) = source else {
                return background(out, &Background::Black, blur, None, frame);
            };
            let shrink = blur.shrink.max(1);
            vec![format!("[{source}]{},setsar=1[{out}]", blurred((w, h * 2), ((w / shrink).max(2), (h / shrink).max(2)), blur.radius, (w, h), blur.plain_from))]
        }
    }
}

/// The background alone, as `frame.frames` frames from nothing to `[{out}]`: for a colour, a gradient or a picture of the person's own, which are what shows
/// round a picture. `None` for black and for a blurred copy, which are made from the picture itself (or are plain).
pub fn backdrop(out: &str, behind: &Background, frame: &Frame) -> Option<Vec<String>> {
    match behind {
        Background::Black | Background::Blur => None,
        _ => Some(background(
            out,
            behind,
            &Blur {
                shrink: 1,
                radius: 0,
                plain_from: None,
            },
            None,
            frame,
        )),
    }
}

/// The filters that put `pieces` on `behind` (`blur` says how a blurred one is made), from the label `[{input}]` (the stretch's picture) to
/// `[{output}]`. `n` makes the labels its own.
pub fn compose(
    n: usize,
    input: &str,
    output: &str,
    pieces: &[Piece],
    behind: &Background,
    blur: &Blur,
    frame: &Frame,
) -> Vec<String> {
    let blurs = matches!(behind, Background::Blur);
    let copies = pieces.len() + usize::from(blurs);
    let mut graph = Vec::new();
    let labels: Vec<String> = (0..copies).map(|k| format!("i{n}_{k}")).collect();
    // A picture is split once for the pieces that are cut from it: the stretch's own for most, another for the pieces that say so (the background is made from
    // that one when there is one: it is the picture with the 18+ parts blurred).
    let background_from = pieces
        .iter()
        .find_map(|piece| piece.from.as_deref())
        .unwrap_or(input);
    let sources: Vec<&str> = pieces
        .iter()
        .map(|piece| piece.from.as_deref().unwrap_or(input))
        .chain(blurs.then_some(background_from))
        .collect();
    let mut seen: Vec<&str> = Vec::new();
    for source in &sources {
        if seen.contains(source) {
            continue;
        }
        seen.push(source);
        let mine: Vec<&String> = sources
            .iter()
            .zip(&labels)
            .filter(|(from, _)| *from == source)
            .map(|(_, label)| label)
            .collect();
        graph.push(format!(
            "[{source}]split={}{}",
            mine.len(),
            mine.iter()
                .map(|label| format!("[{label}]"))
                .collect::<String>()
        ));
    }
    let canvas = format!("bg{n}");
    graph.extend(background(
        &canvas,
        behind,
        blur,
        blurs.then(|| labels[pieces.len()].as_str()),
        frame,
    ));
    let mut under = canvas;
    for (k, piece) in pieces.iter().enumerate() {
        let (x, y, w, h) = piece.at;
        let shown = format!("p{n}_{k}");
        let scaled = format!(
            "{},scale={w}:{h}:flags={}{}",
            piece.crop,
            frame.resize,
            if piece.sharpen {
                format!(",{SHARPEN}")
            } else {
                String::new()
            }
        );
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
            graph.push(mask(
                &format!("rm{n}_{k}"),
                (rw, rh),
                piece.radius + piece.ring,
                frame,
            ));
            graph.push(format!(
                "color=c=white:s={rw}x{rh}:r={},format=yuva420p,{},setpts=PTS-STARTPTS[rw{n}_{k}]",
                frame.fps_text,
                end_frames(frame.frames)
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
        let onto = if last {
            output.to_string()
        } else {
            format!("o{n}_{k}")
        };
        graph.push(format!(
            "[{under}][{shown}]overlay={x}:{y}:format=yuv420{}[{onto}]",
            if last { ",setsar=1" } else { "" }
        ));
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

    const BLUR: Blur = Blur {
        shrink: 10,
        radius: 3,
        plain_from: Some(1340),
    };

    fn frame() -> Frame<'static> {
        Frame {
            width: 1080,
            height: 1350,
            fps_text: "25",
            frames: 50,
            resize: "bicubic",
        }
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
        let piece = |radius| Piece {
            crop: "crop=100:50:0:0".into(),
            at: (54, 200, 972, 546),
            radius,
            ring: 0,
            sharpen: false,
            from: None,
        };
        let square = compose(
            0,
            "t0",
            "s0",
            &[piece(0)],
            &Background::Colour {
                colour: "#1f3a5f".into(),
            },
            &BLUR,
            &frame(),
        )
        .join(";");
        assert!(
            square.contains("color=c=0x1f3a5f:s=1080x1350:r=25")
                && square.contains("overlay=54:200")
                && !square.contains("geq"),
            "{square}"
        );
        let round = compose(
            0,
            "t0",
            "s0",
            &[piece(48)],
            &Background::Black,
            &BLUR,
            &frame(),
        )
        .join(";");
        assert!(
            round.contains("geq=lum=")
                && round.contains("loop=loop=-1:size=1")
                && round.contains("alphamerge"),
            "{round}"
        );
        assert!(round.ends_with("[s0]") || round.contains("[s0]"), "{round}");
    }

    #[test]
    fn a_window_has_a_ring_under_it_and_a_blurred_background_is_made_from_a_copy_of_the_picture() {
        let window = Piece {
            crop: "crop=300:300:0:0".into(),
            at: (680, 1000, 340, 340),
            radius: 170,
            ring: 8,
            sharpen: false,
            from: None,
        };
        let graph = compose(1, "t1", "s1", &[window], &Background::Blur, &BLUR, &frame()).join(";");
        assert!(
            graph.contains("split=2")
                && graph.contains("boxblur=3:1")
                && graph.contains("overlay=672:992"),
            "{graph}"
        );
        assert!(graph.contains("color=c=white:s=356x356"), "{graph}");
    }

    #[test]
    fn a_blurred_background_is_made_the_way_it_always_was() {
        let piece = Piece {
            crop: "crop=1:1:0:0".into(),
            at: (0, 0, 10, 10),
            radius: 0,
            ring: 0,
            sharpen: false,
            from: None,
        };
        let graph = compose(0, "t0", "s0", &[piece], &Background::Blur, &BLUR, &frame());
        assert_eq!(
            graph[1],
            "[i0_1]crop='min(iw,trunc(ih*1080/2700)*2)':ih,scale=108:135:flags=bilinear,boxblur=3:1,scale=1080:1350:flags=bicubic,drawbox=x=0:y=1340:w=iw:h=ih-1340:color=black:t=fill,setsar=1[bg0]"
        );
    }

    #[test]
    fn a_gradient_and_a_picture_of_the_persons_own_are_backgrounds_too() {
        let piece = Piece {
            crop: "crop=1:1:0:0".into(),
            at: (0, 0, 10, 10),
            radius: 0,
            ring: 0,
            sharpen: false,
            from: None,
        };
        let gradient = compose(
            0,
            "t0",
            "s0",
            &[piece.clone()],
            &Background::Gradient {
                from: "#2b1055".into(),
                to: "#7597de".into(),
            },
            &BLUR,
            &frame(),
        )
        .join(";");
        assert!(
            gradient.contains("geq=r='43+(117-43)*(X*1080+Y*1350)/(1080*1080+1350*1350)'"),
            "{gradient}"
        );
        let image = compose(
            0,
            "t0",
            "s0",
            &[piece],
            &Background::Image {
                file: "/my pics/a.jpg".into(),
            },
            &BLUR,
            &frame(),
        )
        .join(";");
        assert!(
            image.contains("movie=filename=/my\\\\ pics/a.jpg")
                && image.contains("force_original_aspect_ratio=increase,crop=1080:1350"),
            "{image}"
        );
        // Scaled and cropped once, then repeated; not scaled again for every frame.
        assert!(
            image.find("crop=1080:1350").unwrap() < image.find("loop=loop=-1").unwrap(),
            "{image}"
        );
    }
}
