//! Prints what the studio screen is given for a clip (`studio::look_for_video`) as JSON, for looking at the screen's preview in a browser with the
//! mock bridge (`?studiolook=<this file>`).
//!
//!     CLIPKIT_HOME=<home> cargo run --example studio_look -- <video key> <clip (the start of its id)> [copy]
//!
//! With `copy`, the small copy the window plays for a picture it cannot play (`studio::preview_copy_for_video`) is made too, and said on stderr.

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(key), Some(clip)) = (args.next(), args.next()) else {
        anyhow::bail!("usage: studio_look <video key> <clip>");
    };
    let look = clipkit_engine::studio::look_for_video(&key, &clip, "podcast")?;
    if args.next().as_deref() == Some("copy") {
        let started = std::time::Instant::now();
        let made = clipkit_engine::studio::preview_copy_for_video(&key, &clip)?;
        eprintln!("copy of {:?} (playable as it is: {}): {} in {:.1}s", look.found.picture.as_ref().map(|picture| &picture.file), look.found.picture.as_ref().is_some_and(|picture| picture.playable), made.file.display(), started.elapsed().as_secs_f64());
    }
    println!("{}", serde_json::to_string(&look)?);
    Ok(())
}
