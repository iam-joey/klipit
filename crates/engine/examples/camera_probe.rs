//! For looking into how a stream's camera is found (not for users): lists the parts of the video the camera is looked for in, as the app's
//! own look chooses them, and finds the camera in the parts named (all of them when none are).
//!
//!     CLIPKIT_HOME=<scratch home> cargo run --example camera_probe -- <video key> [part number...]
//!
//! The video's folder needs its signals and the picture of those parts. `gaming-camera.json` in it is written again.

use clipkit_engine::gaming::{self, camera};
use clipkit_engine::layouts::settings::Settings;
use clipkit_engine::{intake, paths, results};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let key = args
        .next()
        .ok_or_else(|| anyhow::anyhow!("usage: camera_probe <video key> [part number...]"))?;
    let only: Vec<usize> = args
        .map(|number| number.parse())
        .collect::<Result<_, _>>()?;
    clipkit_engine::logging::init("camera-probe");
    let folder = results::folder_of(&key);
    let signals =
        gaming::saved(&folder).ok_or_else(|| anyhow::anyhow!("the video has no signals"))?;
    let duration = signals.seconds as f64;
    let windows = signals.balanced(gaming::LOOK_WINDOWS, 0.0, duration);
    let probes = gaming::camera_probes(&windows, duration);
    println!(
        "{} windows; the parts the camera is looked for in: {probes:?}",
        windows.len()
    );
    // A part that is not listed would leave nothing to look in, which is saved as "this stream has no camera" over the real answer.
    if let Some(number) = only.iter().find(|number| **number >= probes.len()) {
        anyhow::bail!(
            "there is no part {number}: the parts are numbered from 0 to {}",
            probes.len().saturating_sub(1)
        );
    }
    let chosen: Vec<(f64, f64)> = probes
        .iter()
        .enumerate()
        .filter(|(n, _)| only.is_empty() || only.contains(n))
        .map(|(_, part)| *part)
        .collect();
    let manifest = intake::open(&folder)?;
    let found = camera::find(
        &folder,
        &manifest,
        &chosen,
        &Settings::load(&paths::home())?,
        &std::sync::atomic::AtomicBool::new(false),
    )?;
    println!("in {chosen:?}: {}", serde_json::to_string(&found)?);
    Ok(())
}
