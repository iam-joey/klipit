//! The chat editor: a conversation per clip that edits it through tools. See `docs/chat-spike.md`.

pub mod api_loop;
pub mod chips;
pub mod claude;
pub mod driver;
pub mod evals;
pub mod extend;
pub mod guard;
pub mod mcp;
pub mod more;
#[cfg(feature = "private-music")]
pub mod music;
pub mod post;
pub mod preview;
pub mod session;
pub mod spread;
pub mod tools;
