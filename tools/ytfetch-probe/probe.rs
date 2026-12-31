//! Can this machine fetch from YouTube, and how fast? For each link it reads the details and downloads the sound the way
//! the engine does (the same `CLIPKIT_YTDLP_*` settings, retries and error names), prints one line, deletes the files, and
//! ends with the success rate and speed. Run it from Modal with a proxy, and at home to compare.
//!
//!     cargo run -p clipkit-engine --example ytfetch_probe -- [--section] [links.txt | link ...]
//!
//! With no links it reads `tools/ytfetch-probe/urls.txt` as it was when built. `--section` also fetches 10 seconds of the
//! picture, which is how each clip is made and goes through ffmpeg. See docs/integrations/youtube-fetch.md.
//! Use public videos only: the probe never signs in.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use anyhow::Result;
use clipkit_engine::intake::ytdlp::{details_file, YtDlp};
use clipkit_engine::intake::{route, Downloader, Want};
use clipkit_engine::problem::{Code, Problem};

struct Fetched {
    video_seconds: f64,
    info_secs: f64,
    audio_secs: f64,
    audio_bytes: u64,
    /// Seconds taken and bytes saved for the 10 s of picture, when asked for.
    section: Option<(f64, u64)>,
}

fn main() -> Result<()> {
    let mut section = false;
    let mut links = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--section" => section = true,
            link if link.starts_with("http") => links.push(link.to_string()),
            file => links.extend(links_in(&std::fs::read_to_string(file)?)),
        }
    }
    if links.is_empty() {
        links = links_in(include_str!("urls.txt"));
    }
    let set = |name| if std::env::var_os(name).is_some_and(|value| !value.is_empty()) { "set" } else { "not set" };
    println!("proxy: {}, PO-token server: {}", set(route::PROXY), set(route::POT_URL));

    let scratch = std::env::temp_dir().join(format!("ytfetch-probe-{}", std::process::id()));
    let (mut good, mut bytes, mut download_secs, mut audio_bytes, mut video_seconds) = (0, 0u64, 0.0, 0u64, 0.0);
    for (number, link) in links.iter().enumerate() {
        let folder = scratch.join(number.to_string());
        std::fs::create_dir_all(&folder)?;
        match fetch(link, &folder, section) {
            Ok(got) => {
                good += 1;
                let (section_secs, section_bytes) = got.section.unwrap_or_default();
                bytes += got.audio_bytes + section_bytes;
                download_secs += got.audio_secs + section_secs;
                audio_bytes += got.audio_bytes;
                video_seconds += got.video_seconds;
                print!(
                    "ok    {link}  video {:.0} s, details {:.1} s, sound {:.1} MB in {:.1} s",
                    got.video_seconds,
                    got.info_secs,
                    megabytes(got.audio_bytes),
                    got.audio_secs
                );
                match got.section {
                    Some((secs, size)) => println!(", 10 s of picture {:.1} MB in {secs:.1} s", megabytes(size)),
                    None => println!(),
                }
            }
            Err(error) => {
                let problem = Problem::of(&error);
                println!("FAIL  {link}  {}: {} ({})", name_of(problem.code), problem.message, problem.detail.unwrap_or_default());
            }
        }
        let _ = std::fs::remove_dir_all(&folder);
    }
    let _ = std::fs::remove_dir_all(&scratch);
    println!("\n{good} of {} fetched ({:.0}%)", links.len(), 100.0 * f64::from(good) / links.len().max(1) as f64);
    if good > 0 {
        println!(
            "{:.1} MB saved, {:.2} MB/s, sound {:.0} MB for each hour of video",
            megabytes(bytes),
            megabytes(bytes) / f64::max(download_secs, 0.001),
            megabytes(audio_bytes) * 3600.0 / f64::max(video_seconds, 1.0)
        );
    }
    std::process::exit(i32::from(good < links.len() as i32));
}

fn fetch(link: &str, folder: &Path, section: bool) -> Result<Fetched> {
    // Details kept from an earlier run would not be asked for again, and this is about asking.
    let _ = std::fs::remove_file(details_file(link));
    let began = Instant::now();
    let info = YtDlp.info(link)?;
    let info_secs = began.elapsed().as_secs_f64();
    let began = Instant::now();
    let audio = YtDlp.audio(link, folder, &mut |_| {})?;
    let (audio_secs, audio_bytes) = (began.elapsed().as_secs_f64(), audio.metadata()?.len());
    let section = section
        .then(|| -> Result<(f64, u64)> {
            let dest = folder.join("part.mp4");
            let end = info.duration.min(15.0);
            let began = Instant::now();
            YtDlp.section(link, ((end - 10.0).max(0.0), end), Want::up_to(1080), &dest, &AtomicBool::new(false), &mut |_| {})?;
            Ok((began.elapsed().as_secs_f64(), dest.metadata()?.len()))
        })
        .transpose()?;
    Ok(Fetched { video_seconds: info.duration, info_secs, audio_secs, audio_bytes, section })
}

fn links_in(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|line| line.starts_with("http")).map(String::from).collect()
}

fn megabytes(bytes: u64) -> f64 {
    bytes as f64 / 1e6
}

/// The names the research document and the website's messages use.
fn name_of(code: Code) -> String {
    match code {
        Code::Blocked => "bot_check".into(),
        Code::NotFound => "unavailable".into(),
        other => serde_json::to_value(other).ok().and_then(|value| value.as_str().map(String::from)).unwrap_or_default(),
    }
}
