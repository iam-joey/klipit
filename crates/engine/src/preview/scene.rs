//! The frame of a clip as data, for a window that draws it live: where each piece of the video goes, how round its corners are, and what is
//! behind it, with the room the headline and the captions have, for each part of the clip. It is made from the clip file alone (the planned
//! layouts and the style's frame, shape, background and padding), so it is what the export draws, and a window can lay the same video on the
//! same canvas without waiting for a render.
//!
//! Every length is on the frame of the clip's shape, which is `width` x `height` (1080 wide; 1920, 1080 or 1350 tall); a window scales them.

use serde::Serialize;

use crate::clips::{Background, ClipFile, Rect};

/// What is behind the pieces.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Behind {
    Black,
    /// A blurred copy of the video, black from `plain_from` down (where the captions sit).
    Blur { plain_from: u32 },
    Colour { colour: String },
    Gradient { from: String, to: String },
    /// The person's own picture, scaled to cover the frame.
    Image { file: String },
}

/// One piece of the video on the frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Piece {
    /// `picture` (the one picture of most layouts), `window` (the round one of picture in picture), `top`, `middle`, `bottom` (stacked), `face`
    /// and `game` (a streamer's camera and the game).
    pub name: String,
    /// The part of the video it shows, in pixels of the video.
    pub source: Rect,
    /// Where it goes on the frame.
    pub at: Rect,
    /// How round its corners are, in frame pixels; 0 for square corners. A radius of half its width is a circle.
    pub radius: u32,
    /// The width of the white ring round it; 0 for none.
    pub ring: u32,
}

/// One stretch of the clip that has one layout.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Part {
    /// Seconds of the source video it starts at.
    pub from: f64,
    pub layout: String,
    pub pieces: Vec<Piece>,
    /// Where the headline may go and where the captions go (frame pixels).
    pub title: Option<Rect>,
    pub captions: Option<Rect>,
}

/// How the clip's frame is drawn.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Scene {
    /// `9:16`, `1:1` or `4:5`.
    pub shape: String,
    pub width: u32,
    pub height: u32,
    /// The frame the style asked for: `solo`, `centered`, `wide`, `split`, `pip` or `trio`; none when the style does not say.
    pub frame: Option<String>,
    pub background: Behind,
    /// The padding round the picture: `none`, `padded` or `rounded`.
    pub pad: String,
    pub parts: Vec<Part>,
}

/// The layout that puts a blurred copy of the picture behind it.
const BLURRED: &str = "full_frame_on_blur";

/// The scene of a clip. The background is the style's; with none, the layout's own (black, or blurred for the layout that blurs).
pub fn of(clip: &ClipFile) -> Scene {
    let shape = clip.shape();
    let recipe = clip.recipe.as_ref();
    let rect_of = |value: Option<&serde_json::Value>| value.and_then(|value| serde_json::from_value::<Rect>(value.clone()).ok());
    let parts: Vec<Part> = clip
        .parts
        .iter()
        .map(|part| {
            let settings = clip.layout_settings.get(&part.layout);
            let placements = settings.and_then(|settings| settings.get("placement"));
            let number = |key: &str, piece: &str| {
                settings
                    .and_then(|settings| settings.get(key))
                    .and_then(|values| values.get(piece))
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0) as u32
            };
            let pieces = placements
                .and_then(serde_json::Value::as_object)
                .map(|placements| {
                    placements
                        .iter()
                        .filter_map(|(name, at)| {
                            Some(Piece {
                                name: name.clone(),
                                source: *part.crop.get(name)?,
                                at: rect_of(Some(at))?,
                                radius: number("corners", name),
                                ring: number("rings", name),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let zones = settings.and_then(|settings| settings.get("safe_zones"));
            Part {
                from: part.start,
                layout: part.layout.clone(),
                pieces,
                title: rect_of(zones.and_then(|zones| zones.get("title"))),
                captions: rect_of(zones.and_then(|zones| zones.get("captions"))),
            }
        })
        .collect();
    let lowest = |part: &Part| part.pieces.iter().map(|piece| piece.at.y + piece.at.height).max().unwrap_or(0);
    let plain_from = parts.first().map_or(0, lowest);
    let background = match recipe.and_then(|recipe| recipe.bg.as_ref()) {
        Some(Background::Black) => Behind::Black,
        Some(Background::Blur) => Behind::Blur { plain_from },
        Some(Background::Colour { colour }) => Behind::Colour { colour: colour.clone() },
        Some(Background::Gradient { from, to }) => Behind::Gradient { from: from.clone(), to: to.clone() },
        Some(Background::Image { file }) => Behind::Image { file: file.clone() },
        None if parts.first().is_some_and(|part| part.layout == BLURRED) => Behind::Blur { plain_from },
        None => Behind::Black,
    };
    Scene {
        shape: shape.label().to_string(),
        width: 1080,
        height: shape.height(),
        frame: recipe
            .and_then(|recipe| recipe.frame)
            .and_then(|frame| serde_json::to_value(frame).ok())
            .and_then(|value| value.as_str().map(str::to_string)),
        background,
        pad: recipe
            .and_then(|recipe| serde_json::to_value(recipe.padding()).ok())
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_else(|| "none".to_string()),
        parts,
    }
}
