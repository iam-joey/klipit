//! Prints what the studio screen is given for a clip (`studio::look_for_video`) as JSON, for looking at the screen's preview in a browser with the
//! mock bridge (`?studiolook=<this file>`).
//!
//!     CLIPKIT_HOME=<home> cargo run --example studio_look -- <video key> <clip (the start of its id)>

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(key), Some(clip)) = (args.next(), args.next()) else {
        anyhow::bail!("usage: studio_look <video key> <clip>");
    };
    println!("{}", serde_json::to_string(&clipkit_engine::studio::look_for_video(&key, &clip, "podcast")?)?);
    Ok(())
}
