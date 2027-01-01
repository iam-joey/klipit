//! Running ffmpeg for a planned job: with progress, and with a way to stop it.

use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::Result;

use super::plan::{Encoders, Plan};
use super::Cancel;
use crate::intake::media::tool;
use crate::problem::{Code, Problem};
use crate::process::{fit_graph, run, run_cancellable};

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
    let has = |name: &str| out.stdout.lines().any(|line| line.split_whitespace().nth(1) == Some(name));
    let found = Encoders { x264: has("libx264"), videotoolbox: has("h264_videotoolbox"), hevc_videotoolbox: has("hevc_videotoolbox") };
    Ok(*FOUND.get_or_init(|| found))
}

/// How many threads an export may use (`CLIPKIT_FFMPEG_THREADS`): on a small machine that is a slice of a big one (a cloud
/// container) ffmpeg counts the whole machine's cores, and takes that many threads and the memory that goes with them.
fn threads() -> Option<u32> {
    std::env::var("CLIPKIT_FFMPEG_THREADS").ok()?.trim().parse().ok().filter(|threads| *threads > 0)
}

/// Each scaler of a filter graph starts as many threads as the graph may use, and a process may only have so many (2048
/// on macOS). Past that, ffmpeg 9 drops the frames of a scaler it cannot start and only says so in its log: a 15 minute
/// edit, with some 300 scalers, came out 18 s short and failed its check.
const SCALER_THREADS: usize = 1000;

/// `args` held to `threads` threads, for the filters and for the encoder (which goes before the output, the last argument),
/// and the filters of a graph with very many scalers to fewer still.
fn with_threads(args: &[String], threads: Option<u32>) -> Vec<String> {
    let mut args = args.to_vec();
    let graph = args.iter().position(|arg| arg == "-filter_complex").and_then(|at| args.get(at + 1));
    let scalers = graph.map_or(0, |graph| graph.matches("scale=").count());
    // Left alone, ffmpeg gives the filters a thread for each core.
    let cores = threads.unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |cores| cores.get() as u32));
    let most = (SCALER_THREADS / scalers.max(1)).max(1) as u32;
    if let Some(threads) = threads {
        let at = args.len().saturating_sub(1);
        args.splice(at..at, ["-threads".to_string(), threads.to_string()]);
    }
    if let Some(filters) = if scalers > 0 && cores > most { Some(most) } else { threads } {
        args.splice(0..0, ["-filter_complex_threads".to_string(), filters.to_string()]);
    }
    args
}

/// Runs the job. `on_frame` hears how many frames have been written, as ffmpeg reports them.
pub fn run_plan(plan: &Plan, cancel: &Cancel, on_frame: &mut dyn FnMut(i64)) -> Result<()> {
    // (A clip of very many cuts has a graph too long for a command line.)
    let graph = fit_graph(&with_threads(&plan.args, threads()))?;
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(&graph.args);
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
        return Err(Problem::new(Code::Unexpected, "The video could not be made.")
            .fix("Try again. If it keeps happening, send a report from Settings.")
            .detail(format!("ffmpeg: {}", out.last_error_line()))
            .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thread_limit_is_given_to_the_filters_and_to_the_encoder_before_the_output() {
        let args: Vec<String> = ["-i", "a.mp4", "out.mp4"].map(String::from).to_vec();
        assert_eq!(with_threads(&args, None), args);
        assert_eq!(with_threads(&args, Some(4)), ["-filter_complex_threads", "4", "-i", "a.mp4", "-threads", "4", "out.mp4"]);
        // 300 scalers may have 3 threads each, whatever the machine or the setting allows.
        let graph = "scale=2:2,".repeat(300);
        let args: Vec<String> = ["-filter_complex", graph.as_str(), "out.mp4"].iter().map(|item| item.to_string()).collect();
        assert_eq!(with_threads(&args, Some(8))[..2], ["-filter_complex_threads", "3"]);
        assert!(with_threads(&args, Some(8)).ends_with(&["-threads".into(), "8".into(), "out.mp4".into()]));
        assert_eq!(with_threads(&args, Some(2))[..2], ["-filter_complex_threads", "2"]);
    }
}
