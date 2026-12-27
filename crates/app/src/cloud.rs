//! What the commands refuse or confine when the engine runs as a worker of Clipkit Cloud (`CLIPKIT_MODE=cloud`, see `clipkit_engine::mode`).
//!
//! In the local mode every function here lets the command through as it is.

use std::path::PathBuf;

use clipkit_engine::mode;
use clipkit_engine::problem::Problem;
use clipkit_engine::studio::StyleChoice;

use crate::Reply;

/// The pictures a look names (logo, own background) must be files of the person's own space.
pub fn confine_choice(choice: &mut StyleChoice) -> Reply<()> {
    for path in [&mut choice.logo, &mut choice.bg_image].into_iter().flatten() {
        if !path.trim().is_empty() {
            *path = mode::confine_text(path)?;
        }
    }
    Ok(())
}

/// A path a command was given, in the cloud inside the person's home (see [`mode::confine`]).
pub fn confine_path(path: PathBuf) -> Reply<PathBuf> {
    mode::confine(&path)
}

/// What "Find clips" is pointed at: a web link, or (cloud: only inside the person's space) a file.
pub fn confine_input(input: &str) -> Reply<String> {
    if !mode::is_cloud() || mode::is_link(input) {
        return Ok(input.to_string());
    }
    mode::confine_text(input)
}

/// The folders the settings name (where finished videos go, the music): in the cloud only inside the person's space.
pub fn confine_folders(settings: &mut clipkit_engine::settings::Settings) -> Reply<()> {
    for folder in [&mut settings.export_folder, &mut settings.music_folder].into_iter().flatten() {
        *folder = mode::confine(folder)?;
    }
    Ok(())
}

/// For a command that sets up the operator's AI or speech (keys, providers, models): the answer in the cloud.
pub fn operator_only(what: &str) -> Result<(), Problem> {
    if mode::is_cloud() {
        return Err(Problem::new(clipkit_engine::problem::Code::BadInput, format!("{what} is set up by the operator of Clipkit Cloud.")).fix("There is nothing to set up: it is already ready to use."));
    }
    Ok(())
}
