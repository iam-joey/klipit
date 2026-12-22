//! The tools that other features add to the chat editor.
//!
//! A feature (style presets, a music bed, ...) writes its tool in a file of its own (see the note at the top of `tools.rs`)
//! and adds one line here. The list is read by the tool server, the schema checks and the screen's chips.

use super::tools::Tool;

pub fn tools() -> Vec<Tool> {
    let mut tools = Vec::new();
    tools.extend(super::extend::tools());
    #[cfg(feature = "private-music")]
    tools.extend(super::music::tools());
    tools.extend(super::post::tools());
    tools
}
