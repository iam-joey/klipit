//! Makes the full-size cover and the small poster of a gaming clip from its finished preview, the way the app does, and says which second of the reel they are.
//!
//!     cargo run --example cover_proof -- <clip json> <preview mp4> <out folder>

use std::path::PathBuf;

use clipkit_engine::clips;
use clipkit_engine::gaming::cover;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let (Some(clip), Some(preview), Some(out)) = (args.next(), args.next(), args.next()) else {
        anyhow::bail!("usage: cover_proof <clip json> <preview mp4> <out folder>");
    };
    let clip = clips::load(&PathBuf::from(clip))?;
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out)?;
    let preview = PathBuf::from(preview);
    println!(
        "{}: title \"{}\", lead {:?} s, striking at {:?}, cover second of the reel {:.2}",
        clip.id,
        clip.hook.lines.join(" "),
        clip.lead().map(|lead| (lead.start, lead.end)),
        clip.scorecard.as_ref().and_then(|card| card.striking_at),
        cover::cover_second(&clip)
    );
    cover::from_reel(&preview, &clip, &out.join(format!("{}-cover.jpg", clip.id)))?;
    cover::poster_from_reel(
        &preview,
        &clip,
        &out.join(format!("{}-poster.jpg", clip.id)),
    )?;
    Ok(())
}
