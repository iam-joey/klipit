//! Prints what the studio screen is given for a clip (`studio::look_for_video`) as JSON, for looking at the screen's preview in a browser with the
//! mock bridge (`?studiolook=<this file>`).
//!
//!     CLIPKIT_HOME=<home> cargo run --example studio_look -- <video key> <clip (the start of its id)> [copy] [keys=<plan key>,...]
//!
//! The look is for the kind of video the library says it is (a podcast when it does not say), as the app's own command makes it.
//!
//! With `copy`, the small copy the window plays for a picture it cannot play (`studio::preview_copy_for_video`) is made too, and said on stderr.

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(key), Some(clip)) = (args.next(), args.next()) else {
        anyhow::bail!("usage: studio_look <video key> <clip>");
    };
    // `keys=<plan key>,<plan key>`: only those plans, as the window asks for the ones it has not got; and the time the look took is said on stderr.
    let rest: Vec<String> = args.collect();
    let keys: Option<Vec<String>> = rest
        .iter()
        .find_map(|arg| arg.strip_prefix("keys="))
        .map(|keys| keys.split(',').map(String::from).collect());
    let started = std::time::Instant::now();
    let kind = clipkit_engine::library::Library::open()
        .ok()
        .and_then(|library| library.video(&key).ok().flatten())
        .and_then(|video| video.content_type)
        .unwrap_or_else(|| "podcast".into());
    let look = clipkit_engine::studio::look_for_video(&key, &clip, &kind, keys.as_deref())?;
    eprintln!(
        "look: {} plans in {:.0} ms",
        look.plans.len(),
        started.elapsed().as_secs_f64() * 1000.0
    );
    if rest.iter().any(|arg| arg == "copy") {
        let started = std::time::Instant::now();
        let made = clipkit_engine::studio::preview_copy_for_video(&key, &clip)?;
        eprintln!(
            "copy of {:?} (playable as it is: {}): {} in {:.1}s",
            look.found.picture.as_ref().map(|picture| &picture.file),
            look.found
                .picture
                .as_ref()
                .is_some_and(|picture| picture.playable),
            made.file.display(),
            started.elapsed().as_secs_f64()
        );
    }
    println!("{}", serde_json::to_string(&look)?);
    Ok(())
}
