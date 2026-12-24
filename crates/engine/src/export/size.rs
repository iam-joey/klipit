//! The sizes a clip can be exported at, and which of them a video supports.
//!
//! Layouts are planned on a 1080 x 1920 frame and the caption pictures are drawn on it; a size is that frame scaled at
//! render time (the crops are in pixels of the video, so the same plan fits every size). A size is offered only when the
//! video's picture is big enough to fill it without being blown up, judged by its shorter side: a 1080p video offers 720p
//! and 1080p, a 1440p one offers 720p and 1080p, a 720p one offers 720p only. 4K is the exception: the captions, title and every other
//! graphic are drawn at the size of the frame, so it is worth having whenever the video can fill 1080p, even though the video's own
//! picture is then only as sharp as the original (see [`Size::picture_fills`]).

use anyhow::Result;

use super::Mode;
use crate::clips::Shape;
use crate::intake::{VideoInfo, Want};
use crate::problem::{Code, Problem};

/// A picture a few pixels short of a size (a 1920 x 1038 "1080p" with its black bars cut off) still counts as that size.
const SLACK: f64 = 0.95;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Size {
    /// 540 x 960: only for the quick look while editing (see `preview`); it is not a size to export at, so [`ALL`] leaves it out.
    P540,
    /// 720 x 1280.
    P720,
    /// 1080 x 1920: the size clips were made at before there was a choice.
    #[default]
    P1080,
    /// 2160 x 3840.
    P2160,
}

pub const ALL: [Size; 3] = [Size::P720, Size::P1080, Size::P2160];

impl Size {
    /// The width of the vertical frame, which is also the tallest picture that is worth downloading for it.
    pub fn width(self) -> u32 {
        match self {
            Size::P540 => 540,
            Size::P720 => 720,
            Size::P1080 => 1080,
            Size::P2160 => 2160,
        }
    }

    pub fn height(self) -> u32 {
        self.width() / 9 * 16
    }

    /// How tall a frame of this width is in `shape` (9:16, 1:1 or 4:5): the shape's height at 1080 wide, scaled, and even, since a video's colours
    /// are halved.
    pub fn frame_height(self, shape: Shape) -> u32 {
        (self.width() * shape.height() / Size::P1080.width() + 1) & !1
    }

    /// How it is written for people: 720p, 1080p, 4K.
    pub fn label(self) -> &'static str {
        match self {
            Size::P540 => "540p",
            Size::P720 => "720p",
            Size::P1080 => "1080p",
            Size::P2160 => "4K",
        }
    }

    /// How many times as wide as the 1080 frame the plans are made on.
    pub fn scale(self) -> f64 {
        f64::from(self.width()) / 1080.0
    }

    /// Reads `720`, `1080`, `2160`, with or without a `p`, or `4k`.
    pub fn parse(text: &str) -> Result<Self> {
        let lower = text.trim().to_lowercase();
        let number = lower.strip_suffix('p').unwrap_or(&lower);
        ALL.into_iter()
            .find(|size| {
                number == "4k" && *size == Size::P2160 || number.parse() == Ok(size.width())
            })
            .ok_or_else(|| {
                Problem::new(Code::BadInput, format!("\"{text}\" is not an export size."))
                    .fix("Use 720, 1080 or 2160 (4K).")
                    .into()
            })
    }

    /// Reads a size for the quick look: those of [`Size::parse`], and `540`.
    pub fn parse_look(text: &str) -> Result<Self> {
        let lower = text.trim().to_lowercase();
        if lower.strip_suffix('p').unwrap_or(&lower) == "540" {
            return Ok(Size::P540);
        }
        Self::parse(text).map_err(|_| {
            Problem::new(
                Code::BadInput,
                format!("\"{text}\" is not a size for the quick look."),
            )
            .fix("Use 540, 720 or 1080.")
            .into()
        })
    }

    /// Whether this is a size above the usual 1080: 4K, whose captions are drawn at the size of the frame and whose file is made by the 4K recipe (see
    /// [`draws_own_captions`]), and which is offered to videos that do not fill it.
    pub fn is_big(self) -> bool {
        self.width() > Size::P1080.width()
    }

    /// Whether a picture of this many pixels fills the size without being blown up.
    pub fn picture_fills(self, width: u32, height: u32) -> bool {
        f64::from(width.min(height)) >= f64::from(self.width()) * SLACK
    }

    /// Whether a video with a picture of this many pixels can be exported at this size: it must fill it, except at 4K, which is offered to every
    /// video that fills 1080p (what is sharper there is what the clips draw, not the video).
    pub fn is_offered(self, width: u32, height: u32) -> bool {
        match self {
            Size::P540 | Size::P720 => true,
            size if size.is_big() => Size::P1080.picture_fills(width, height),
            size => size.picture_fills(width, height),
        }
    }

    /// What goes after a clip's name in its file name: nothing for the usual size.
    pub fn name_suffix(self) -> String {
        if self == Size::default() {
            String::new()
        } else {
            format!(" ({})", self.label())
        }
    }
}

/// Whether an export of `mode` at `size` draws its own caption pictures at the size of the frame (not enlarged from 1080) and is made by the 4K recipe: only a
/// final export at a big size. A draft or a preview at any size is made as it always was.
pub fn draws_own_captions(mode: Mode, size: Size) -> bool {
    mode == Mode::Final && size.is_big()
}

/// The widths of the pictures a site offers for a video, from its 1080p one up (a 16:9 picture of 1080, 1440, 2160 or 4320 rows).
const SITE_WIDTHS: [f64; 4] = [1920.0, 2560.0, 3840.0, 7680.0];

/// How tall a picture to download for a frame `frame_width` wide (the size's width), judged by the video's own size.
///
/// Usually just that tall: the cap is on the picture's rows, a 16:9 video comes at 1080 rows for the usual size, and the clips'
/// work is no better for more pixels. A wide video (2.39:1 films, 21:9) is different: a site scales every copy down to a width,
/// so the 1080p copy of a 3840 x 1608 trailer is 1920 x 804, and it is H.264 while the tall enough 2560 x 1072 one is not. What
/// the clips need is rows (the crop for the vertical frame is as tall as the picture), so then the smallest copy that has enough
/// rows is asked for, with a floor that keeps the short H.264 one from being taken. A video with nothing taller is asked for as
/// usual and comes as small as it is.
pub fn picture_for(info: &VideoInfo, frame_width: u32) -> Want {
    let (width, height) = (f64::from(info.width), f64::from(info.height));
    if width <= 0.0 || height <= 0.0 {
        return Want::up_to(frame_width);
    }
    // A frame wider than 1080 (4K) is asked for no taller than the video is: a 1080p video has nothing bigger to fetch, and asking for 2160 rows
    // would only make the parts fetched for 1080 look too small, and fetch them all again.
    let usual = Want::up_to(if frame_width > Size::P1080.width() {
        frame_width.min(info.height)
    } else {
        frame_width
    });
    let needed = (f64::from(frame_width) * SLACK).min(height).ceil();
    // Rows of the copy the usual ask gets: a site scales a picture to 16:9 of the cap wide, and does not enlarge.
    let usual_rows = height * (f64::from(frame_width) * 16.0 / 9.0 / width).min(1.0);
    if usual_rows >= needed {
        return usual;
    }
    let rows = |site_width: f64| site_width.min(width) * height / width;
    let copy = SITE_WIDTHS
        .into_iter()
        .map(rows)
        .find(|rows| *rows >= needed)
        .unwrap_or(height);
    Want {
        // A little over, as the sites round their sizes to even numbers and a width of their own.
        max_height: ((copy * 1.02).ceil() as u32).min(info.height),
        min_height: needed as u32,
    }
}

/// The sizes a picture of this many pixels can be exported at, smallest first. The smallest is always there, so that a small video can be
/// exported at all.
pub fn fitting(width: u32, height: u32) -> Vec<Size> {
    ALL.into_iter()
        .filter(|size| size.is_offered(width, height))
        .collect()
}

/// The sizes this video can be exported at.
pub fn available(info: &VideoInfo) -> Vec<Size> {
    fitting(info.width, info.height)
}

/// The sizes this video can be exported at, for people to read: "720p, 1080p and 4K".
pub fn available_text(info: &VideoInfo) -> String {
    list(&available(info))
}

/// "720p, 1080p and 4K"
pub fn list(sizes: &[Size]) -> String {
    let names: Vec<&str> = sizes.iter().map(|size| size.label()).collect();
    match names.split_last() {
        Some((last, [])) => (*last).to_string(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// The size to export at: the one asked for, which must be one the video offers, or else the usual size, or the biggest
/// the video offers when it cannot do the usual one.
pub fn choose(info: &VideoInfo, wanted: Option<Size>) -> Result<Size> {
    let offered = available(info);
    match wanted {
        Some(size) if offered.contains(&size) => Ok(size),
        Some(size) => Err(Problem::new(
            Code::BadInput,
            format!(
                "This video cannot be exported at {} ({} x {}): its picture is {} x {}.",
                size.label(),
                size.width(),
                size.height(),
                info.width,
                info.height
            ),
        )
        .fix(format!("Sizes it can be exported at: {}.", list(&offered)))
        .into()),
        None if offered.contains(&Size::default()) => Ok(Size::default()),
        None => Ok(offered.last().copied().unwrap_or_default()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::Kind;

    #[test]
    fn a_square_and_a_4_5_frame_are_as_wide_as_the_size_and_even_tall() {
        let tall: Vec<u32> = [Size::P540, Size::P720, Size::P1080, Size::P2160]
            .iter()
            .map(|size| size.frame_height(Shape::Tall))
            .collect();
        assert_eq!(
            tall,
            [960, 1280, 1920, 3840],
            "9:16 is the height it always was"
        );
        assert_eq!(
            [Size::P720, Size::P1080, Size::P2160].map(|size| size.frame_height(Shape::Square)),
            [720, 1080, 2160]
        );
        assert_eq!(
            [Size::P540, Size::P720, Size::P1080, Size::P2160]
                .map(|size| size.frame_height(Shape::Portrait)),
            [676, 900, 1350, 2700]
        );
    }

    fn video(width: u32, height: u32) -> VideoInfo {
        VideoInfo {
            key: "k".into(),
            kind: Kind::Link,
            origin: "o".into(),
            title: "t".into(),
            channel: None,
            duration: 60.0,
            width,
            height,
            fps: 30.0,
            chapters: Vec::new(),
            has_captions: false,
            description: None,
            language: None,
        }
    }

    #[test]
    fn a_video_offers_the_sizes_its_picture_can_fill() {
        let offered = |width, height| available(&video(width, height));
        assert_eq!(offered(1280, 720), [Size::P720]);
        assert_eq!(offered(3840, 2160), ALL);
        // 4K is offered to every video that fills 1080p (the text and graphics are drawn at 4K; the video is as sharp as it is), though only
        // a 4K picture fills it. Odd sizes are judged by the shorter side; a few missing rows still count; a portrait video goes by its width.
        for (width, height) in [
            (1920, 1080),
            (2560, 1440),
            (1920, 1038),
            (4096, 2160),
            (1080, 1920),
        ] {
            assert_eq!(offered(width, height), ALL, "{width} x {height}");
        }
        assert!(!Size::P2160.picture_fills(1920, 1080) && !Size::P2160.picture_fills(2560, 1440));
        assert!(Size::P2160.picture_fills(3840, 2160) && Size::P1080.picture_fills(1920, 1038));
        assert!(
            !Size::P1080.is_offered(1280, 720) && !Size::P2160.is_offered(1280, 720),
            "a 720p video is not blown up to 1080p or 4K"
        );
        // Too small for any size still has the smallest, and a video whose size is not known is not turned away.
        assert_eq!(offered(640, 360), [Size::P720]);
        assert_eq!(offered(0, 0), [Size::P720]);
    }

    #[test]
    fn the_usual_video_is_asked_for_as_ever_and_a_wide_one_for_enough_rows() {
        let want = |width, height, frame| picture_for(&video(width, height), frame);
        // 16:9 and near it, small or big, and a video that is small itself: exactly the usual ask, with no floor.
        for (width, height) in [
            (1920, 1080),
            (3840, 2160),
            (2560, 1440),
            (1920, 1038),
            (1280, 720),
            (640, 360),
            (1920, 800),
            (1280, 536),
        ] {
            assert_eq!(want(width, height, 1080), Want::up_to(1080), "{width}");
        }
        assert_eq!(want(3840, 2160, 2160), Want::up_to(2160));
        assert_eq!(want(1920, 1080, 720), Want::up_to(720));
        // A 4K frame of a video that is smaller asks for the rows it has, which the parts fetched for 1080 are (nothing is fetched again).
        assert_eq!(want(1920, 1080, 2160), Want::up_to(1080));
        assert_eq!(want(2560, 1440, 2160), Want::up_to(1440));
        assert_eq!(picture_for(&video(0, 0), 1080), Want::up_to(1080));
        // A 2.39:1 trailer: the 1080p copy is 1920 x 804, so the 1440p copy (2560 x 1072) is asked for, and no shorter than the
        // rows a 1080 frame needs.
        assert_eq!(
            want(3840, 1608, 1080),
            Want {
                max_height: 1094,
                min_height: 1026
            }
        );
        // A wider one needs the 4K copy, and is never asked for more rows than it has.
        let ultra = want(3840, 1390, 1080);
        assert_eq!((ultra.max_height, ultra.min_height), (1390, 1026));
        // The 720 frame too: the 720p copy of that trailer is only 536 rows, the 1080p one (804) is enough.
        assert_eq!(
            want(3840, 1608, 720),
            Want {
                max_height: 821,
                min_height: 684
            }
        );
        // And a 4K frame needs more rows than the video has, so it gets the most there are.
        assert_eq!(want(3840, 1608, 2160), Want::up_to(1608));
    }

    #[test]
    fn sizes_are_read_from_what_a_person_types() {
        for (text, size) in [
            ("720", Size::P720),
            ("1080p", Size::P1080),
            ("2160", Size::P2160),
            ("4K", Size::P2160),
            (" 4k ", Size::P2160),
        ] {
            assert_eq!(Size::parse(text).unwrap(), size, "{text}");
        }
        for text in ["", "1440", "4", "big"] {
            assert_eq!(
                Problem::of(&Size::parse(text).unwrap_err()).code,
                Code::BadInput,
                "{text}"
            );
        }
        assert_eq!(
            ALL.map(|size| (size.width(), size.height())),
            [(720, 1280), (1080, 1920), (2160, 3840)]
        );
    }

    #[test]
    fn the_usual_size_is_used_unless_the_video_cannot_do_it_and_an_unavailable_size_is_a_plain_problem(
    ) {
        let (hd, uhd, small) = (video(1920, 1080), video(3840, 2160), video(1280, 720));
        assert_eq!(choose(&hd, None).unwrap(), Size::P1080);
        assert_eq!(choose(&small, None).unwrap(), Size::P720);
        assert_eq!(choose(&uhd, Some(Size::P2160)).unwrap(), Size::P2160);
        assert_eq!(choose(&hd, Some(Size::P720)).unwrap(), Size::P720);
        assert_eq!(
            choose(&hd, Some(Size::P2160)).unwrap(),
            Size::P2160,
            "4K is asked for, never chosen unasked"
        );
        assert_eq!(choose(&hd, None).unwrap(), Size::P1080);
        let problem = Problem::of(&choose(&small, Some(Size::P2160)).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(
            problem.message.contains("4K") && problem.message.contains("1280 x 720"),
            "{}",
            problem.message
        );
        assert_eq!(
            problem.fix.as_deref(),
            Some("Sizes it can be exported at: 720p.")
        );
        assert_eq!(list(&ALL), "720p, 1080p and 4K");
        assert_eq!(list(&[Size::P720]), "720p");
    }

    #[test]
    fn only_the_unusual_sizes_are_named_in_file_names() {
        assert_eq!(
            (
                Size::P1080.name_suffix().as_str(),
                Size::P2160.name_suffix().as_str()
            ),
            ("", " (4K)")
        );
    }

    #[test]
    fn the_quick_look_size_is_not_an_export_size_but_is_read_for_the_look() {
        assert_eq!(Size::parse_look("540").unwrap(), Size::P540);
        assert_eq!(Size::parse_look("540p").unwrap(), Size::P540);
        assert_eq!(Size::parse_look("720").unwrap(), Size::P720);
        assert!(Size::parse("540").is_err(), "nothing is exported at 540");
        assert!(!ALL.contains(&Size::P540));
        assert_eq!((Size::P540.width(), Size::P540.height()), (540, 960));
        assert!(Size::parse_look("1000").is_err());
    }

    #[test]
    fn only_a_size_above_1080_is_big_and_only_a_final_export_at_one_draws_its_own_captions() {
        assert_eq!(
            [Size::P540, Size::P720, Size::P1080, Size::P2160].map(Size::is_big),
            [false, false, false, true]
        );
        assert!(draws_own_captions(Mode::Final, Size::P2160));
        for (mode, size) in [
            (Mode::Preview, Size::P2160),
            (Mode::Draft, Size::P2160),
            (Mode::Final, Size::P1080),
            (Mode::Final, Size::P720),
        ] {
            assert!(!draws_own_captions(mode, size), "{mode:?} {size:?}");
        }
    }
}
