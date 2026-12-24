//! Prints what the studio's picture tiles are given for a moment of a clip (`studio::frame_for_video`): the frame's file and its matte, as the app's
//! `studio_frame` command answers them.
//!
//!     CLIPKIT_HOME=<home> cargo run --example studio_frame -- <video key> <clip (the start of its id)> <seconds into the video>

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(key), Some(clip), Some(at)) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!("usage: studio_frame <video key> <clip> <seconds>");
    };
    clipkit_engine::logging::init("studio-frame");
    let folder = clipkit_engine::results::folder_of(&key);
    let id = std::fs::read_dir(folder.join("clips"))?
        .flatten()
        .find_map(|entry| {
            let id = entry.path().file_stem()?.to_string_lossy().into_owned();
            id.starts_with(&clip).then_some(id)
        });
    let started = std::time::Instant::now();
    let frame = clipkit_engine::studio::frame_for_video(
        &key,
        &id.ok_or_else(|| anyhow::anyhow!("no such clip"))?,
        at.parse()?,
    )?;
    eprintln!("frame in {:.1}s", started.elapsed().as_secs_f64());
    println!("{}", serde_json::to_string(&frame)?);
    Ok(())
}
