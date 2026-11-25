//! Lists each track of a music folder with its length and the time of its drop, as JSON lines, for building `sounds/music/songs.json`
//! (see `research/music-songs/build_songs.py`). Run it on a private test library: it only listens, it writes nothing but the analysis
//! cache in the scratch home it is given.
//!
//!     cargo run --example song_drops -- <music folder with tracks.json> <scratch home folder>

use std::path::Path;

use clipkit_engine::music::{analysis, Library};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (folder, home) = match (args.next(), args.next()) {
        (Some(folder), Some(home)) => (folder, home),
        _ => anyhow::bail!("usage: song_drops <music folder> <scratch home folder>"),
    };
    for listed in Library::load(Path::new(&folder))?.tracks {
        let found = analysis(Path::new(&home), &listed.path)?;
        println!(
            "{}",
            serde_json::json!({"id": listed.track.id, "listened": found.seconds, "drop": found.drop, "bpm": found.bpm})
        );
    }
    Ok(())
}
