//! Layouts: how each clip fills the vertical frame, without anyone measuring boxes by hand.
//!
//! The parts of the video that the clips use are scanned once for camera cuts
//! ([`cuts`]) and faces ([`faces`]: Apple's Vision framework, with the YuNet face model run in Rust for what it misses), and the
//! faces are grouped into people in each shot ([`tracks`]); Vision's landmarks of each face are kept as numbers about its expression ([`look`]), for the moments of a clip ([`crate::moments::clip`]). With
//! several people in a shot, whose lips move with the words, and which voice the speech service heard, tell who is shown: the talker,
//! two who go back and forth, or the whole group ([`active`]; [`speaker`] is the older way, for the moments of a clip).
//! For gaming clips the streamer's camera is found ([`facecam`]). A layout
//! ([`slot`], one file each in [`kinds`]) turns that into crops, where each piece
//! goes on the frame, and where the title and captions may sit. [`plan`] puts
//! it together, and [`run`] does it for every clip of a video and writes the
//! result into the clip files.

pub mod active;
pub mod backdrop;
pub mod blend;
pub mod burned;
pub mod cuts;
pub mod facecam;
pub mod faces;
pub mod frames;
pub mod kinds;
pub mod look;
pub mod overlays;
pub mod plan;
pub mod run;
pub mod scan;
pub mod settings;
pub mod slot;
pub mod speaker;
pub mod talker;
pub mod tracks;
#[cfg(target_os = "macos")]
pub mod vision;
