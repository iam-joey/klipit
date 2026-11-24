//! The sizes a clip can be exported at, and which of them a video supports.
//!
//! Layouts are planned on a 1080 x 1920 frame and the caption pictures are drawn on it; a size is that frame scaled at
//! render time (the crops are in pixels of the video, so the same plan fits every size). A size is offered only when the
//! video's picture is big enough to fill it without being blown up, judged by its shorter side: a 1080p video offers 720p
//! and 1080p, a 4K video offers all three, a 1440p one offers 720p and 1080p, a 720p one offers 720p only.

use anyhow::Result;

use crate::intake::VideoInfo;
use crate::problem::{Code, Problem};

/// A picture a few pixels short of a size (a 1920 x 1038 "1080p" with its black bars cut off) still counts as that size.
const SLACK: f64 = 0.95;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Size {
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
            Size::P720 => 720,
            Size::P1080 => 1080,
            Size::P2160 => 2160,
        }
    }

    pub fn height(self) -> u32 {
        self.width() / 9 * 16
    }

    /// How it is written for people: 720p, 1080p, 4K.
    pub fn label(self) -> &'static str {
        match self {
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

    /// Whether a picture of this many pixels fills the size without being blown up.
    pub fn fits(self, width: u32, height: u32) -> bool {
        f64::from(width.min(height)) >= f64::from(self.width()) * SLACK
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

/// The sizes a picture of this many pixels fills, smallest first. The smallest is always there, so that a small video can be
/// exported at all.
pub fn fitting(width: u32, height: u32) -> Vec<Size> {
    ALL.into_iter()
        .filter(|size| *size == Size::P720 || size.fits(width, height))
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
            language: None,
        }
    }

    #[test]
    fn a_video_offers_the_sizes_its_picture_can_fill() {
        let offered = |width, height| available(&video(width, height));
        assert_eq!(offered(1280, 720), [Size::P720]);
        assert_eq!(offered(1920, 1080), [Size::P720, Size::P1080]);
        assert_eq!(offered(3840, 2160), ALL);
        // Odd sizes are judged by the shorter side: 1440p cannot fill 4K; a few missing rows still count; a portrait video goes by its width.
        assert_eq!(offered(2560, 1440), [Size::P720, Size::P1080]);
        assert_eq!(offered(1920, 1038), [Size::P720, Size::P1080]);
        assert_eq!(offered(4096, 2160), ALL);
        assert_eq!(offered(1080, 1920), [Size::P720, Size::P1080]);
        // Too small for any size still has the smallest, and a video whose size is not known is not turned away.
        assert_eq!(offered(640, 360), [Size::P720]);
        assert_eq!(offered(0, 0), [Size::P720]);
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
        let problem = Problem::of(&choose(&hd, Some(Size::P2160)).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert!(
            problem.message.contains("4K") && problem.message.contains("1920 x 1080"),
            "{}",
            problem.message
        );
        assert_eq!(
            problem.fix.as_deref(),
            Some("Sizes it can be exported at: 720p and 1080p.")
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
}
