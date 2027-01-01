//! Drawing the overlays of a clip: b-roll under the captions, the person's logo over them.
//!
//! [`prepare`] is the only way a file gets to be drawn. Each asset's file is checked and put in the video folder's
//! `assets/` under the asset's id: a video as it is (an MP4 that probes), a picture decoded and written again as a fresh
//! PNG, so that the renderer never reads what a person uploaded. [`layers`] then makes the inputs and filters of the pass.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{bail, Result};

use super::effects::Clock;
use crate::clips::{ClipFile, Fit, Overlay, OverlayKind};
use crate::intake::media::{self, OPEN_ONLY};
use crate::problem::{Code, Problem};
use crate::process::run;

/// The folder of a video's work folder that holds the checked assets of its clips' overlays.
pub const FOLDER: &str = "assets";
/// The most a video asset and a picture asset may be.
pub const MOST_VIDEO_BYTES: u64 = 80 * 1024 * 1024;
pub const MOST_PICTURE_BYTES: u64 = 2 * 1024 * 1024;
const SIDES: std::ops::RangeInclusive<u32> = 16..=4096;
/// The most pixels ffmpeg decodes of a picture (4096 x 4096): a file's header can say less than its frame holds.
const MOST_PIXELS: [&str; 2] = ["-max_pixels", "16777216"];
/// How long an insert takes to come and to go, in seconds.
const FADE: f64 = 0.15;

fn missing(asset: &str, why: &str) -> anyhow::Error {
    Problem::new(Code::BadFile, "A picture or video of this edit cannot be used.").fix("Take it off the clip, or add it again.").detail(format!("{asset}: {why}")).into()
}

fn file_name(asset: &str, kind: OverlayKind) -> String {
    format!("{asset}.{}", if kind == OverlayKind::Video { "mp4" } else { "png" })
}

/// Puts the asset of each overlay of `clip` into `<folder>/assets`, from the file given for it. A picture that is missing or
/// odd is left off the clip (its overlays are taken out and it is named in the answer), so that a logo never costs the clip;
/// a video that is, stops the render: an export must not silently lack what was put in it.
pub fn prepare(folder: &Path, clip: &mut ClipFile, files: &BTreeMap<String, PathBuf>) -> Result<Vec<String>> {
    let assets: BTreeSet<(String, OverlayKind)> = clip.overlays.iter().map(|overlay| (overlay.asset.clone(), overlay.kind)).collect();
    let into = folder.join(FOLDER);
    std::fs::create_dir_all(&into)?;
    let mut left_out = Vec::new();
    for (asset, kind) in assets {
        if !crate::clips::is_asset_id(&asset) {
            bail!("an asset's id is not one");
        }
        let dest = into.join(file_name(&asset, kind));
        let file = files.get(&asset).filter(|file| file.is_file());
        let made = match (file, kind) {
            (None, _) => Err(missing(&asset, "no file was given for it")),
            (Some(file), OverlayKind::Video) => video(&asset, file, &dest),
            (Some(file), OverlayKind::Image) => picture(&asset, file, &dest),
        };
        match (made, kind) {
            (Ok(()), _) => {}
            (Err(error), OverlayKind::Video) => return Err(error),
            (Err(error), OverlayKind::Image) => {
                tracing::warn!("a picture was left off the clip: {}", Problem::of(&error).detail.unwrap_or_default());
                clip.overlays.retain(|overlay| overlay.asset != asset);
                left_out.push(asset);
            }
        }
    }
    Ok(left_out)
}

/// The first bytes of a file, after it is held to `most` bytes.
fn start(asset: &str, file: &Path, most: u64) -> Result<[u8; 12]> {
    if std::fs::metadata(file)?.len() > most {
        return Err(missing(asset, "it is too big"));
    }
    let mut start = [0u8; 12];
    std::fs::File::open(file)?.read_exact(&mut start).map_err(|_| missing(asset, "it is empty"))?;
    Ok(start)
}

fn video(asset: &str, file: &Path, dest: &Path) -> Result<()> {
    if &start(asset, file, MOST_VIDEO_BYTES)?[4..8] != b"ftyp" {
        return Err(missing(asset, "it is not an MP4"));
    }
    let probe = media::probe(file)?;
    if !probe.has_video || !SIDES.contains(&probe.width) || !SIDES.contains(&probe.height) || !(probe.duration > 0.0 && probe.duration <= 600.0) {
        return Err(missing(asset, "it is not a video of a usable size"));
    }
    std::fs::copy(file, dest)?;
    Ok(())
}

/// A PNG, JPEG or WebP, told apart by its first bytes and read only as that, written again as a PNG of at most 1080 x 1920.
fn picture(asset: &str, file: &Path, dest: &Path) -> Result<()> {
    let start = start(asset, file, MOST_PICTURE_BYTES)?;
    let reader = if start.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png_pipe"
    } else if start.starts_with(b"\xff\xd8\xff") {
        "jpeg_pipe"
    } else if start.starts_with(b"RIFF") && &start[8..12] == b"WEBP" {
        "webp_pipe"
    } else {
        return Err(missing(asset, "it is not a PNG, JPEG or WebP picture"));
    };
    // The size is asked first, so that a picture that would unpack to gigabytes is never decoded.
    let mut ask = Command::new(media::tool("ffprobe")?);
    ask.args(OPEN_ONLY).args(MOST_PIXELS).args(["-v", "error", "-f", reader, "-select_streams", "v:0", "-show_entries", "stream=width,height", "-of", "csv=p=0"]).arg(file);
    let said = run(&mut ask, None, Duration::from_secs(30))?;
    let sides: Vec<u32> = said.stdout.trim().split(',').filter_map(|side| side.parse().ok()).collect();
    if !said.success || sides.len() != 2 || !sides.iter().all(|side| SIDES.contains(side)) {
        return Err(missing(asset, "its size cannot be read or is not from 16 to 4096"));
    }
    let _ = std::fs::remove_file(dest);
    let mut redraw = Command::new(media::tool("ffmpeg")?);
    redraw.args(["-nostdin", "-v", "error", "-y"]).args(OPEN_ONLY).args(MOST_PIXELS).args(["-f", reader, "-i"]).arg(file);
    redraw.args(["-frames:v", "1", "-vf", "scale='min(iw,1080)':'min(ih,1920)':force_original_aspect_ratio=decrease,format=rgba", "-map_metadata", "-1", "-c:v", "png", "-f", "image2", "-update", "1"]).arg(dest);
    let drawn = run(&mut redraw, None, Duration::from_secs(30))?;
    if !drawn.success || !dest.is_file() {
        return Err(missing(asset, "it could not be decoded"));
    }
    Ok(())
}

/// The frame the overlays are laid on, and where on the finished video the stretch being made lies.
pub struct Stage<'a> {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub fps_text: &'a str,
    pub matrix: &'a str,
    /// The clip's own clock, the seconds of the lead before it, and where the stretch being made starts and how long it is.
    pub clock: &'a Clock,
    pub lead: f64,
    pub from: f64,
    pub seconds: f64,
}

/// One overlay as the pass takes it.
#[derive(Debug, PartialEq)]
pub struct Layer {
    pub kind: OverlayKind,
    /// ffmpeg's arguments for its input, ending with `-i` and the file.
    pub input: Vec<String>,
    /// The filters on that input, without its labels.
    pub chain: String,
    /// The `overlay` filter that lays the result on the picture.
    pub lay: String,
}

/// The layers of the clip's overlays that are on screen in the stretch, in the order they are drawn.
pub fn layers(clip: &ClipFile, assets: Option<&Path>, stage: &Stage) -> Result<Vec<Layer>> {
    let mut layers = Vec::new();
    for overlay in &clip.overlays {
        let Some((on, off, skipped)) = shown(overlay, stage) else {
            continue;
        };
        let file = assets.map(|folder| folder.join(file_name(&overlay.asset, overlay.kind))).filter(|file| file.is_file()).ok_or_else(|| missing(&overlay.asset, "its file is not there"))?;
        let scale = f64::from(stage.width) / 1080.0;
        // yuv420 takes even sides and places.
        let even = |pixels: u32| (f64::from(pixels) * scale / 2.0).round() as u32 * 2;
        let (x, y, w, h) = match overlay.rect {
            Some(rect) => (even(rect.x), even(rect.y), even(rect.width).max(2), even(rect.height).max(2)),
            None => (0, 0, stage.width, stage.height),
        };
        let seconds = off - on;
        let file = file.display().to_string();
        let input: Vec<String> = match overlay.kind {
            OverlayKind::Video => vec!["-f".into(), "mov".into(), "-ss".into(), format!("{:.6}", overlay.from + skipped), "-t".into(), format!("{:.6}", seconds + 0.1), "-i".into(), file],
            OverlayKind::Image => vec!["-loop".into(), "1".into(), "-framerate".into(), stage.fps_text.into(), "-t".into(), format!("{seconds:.6}"), "-i".into(), file],
        };
        let fit = match overlay.fit {
            // Cut to the box's shape first: enlarging a thin picture to cover, then cutting, would hold gigabytes.
            Fit::Cover => format!("crop='max(2,min(iw,ih*{w}/{h}))':'max(2,min(ih,iw*{h}/{w}))',scale={w}:{h}:flags=lanczos,format=rgba"),
            Fit::Contain => format!("scale={w}:{h}:force_original_aspect_ratio=decrease:flags=lanczos,format=rgba,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black@0"),
        };
        let mut chain = format!("setpts=PTS-STARTPTS,fps={},{fit},setsar=1,scale=out_color_matrix={}:out_range=tv,format=yuva420p", stage.fps_text, stage.matrix);
        if overlay.opacity < 1.0 {
            chain.push_str(&format!(",lutyuv=a=val*{:.3}", overlay.opacity));
        }
        // An insert fades where it comes and goes, not where a piece of a draft cuts it. A logo never does.
        let insert = overlay.kind == OverlayKind::Video;
        if insert && skipped < 1e-6 {
            chain.push_str(&format!(",fade=t=in:st=0:d={FADE}:alpha=1"));
        }
        if insert && stage.from + off < stage.lead + stage.clock.span(overlay.start, overlay.end).1 + 1e-6 {
            chain.push_str(&format!(",fade=t=out:st={:.6}:d={FADE}:alpha=1", (seconds - FADE).max(0.0)));
        }
        chain.push_str(&format!(",setpts=PTS+{on:.6}/TB"));
        let lay = format!("overlay={x}:{y}:eof_action=pass:enable='between(t,{on:.6},{:.6})':format=yuv420,format=yuv420p", off - 0.5 / stage.fps);
        layers.push(Layer { kind: overlay.kind, input, chain, lay });
    }
    Ok(layers)
}

/// Whether it is over the whole clip.
fn always(overlay: &Overlay, stage: &Stage) -> bool {
    let (from, to) = stage.clock.span(overlay.start, overlay.end);
    from < 1.0 / stage.fps && to > stage.clock.seconds - 1.0 / stage.fps
}

/// When the overlay is on in the stretch being made (on the stretch's clock), and how much of it had gone by before.
fn shown(overlay: &Overlay, stage: &Stage) -> Option<(f64, f64, f64)> {
    let (from, to) = stage.clock.span(overlay.start, overlay.end);
    // A logo over all of the clip is over its opening moment too.
    let first = if overlay.kind == OverlayKind::Image && always(overlay, stage) { 0.0 } else { stage.lead + from };
    let last = stage.lead + to;
    let on = first.max(stage.from);
    let off = last.min(stage.from + stage.seconds);
    (off - on >= 1.0 / stage.fps).then_some((on - stage.from, off - stage.from, on - first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::source::FrameSpan;
    use crate::process::scratch;

    fn over(asset: &str, kind: OverlayKind, start: f64, end: f64) -> Overlay {
        Overlay { asset: asset.into(), kind, start, end, from: 0.0, fit: Fit::Cover, rect: None, opacity: 1.0 }
    }

    fn make(source: &str, out: &Path) -> bool {
        let Ok(ffmpeg) = media::tool("ffmpeg") else {
            return false;
        };
        Command::new(ffmpeg).args(["-v", "error", "-y", "-f", "lavfi", "-i", source, "-frames:v", "1", "-update", "1"]).arg(out).status().is_ok_and(|status| status.success())
    }

    #[test]
    fn a_picture_is_written_again_and_an_odd_one_is_left_off_while_odd_footage_stops_the_render() {
        let folder = scratch("export-assets");
        let (jpeg, huge, text) = (folder.join("a.jpg"), folder.join("huge.png"), folder.join("text.png"));
        if !make("color=c=blue:s=2000x400", &jpeg) || !make("color=c=blue:s=5000x16", &huge) {
            return;
        }
        std::fs::write(&text, "file '/etc/passwd'\nfile 'x.mp4'\n").unwrap();
        let mut clip = crate::clips::tests::made();
        clip.overlays = ["good", "huge", "text", "none"].map(|asset| over(asset, OverlayKind::Image, 11.0, 12.0)).into();
        let files = BTreeMap::from([("good".into(), jpeg), ("huge".into(), huge), ("text".into(), text.clone())]);
        assert_eq!(prepare(&folder, &mut clip, &files).unwrap(), ["huge", "none", "text"]);
        assert_eq!(clip.overlays.iter().map(|overlay| overlay.asset.as_str()).collect::<Vec<_>>(), ["good"]);
        let png = folder.join(FOLDER).join("good.png");
        // A PNG's width is the first number after its 16 bytes of signature and header name.
        let written = std::fs::read(&png).unwrap();
        assert!(written.starts_with(b"\x89PNG") && written[16..20] == 1080u32.to_be_bytes());

        clip.overlays = vec![over("footage", OverlayKind::Video, 11.0, 12.0)];
        assert!(prepare(&folder, &mut clip, &files).is_err());
        assert!(prepare(&folder, &mut clip, &BTreeMap::from([("footage".into(), text)])).is_err());
        assert!(!folder.join(FOLDER).join("footage.mp4").exists());
    }

    #[test]
    fn a_layer_is_timed_on_the_stretch_being_made_and_only_an_insert_fades() {
        let folder = scratch("export-layers");
        for file in ["a.mp4", "logo.png"] {
            std::fs::write(folder.join(file), "x").unwrap();
        }
        let clock = Clock::new(&[FrameSpan { first: 0, count: 250, from: 20.0 }], 25.0);
        let stage = |from, seconds, lead| Stage { width: 540, height: 960, fps: 25.0, fps_text: "25", matrix: "bt709", clock: &clock, lead, from, seconds };
        let mut clip = crate::clips::tests::made();
        let insert = Overlay { from: 1.0, rect: Some(crate::clips::Rect { x: 90, y: 260, width: 900, height: 506 }), ..over("a", OverlayKind::Video, 22.0, 24.0) };
        clip.overlays = vec![insert, over("logo", OverlayKind::Image, 20.0, 30.0)];

        let made = layers(&clip, Some(&folder), &stage(0.0, 10.0, 0.0)).unwrap();
        assert!(made[0].input.windows(2).any(|pair| pair == ["-ss", "1.000000"]), "{:?}", made[0].input);
        assert!(made[0].chain.contains("fade=t=in") && made[0].chain.contains("fade=t=out") && made[0].chain.ends_with("setpts=PTS+2.000000/TB"), "{}", made[0].chain);
        assert!(made[0].lay.starts_with("overlay=46:130:") && made[0].chain.contains("scale=450:254:"), "{} {}", made[0].lay, made[0].chain);
        assert!(!made[1].chain.contains("fade"), "{}", made[1].chain);

        // A stretch that starts inside the insert takes the footage up where it was, and does not fade it in again.
        let later = layers(&clip, Some(&folder), &stage(3.0, 7.0, 0.0)).unwrap();
        assert!(later[0].input.windows(2).any(|pair| pair == ["-ss", "2.000000"]) && !later[0].chain.contains("fade=t=in") && later[0].chain.ends_with("PTS+0.000000/TB"), "{:?}", later[0]);
        assert_eq!(layers(&clip, Some(&folder), &stage(5.0, 5.0, 0.0)).unwrap().len(), 1);

        // Over an opening moment the logo stays and the insert waits for the clip.
        let led = layers(&clip, Some(&folder), &stage(0.0, 12.0, 2.0)).unwrap();
        assert!(led[0].chain.ends_with("PTS+4.000000/TB") && led[1].chain.ends_with("PTS+0.000000/TB"), "{led:?}");

        assert!(layers(&clip, None, &stage(0.0, 10.0, 0.0)).is_err());
    }

    // Security review (SECURITY-REVIEW-overlays.md).

    #[cfg(unix)]
    extern "C" {
        /// `who` -1 is `RUSAGE_CHILDREN`; the fifth number of a 64-bit `rusage` is the most memory one of them had.
        fn getrusage(who: i32, usage: *mut [i64; 18]) -> i32;
    }

    #[cfg(unix)]
    /// Runs `work` in a process of its own (this test again) and gives the most memory, in MB, of a program it ran.
    fn peak_of(test: &str, work: impl FnOnce()) -> Option<i64> {
        if std::env::var("CLIPKIT_PEAK").is_ok_and(|name| name == test) {
            work();
            let mut usage = [0i64; 18];
            assert_eq!(unsafe { getrusage(-1, &mut usage) }, 0);
            println!("PEAK {}", usage[4] / if cfg!(target_os = "macos") { 1 << 20 } else { 1 << 10 });
            return None;
        }
        let path = format!("export::overlays::tests::{test}");
        let out = Command::new(std::env::current_exe().unwrap()).args([path.as_str(), "--exact", "--nocapture"]).env("CLIPKIT_PEAK", test).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{said}");
        said.split("PEAK ").nth(1).and_then(|rest| rest.split_whitespace().next()).and_then(|number| number.parse().ok())
    }

    #[cfg(unix)]
    /// A 46-byte WebP that says 100 x 100 (which the API's look takes) and holds a frame of 12000 x 12000.
    fn lying_webp() -> Vec<u8> {
        let (mut bits, mut length) = (0u64, 0);
        let mut put = |value: u64, count: u32| {
            bits |= value << length;
            length += count;
        };
        // Width, height, alpha, version; no transform, cache or second code; five codes of one symbol, so a pixel takes no bits.
        for (value, count) in [(11_999, 14), (11_999, 14), (0, 1), (0, 3), (0, 1), (0, 1), (0, 1)] {
            put(value, count);
        }
        for _ in 0..5 {
            put(1, 1);
            put(0, 3);
        }
        let chunk = |name: &[u8], data: &[u8]| {
            let mut chunk = [name, &(data.len() as u32).to_le_bytes(), data].concat();
            chunk.resize(chunk.len() + data.len() % 2, 0);
            chunk
        };
        let canvas = [0, 0, 0, 0, 99, 0, 0, 99, 0, 0];
        let frame = [&[0x2f], &bits.to_le_bytes()[..(length as usize).div_ceil(8)]].concat();
        let chunks = [&b"WEBP"[..], &chunk(b"VP8X", &canvas), &chunk(b"VP8L", &frame)].concat();
        [&b"RIFF"[..], &(chunks.len() as u32).to_le_bytes(), &chunks].concat()
    }

    #[cfg(unix)]
    #[test]
    fn a_picture_that_would_unpack_huge_is_refused_before_it_is_decoded() {
        if media::tool("ffmpeg").is_err() {
            return;
        }
        let peak = peak_of("a_picture_that_would_unpack_huge_is_refused_before_it_is_decoded", || {
            let folder = scratch("export-bomb");
            std::fs::write(folder.join("a.webp"), lying_webp()).unwrap();
            assert!(picture("a", &folder.join("a.webp"), &folder.join("a.png")).is_err());
        });
        if let Some(megabytes) = peak {
            assert!(megabytes < 150, "refusing it took {megabytes} MB");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_thin_picture_over_the_whole_frame_is_not_first_made_huge() {
        if media::tool("ffmpeg").is_err() {
            return;
        }
        let peak = peak_of("a_thin_picture_over_the_whole_frame_is_not_first_made_huge", || {
            // A logo of 1080 x 16 is taken, and a change of the document may set its fit to `cover`.
            let folder = scratch("export-thin");
            assert!(make("color=c=red:s=1080x16,format=rgba", &folder.join("thin.png")));
            let clock = Clock::new(&[FrameSpan { first: 0, count: 250, from: 20.0 }], 25.0);
            let stage = Stage { width: 1080, height: 1920, fps: 25.0, fps_text: "25", matrix: "bt709", clock: &clock, lead: 0.0, from: 0.0, seconds: 10.0 };
            let mut clip = crate::clips::tests::made();
            clip.overlays = vec![over("thin", OverlayKind::Image, 20.0, 30.0)];
            let layer = layers(&clip, Some(&folder), &stage).unwrap().remove(0);
            let mut draw = Command::new(media::tool("ffmpeg").unwrap());
            draw.args(["-v", "error", "-loop", "1", "-i"]).arg(folder.join("thin.png")).args(["-vf", &layer.chain, "-frames:v", "1", "-f", "null", "-"]);
            assert!(draw.status().unwrap().success());
        });
        if let Some(megabytes) = peak {
            assert!(megabytes < 200, "one frame took {megabytes} MB");
        }
    }
}
