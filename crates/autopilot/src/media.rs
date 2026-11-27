//! A finished clip as Telegram wants it: the size and length it has, and a copy small enough to upload when it is not.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use clipkit_engine::process::run;
use clipkit_engine::tools;

use crate::telegram::UPLOAD_LIMIT;

/// What a video file is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Facts {
    pub width: u32,
    pub height: u32,
    pub seconds: f64,
}

fn tool(name: &str) -> Result<PathBuf> {
    tools::find(name).ok_or_else(|| anyhow!("{name} is not installed for the autopilot (run `clipkit-autopilot doctor`)"))
}

pub fn probe(file: &Path) -> Result<Facts> {
    let mut command = Command::new(tool("ffprobe")?);
    command
        .args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height:format=duration", "-of", "json"])
        .arg(file);
    let out = run(&mut command, None, Duration::from_secs(30))?;
    if !out.success {
        bail!("could not read the video {}", file.display());
    }
    let said: serde_json::Value = serde_json::from_str(&out.stdout)?;
    Ok(Facts {
        width: said["streams"][0]["width"].as_u64().unwrap_or(0) as u32,
        height: said["streams"][0]["height"].as_u64().unwrap_or(0) as u32,
        seconds: said["format"]["duration"].as_str().and_then(|text| text.parse().ok()).unwrap_or(0.0),
    })
}

/// A file Telegram will take: the clip itself when it is small enough, otherwise a smaller copy made next to it.
pub fn for_telegram(file: &Path, seconds: f64) -> Result<PathBuf> {
    // Leave some room for the multipart wrapping.
    let allowed = UPLOAD_LIMIT - 1_000_000;
    if std::fs::metadata(file)?.len() <= allowed {
        return Ok(file.to_path_buf());
    }
    let small = file.with_file_name(format!("{} - telegram.mp4", file.file_stem().map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())));
    if std::fs::metadata(&small).is_ok_and(|meta| meta.len() <= allowed) {
        return Ok(small);
    }
    // The bits to spend: 90% of what fits, less the sound (128 kbit/s).
    let total_kbits = (allowed as f64 * 8.0 * 0.9 / 1000.0) / seconds.max(1.0);
    let video_kbits = (total_kbits - 128.0).clamp(300.0, 8000.0) as u32;
    let ffmpeg = tool("ffmpeg")?;
    // The App Store build of the engine's ffmpeg has no x264: the Mac's own encoder does the same job.
    for encoder in [["-c:v", "libx264", "-preset", "veryfast"], ["-c:v", "h264_videotoolbox", "-allow_sw", "1"]] {
        let mut command = Command::new(&ffmpeg);
        command.args(["-y", "-v", "error", "-i"]).arg(file).args(encoder).args([
            "-b:v",
            &format!("{video_kbits}k"),
            "-maxrate",
            &format!("{}k", video_kbits * 3 / 2),
            "-bufsize",
            &format!("{}k", video_kbits * 2),
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "128k",
            "-movflags",
            "+faststart",
        ]);
        command.arg(&small);
        let out = run(&mut command, None, Duration::from_secs(900))?;
        if out.success && std::fs::metadata(&small).is_ok_and(|meta| meta.len() <= allowed) {
            return Ok(small);
        }
    }
    let _ = std::fs::remove_file(&small);
    bail!("could not make a copy of the video small enough for Telegram")
}
