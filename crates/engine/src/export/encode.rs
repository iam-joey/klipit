//! Running ffmpeg for a planned job: with progress, and with a way to stop it.

use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::Result;

use super::plan::{Encoders, Plan};
use super::Cancel;
use crate::intake::media::tool;
use crate::problem::{Code, Problem};
use crate::process::{run, run_cancellable};

/// Rendering a minute of video takes well under a minute; this is only for an ffmpeg that hangs.
const LIMIT: Duration = Duration::from_secs(3600);

/// Which encoders the ffmpeg in use has.
pub fn encoders() -> Result<Encoders> {
    static FOUND: OnceLock<Encoders> = OnceLock::new();
    if let Some(found) = FOUND.get() {
        return Ok(*found);
    }
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(["-hide_banner", "-encoders"]);
    let out = run(&mut command, None, Duration::from_secs(30))?;
    let has = |name: &str| {
        out.stdout
            .lines()
            .any(|line| line.split_whitespace().nth(1) == Some(name))
    };
    let found = Encoders {
        x264: has("libx264"),
        videotoolbox: has("h264_videotoolbox"),
        hevc_videotoolbox: has("hevc_videotoolbox"),
    };
    Ok(*FOUND.get_or_init(|| found))
}

/// Runs the job. `on_frame` hears how many frames have been written, as ffmpeg reports them.
pub fn run_plan(plan: &Plan, cancel: &Cancel, on_frame: &mut dyn FnMut(i64)) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(&plan.args);
    let out = run_cancellable(&mut command, LIMIT, cancel.flag(), |line| {
        if let Some(frames) = line
            .strip_prefix("frame=")
            .and_then(|number| number.trim().parse::<i64>().ok())
        {
            on_frame(frames);
        }
    })?;
    if !out.success {
        // The disk running out is the one cause worth its own words (see `Problem::of`).
        return Err(
            Problem::new(Code::Unexpected, "The video could not be made.")
                .fix("Try again. If it keeps happening, send a report from Settings.")
                .detail(format!("ffmpeg: {}", out.last_error_line()))
                .into(),
        );
    }
    Ok(())
}
