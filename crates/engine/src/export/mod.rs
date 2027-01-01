//! Export: a clip file turned into the finished vertical video, at 720p, 1080p or 4K.
//!
//! This part stands alone. Its input is the clip file, the picture it is cut from, the caption pictures and the clip's
//! finished sound track; its output is an MP4 and a check report. Nothing here makes captions or sound: [`batch`] is
//! what joins the phases for a whole video (and is the only part that knows about them).
//!
//! * [`plan`] reads the clip file and builds one ffmpeg job that cuts the kept parts on whole frames, crops and resizes
//!   each for its layout with a sharp method, stacks the panels, applies the zooms, lays the caption pictures over it and
//!   adds the sound.
//! * [`encode`] runs it, with progress and a way to stop it.
//! * [`check`] measures what came out: size, frame rate, length, sound, loudness.
//!
//! Two modes: [`Mode::Preview`] uses the Mac's hardware encoder for a quick look; [`Mode::Final`] uses x264 at a high
//! quality, keeping the source's frame rate and colour tags and giving the sound a high bitrate. A final export is
//! made [`Songs::With`] the clip's song under the voice (the default) or [`Songs::Clean`].

pub mod batch;
mod bound;
pub mod check;
pub(crate) mod cuts;
mod effects;
pub(crate) mod encode;
pub mod looks;
pub mod overlays;
mod mature;
pub(crate) mod plan;
mod reveal;
pub mod settings;
pub mod size;
pub mod source;
pub mod split;
pub mod stage;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};

pub use check::{Expected, Report};
pub use plan::{blur_fills, CaptionList, HEIGHT, WIDTH};
pub use settings::Settings;
pub use size::{available as available_sizes, Size};
pub use source::{aligned, probe, Picture};

use crate::clips::ClipFile;
use crate::paths;
use crate::problem::{Code, Problem};

/// How good a render is, against how long it takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// The Mac's hardware encoder: for a quick look.
    Preview,
    /// x264 at a high quality: the file to post.
    #[default]
    Final,
    /// Small and cheap, for the quick look while editing: never a file to post (see [`crate::preview`]).
    Draft,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Preview => "preview",
            Mode::Final => "final",
            Mode::Draft => "draft",
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "preview" => Ok(Mode::Preview),
            "final" => Ok(Mode::Final),
            _ => Err(
                Problem::new(Code::BadInput, format!("\"{text}\" is not an export mode."))
                    .fix("Use preview or final.")
                    .into(),
            ),
        }
    }
}

/// Whether a final export has the clip's song under the voice.
///
/// Licensing: the app ships only beds that may be redistributed (CC0), and never chooses one; the songs are the person's own, from the
/// music folder they set, and are never shipped.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Songs {
    /// The clip's chosen song mixed under the voice (ducked, its drop on the strongest line, at the mood's level), ready to post.
    #[default]
    With,
    /// The voice alone: the song is added in Instagram, as the card next to the video says.
    Clean,
}

impl Songs {
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "with" => Ok(Songs::With),
            "clean" => Ok(Songs::Clean),
            _ => Err(
                Problem::new(Code::BadInput, format!("\"{text}\" is not a music choice."))
                    .fix("Use with or clean.")
                    .into(),
            ),
        }
    }

    pub fn other(self) -> Self {
        match self {
            Songs::With => Songs::Clean,
            Songs::Clean => Songs::With,
        }
    }
}

/// A way to stop a render that is running, from another thread (the app's Cancel button). Clones share one switch.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Fails with [`Code::Cancelled`] once it has been set.
    pub fn check(&self) -> Result<()> {
        if self.is_cancelled() {
            return Err(Problem::cancelled().into());
        }
        Ok(())
    }

    pub(crate) fn flag(&self) -> &AtomicBool {
        &self.0
    }
}

/// How far a render has got.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub frames: i64,
    pub of: i64,
    /// Seconds of video made for each second that has passed.
    pub speed: f64,
}

impl Progress {
    pub fn fraction(&self) -> f64 {
        if self.of > 0 {
            (self.frames as f64 / self.of as f64).min(1.0)
        } else {
            0.0
        }
    }
}

/// Everything one clip's export is made from.
pub struct Inputs<'a> {
    pub clip: &'a ClipFile,
    /// The picture the clip is cut from, as [`probe`] read it.
    pub picture: &'a Picture,
    /// The folder `clipkit captions` made for this clip (its `list.json` and pictures). With none, no text is laid over the picture.
    pub captions: Option<&'a Path>,
    /// The clip's matte, when its style draws with one and it has one (`crate::matte`).
    pub matte: Option<plan::Standing<'a>>,
    /// The clip's finished sound track, made for [`aligned`] of the clip so that it is as long as the picture. With none, the
    /// video has no sound: a piece of a long clip, whose sound is laid on when the pieces are joined (see [`split`]).
    pub sound: Option<&'a Path>,
    pub out: &'a Path,
    pub mode: Mode,
    pub size: Size,
}

/// What a render made.
#[derive(Debug, Clone, PartialEq)]
pub struct Rendered {
    /// How long the render took.
    pub took: Duration,
    pub report: Report,
}

/// Renders the clip to `inputs.out` and checks the file that came out. The file is written under another name and given
/// its own only once it is whole, so that a render that stops leaves nothing that looks finished. `on_progress` hears
/// how far it has got; setting `cancel` stops it, which comes back as [`Code::Cancelled`].
pub fn render(
    home: &Path,
    inputs: &Inputs,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Rendered> {
    render_with(home, inputs, None, cancel, on_progress)
}

/// [`render`], with the folder of the checked assets of the clip's overlays (`overlays::prepare`).
pub fn render_with(
    home: &Path,
    inputs: &Inputs,
    assets: Option<&Path>,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Rendered> {
    let settings = Settings::load(home)?;
    let list = inputs
        .captions
        .map(|folder| Ok::<_, anyhow::Error>((folder, read_captions(folder)?)))
        .transpose()?;
    let partial = paths::partial(inputs.out);
    if let Some(folder) = inputs.out.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let started = Instant::now();
    let made = paths::in_scratch_dir("export", |scratch| {
        let listing = scratch.join("captions.ffconcat");
        let wanted = plan::Wanted {
            clip: inputs.clip,
            picture: inputs.picture,
            captions: list.as_ref().map(|(folder, list)| (*folder, list)),
            assets,
            matte: inputs.matte,
            sound: inputs.sound,
            window: None,
            stage: plan::Stage::Whole,
            base: None,
            out: &partial,
            listing_path: &listing,
            mode: inputs.mode,
            size: inputs.size,
            encoders: encode::encoders()?,
        };
        let job = plan::build(&wanted, &settings)?;
        if let Some(text) = &job.listing {
            std::fs::write(&listing, text)?;
        }
        if let Some(text) = &job.behind {
            std::fs::write(plan::behind_listing(&listing), text)?;
        }
        let began = Instant::now();
        encode::run_plan(&job, cancel, &mut |frames| {
            let seconds = began.elapsed().as_secs_f64().max(0.001);
            on_progress(Progress {
                frames,
                of: job.frames,
                speed: frames as f64 / inputs.picture.fps_value() / seconds,
            });
        })?;
        check::check(
            &partial,
            Expected {
                size: inputs.size,
                shape: inputs.clip.shape(),
                fps: inputs.picture.fps_value(),
                frames: job.frames,
                // The video is made of whole frames: the lead's and the clip's are each rounded to them, so the length to expect is that of the clip moved
                // onto its frames, which is what the job and the sound are made from, and not the lead's unframed seconds added to the clip's.
                seconds: aligned(inputs.clip, inputs.picture).video_seconds() + job.extra_seconds,
                sound: inputs.sound.is_some(),
            },
            &settings.checks,
        )
    });
    // Whatever went wrong, nothing that looks finished is left behind.
    let report = made.inspect_err(|_| {
        let _ = std::fs::remove_file(&partial);
    })?;
    paths::finish(inputs.out)?;
    crate::credits::charge_render(report.seconds);
    Ok(Rendered {
        took: started.elapsed(),
        report,
    })
}

pub(crate) fn read_captions(folder: &Path) -> Result<CaptionList> {
    Ok(read_captions_stamped(folder)?.0)
}

/// The list of a folder of caption pictures, read once, with a print of the file itself (for the fingerprint of an export).
pub(crate) fn read_captions_stamped(folder: &Path) -> Result<(CaptionList, u64)> {
    let missing = || {
        Problem::new(
            Code::NoCaptions,
            format!("There are no caption pictures in {}.", folder.display()),
        )
        .fix("Draw the captions first.")
    };
    let text = std::fs::read_to_string(folder.join("list.json")).map_err(|_| missing())?;
    let list: CaptionList = serde_json::from_str(&text).map_err(|_| missing())?;
    // The pictures are plain names inside the folder: a name with a slash would be a way out of it (the list is read with `-safe 0`).
    let plain = |name: &str| {
        !name.is_empty()
            && !name.contains(['/', '\\'])
            && !name.starts_with('.')
            && !name.chars().any(char::is_control)
    };
    if list.frames.is_empty()
        || list
            .frames
            .iter()
            .any(|frame| !plain(&frame.file) || !folder.join(&frame.file).is_file())
        || list.ticker.as_ref().is_some_and(|strip| !plain(&strip.file) || !folder.join(&strip.file).is_file())
    {
        return Err(missing().into());
    }
    Ok((list, crate::intake::fnv1a(text.as_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{Fit, Overlay, OverlayKind, Rect};
    use crate::intake::media::tool;
    use crate::process::scratch;
    use serde_json::json;
    use std::path::PathBuf;
    use std::process::Command;

    fn ffmpeg(args: &[&str]) -> bool {
        tool("ffmpeg").is_ok_and(|program| {
            Command::new(program)
                .args(["-v", "error", "-y"])
                .args(args)
                .status()
                .is_ok_and(|status| status.success())
        })
    }

    /// An 8 second 1920 x 1080 picture, a 20 ms tick of sound, a caption picture, and a clip file that crops the middle of the picture.
    fn set_up(folder: &Path) -> Option<(ClipFile, PathBuf, PathBuf, PathBuf)> {
        let (video, sound, captions) = (
            folder.join("section.mp4"),
            folder.join("sound.wav"),
            folder.join("captions"),
        );
        std::fs::create_dir_all(&captions).ok()?;
        let made_all = ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=1920x1080:rate=25:duration=8",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            video.to_str()?,
        ]) && ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=red@0.6:s=1080x1920,format=rgba",
            "-frames:v",
            "1",
            captions.join("0000.png").to_str()?,
        ]) && ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            "color=c=black@0.0:s=1080x1920,format=rgba",
            "-frames:v",
            "1",
            captions.join("blank.png").to_str()?,
        ]);
        // A tone, made as loud as the sound mix makes every clip.
        let tone = |volume: f64| {
            ffmpeg(&[
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=300:duration=3.6",
                "-af",
                &format!("volume={volume}dB,aformat=channel_layouts=stereo"),
                "-ar",
                "48000",
                sound.to_str().unwrap_or_default(),
            ])
        };
        if !made_all || !tone(0.0) {
            return None;
        }
        let (lufs, _) = crate::sounds::loudness(&sound).ok()?;
        if !tone(crate::sounds::TARGET_LUFS - lufs) {
            return None;
        }
        std::fs::write(captions.join("list.json"), json!({"frames": [{"start": 0.0, "end": 1.0, "file": "blank.png"}, {"start": 1.0, "end": 2.0, "file": "0000.png"}, {"start": 2.0, "end": 3.6, "file": "blank.png"}]}).to_string()).ok()?;
        let mut clip = made();
        clip.video.width = 1920;
        clip.video.height = 1080;
        clip.parts[0].layout = "speaker_focus".into();
        clip.parts[0].crop.insert(
            "picture".into(),
            Rect {
                x: 600,
                y: 0,
                width: 606,
                height: 1080,
            },
        );
        clip.parts[0].crop.insert(
            "focus".into(),
            Rect {
                x: 700,
                y: 200,
                width: 200,
                height: 300,
            },
        );
        clip.layout_settings
            .entry("speaker_focus".into())
            .or_default()
            .insert(
                "placement".into(),
                json!({"picture": {"x": 0, "y": 0, "width": 1080, "height": 1920}}),
            );
        clip.zooms = vec![
            crate::clips::Zoom {
                at: 10.88,
                zoom: 1.12,
            },
            crate::clips::Zoom {
                at: 11.9,
                zoom: 1.0,
            },
        ];
        Some((clip, video, sound, captions))
    }

    #[test]
    fn a_clip_is_rendered_in_both_modes_and_passes_its_own_checks() {
        let folder = scratch("export-render");
        let Some((clip, video, sound, captions)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        let aligned_clip = aligned(&clip, &picture);
        // The sound is as long as the picture, since it was cut from the same frames.
        assert!((aligned_clip.seconds() - 88.0 / 25.0).abs() < 1e-9);
        let home = folder.join("home");
        for mode in [Mode::Preview, Mode::Final] {
            let out = folder.join(format!("{}.mp4", mode.name()));
            let mut last = 0.0;
            let made = render(
                &home,
                &Inputs {
                    clip: &clip,
                    picture: &picture,
                    captions: Some(&captions), matte: None,
                    sound: Some(&sound),
                    out: &out,
                    mode,
                    size: Size::P1080,
                },
                &Cancel::default(),
                &mut |progress| last = progress.fraction(),
            )
            .unwrap();
            let report = &made.report;
            assert!(report.passed(), "{mode:?}: {:?}", report.problems);
            assert_eq!(
                (report.width, report.height, report.frames),
                (1080, 1920, 88)
            );
            assert!((report.fps - 25.0).abs() < 1e-9 && last > 0.9, "{last}");
            assert!(
                out.is_file() && !paths::partial(&out).exists(),
                "only the finished file is left"
            );
        }
    }

    #[test]
    fn a_clip_that_opens_with_its_best_moment_is_rendered_with_the_lead_and_the_clip_and_passes_its_checks_when_neither_is_on_a_frame() {
        let folder = scratch("export-lead");
        let Some((mut clip, video, sound, _)) = set_up(&folder) else {
            return;
        };
        // 24 seconds of picture (9 to 33 s of the source) and the sound of the video: the lead and the clip, as loud as the sound mix makes every clip.
        let tone = |volume: f64| {
            ffmpeg(&[
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=300:duration=26.2",
                "-af",
                &format!("volume={volume}dB,aformat=channel_layouts=stereo"),
                "-ar",
                "48000",
                sound.to_str().unwrap_or_default(),
            ])
        };
        if !ffmpeg(&["-f", "lavfi", "-i", "testsrc2=size=1920x1080:rate=25:duration=24", "-c:v", "libx264", "-pix_fmt", "yuv420p", video.to_str().unwrap()]) || !tone(0.0) {
            return;
        }
        let Ok((lufs, _)) = crate::sounds::loudness(&sound) else {
            return;
        };
        if !tone(crate::sounds::TARGET_LUFS - lufs) {
            return;
        }
        // The clip is 20.022 s (500.55 frames of 25 a second, so 501), its best moment 18.018 to 24.042 s of the source: 6.024 s, which is 150.6 frames, and is
        // cut from frame 225 (225.45) to 376 (376.05): 151 frames. The two roundings together are 0.4 frames more than the seconds that were asked for.
        clip.kept = vec![crate::clips::Span { start: 10.0, end: 30.022 }];
        clip.cuts.clear();
        clip.zooms.clear();
        clip.recipe = Some(serde_json::from_value(json!({"name": "x", "best_first": true})).unwrap());
        clip.best_moment = Some(crate::clips::BestMoment { start: 18.018, end: 24.042, by: crate::clips::MomentBy::Manual });
        let picture = probe(&video, 9.0).unwrap();
        let moved = aligned(&clip, &picture);
        assert!((moved.lead_seconds() - 151.0 / 25.0).abs() < 1e-6 && (moved.seconds() - 501.0 / 25.0).abs() < 1e-6, "{} {}", moved.lead_seconds(), moved.seconds());
        let out = folder.join("lead.mp4");
        let made = render(
            &folder.join("home"),
            &Inputs { clip: &clip, picture: &picture, captions: None, matte: None, sound: Some(&sound), out: &out, mode: Mode::Preview, size: Size::P1080 },
            &Cancel::default(),
            &mut |_| {},
        )
        .unwrap();
        let report = &made.report;
        assert!(report.passed(), "{:?}", report.problems);
        // The frames of the lead and the frames of the clip, and a sound as long as the picture.
        assert_eq!(report.frames, 151 + 501);
        assert!(report.has_audio && (report.seconds - 652.0 / 25.0).abs() < 0.05, "{}", report.seconds);
    }

    #[test]
    fn a_clip_with_a_recipe_is_rendered_with_its_opening_fade_and_end_card_and_passes_the_checks() {
        let folder = scratch("export-recipe");
        let Some((mut clip, video, sound, captions)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        // The handle's picture is a red square: the card shows it on black after the clip.
        let handle = captions.join("endcard.png");
        assert!(ffmpeg(&["-f", "lavfi", "-i", "color=c=red:s=1080x1920,format=rgba", "-frames:v", "1", handle.to_str().unwrap()]));
        std::fs::write(
            captions.join("list.json"),
            json!({"frames": [{"start": 0.0, "end": 3.6, "file": "blank.png"}], "endcard": "endcard.png"}).to_string(),
        )
        .unwrap();
        clip.recipe = Some(
            serde_json::from_value(json!({
                "name": "x",
                "opening": {"kind": "vertical_open", "seconds": 1.0, "start_height": 0.05},
                "ending": {"fade_out": 0.3, "card": {"seconds": 1.0, "text": "@me"}}
            }))
            .unwrap(),
        );
        let out = folder.join("recipe.mp4");
        let made = render(
            &folder.join("home"),
            &Inputs { clip: &clip, picture: &picture, captions: Some(&captions), matte: None, sound: Some(&sound), out: &out, mode: Mode::Preview, size: Size::P1080 },
            &Cancel::default(),
            &mut |_| {},
        )
        .unwrap();
        // 88 frames of clip and 25 of card; the sound was padded with silence to the picture's length.
        assert!(made.report.passed(), "{:?}", made.report.problems);
        assert_eq!(made.report.frames, 88 + 25);
        assert!(made.report.has_audio);
        // The first frame is black (the opening's lead), and the card is black with the picture on it.
        let frame = |at: f64| {
            let out = std::process::Command::new(crate::intake::media::tool("ffmpeg").unwrap())
                .args(["-v", "error", "-ss", &format!("{at}"), "-i"])
                .arg(&out)
                .args(["-frames:v", "1", "-vf", "scale=8:16,format=gray", "-f", "rawvideo", "-"])
                .output()
                .unwrap();
            out.stdout
        };
        assert!(frame(0.0).iter().all(|luma| *luma < 20), "the first frame is black");
        assert!(frame(1.2).iter().any(|luma| *luma > 60), "the picture is there after the opening");
        let card = frame(3.52 + 0.6);
        assert!(card.iter().any(|luma| *luma > 25), "the card's picture is on it");
    }

    #[test]
    fn footage_is_cut_in_under_the_captions_and_the_logo_stays_over_them() {
        let folder = scratch("export-overlays");
        let Some((mut clip, video, sound, captions)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        let (footage, logo) = (folder.join("stock.mp4"), folder.join("logo.png"));
        assert!(ffmpeg(&["-f", "lavfi", "-i", "color=c=0x8040c0:s=640x360:r=30:d=4", "-pix_fmt", "yuv420p", footage.to_str().unwrap()]));
        assert!(ffmpeg(&["-f", "lavfi", "-i", "color=c=0x20c0a0:s=300x300,format=rgba", "-frames:v", "1", "-update", "1", logo.to_str().unwrap()]));
        // The captions are a red wash over all of the frame for all of the clip.
        std::fs::write(captions.join("list.json"), json!({"frames": [{"start": 0.0, "end": 3.6, "file": "0000.png"}]}).to_string()).unwrap();
        let over = |asset: &str, kind, start, end, rect| Overlay { asset: asset.into(), kind, start, end, from: 0.5, fit: Fit::Cover, rect: Some(rect), opacity: 1.0 };
        let (first, last) = (clip.kept[0].start, clip.kept.last().unwrap().end);
        clip.overlays = vec![
            over("stock", OverlayKind::Video, 11.0, 12.0, Rect { x: 90, y: 260, width: 900, height: 506 }),
            over("brand_logo", OverlayKind::Image, first, last, Rect { x: 48, y: 1656, width: 216, height: 216 }),
        ];
        let files = std::collections::BTreeMap::from([("stock".into(), footage), ("brand_logo".into(), logo)]);
        assert!(overlays::prepare(&folder, &mut clip, &files).unwrap().is_empty());
        let out = folder.join("overlays.mp4");
        let made = render_with(
            &folder.join("home"),
            &Inputs { clip: &clip, picture: &picture, captions: Some(&captions), matte: None, sound: Some(&sound), out: &out, mode: Mode::Preview, size: Size::P1080 },
            Some(&folder.join(overlays::FOLDER)),
            &Cancel::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(made.report.passed(), "{:?}", made.report.problems);
        assert_eq!(made.report.frames, 88);
        let raw = std::process::Command::new(tool("ffmpeg").unwrap())
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args(["-vf", "scale=108:192:flags=area,format=rgb24", "-f", "rawvideo", "-"])
            .output()
            .unwrap()
            .stdout;
        let frames: Vec<&[u8]> = raw.chunks(108 * 192 * 3).collect();
        let is = |frame: &[u8], x: usize, y: usize, colour: [u8; 3]| {
            let pixel = &frame[(y * 108 + x) * 3..][..3];
            pixel.iter().zip(colour).all(|(got, want)| got.abs_diff(want) < 20)
        };
        assert!(frames.iter().all(|frame| is(frame, 15, 176, [0x20, 0xc0, 0xa0])), "the logo is over the captions in every frame");
        // The footage under the wash, in the box asked for and not outside it: a second of it, less the fades.
        let on: Vec<usize> = frames.iter().enumerate().filter(|(_, frame)| is(frame, 54, 51, [204, 26, 77])).map(|(n, _)| n).collect();
        assert!((16..=25).contains(&on.len()) && on.windows(2).all(|pair| pair[1] == pair[0] + 1), "{on:?}");
        assert!(frames.iter().all(|frame| !is(frame, 54, 100, [204, 26, 77])), "it stays in its box");
    }

    #[test]
    fn a_stretch_of_one_frame_keeps_its_frame_and_the_clip_keeps_every_frame_after_it() {
        let folder = scratch("export-one-frame");
        let Some((mut clip, video, sound, captions)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        let zoom = |at, zoom| crate::clips::Zoom { at, zoom };
        // A zoom that is on for a single frame, at the start of the second kept part (10.88 s, frame 47 of the picture), as a
        // zoom that hides a cut is: `concat` counts a one-frame stretch as no time, so a frame was lost after it. And one
        // for the last frame of the clip, which has no frame after it.
        for (n, zooms) in [
            vec![zoom(10.88, 1.12), zoom(10.915, 1.0)],
            vec![zoom(16.085, 1.12)],
        ]
        .into_iter()
        .enumerate()
        {
            clip.zooms = zooms;
            let shown = plan::stretches(&clip, &source::frame_spans(&clip, &picture), 25.0);
            assert!(shown.iter().any(|stretch| stretch.frames == 1), "{shown:?}");
            let out = folder.join(format!("one-{n}.mp4"));
            let made = render(
                &folder.join("home"),
                &Inputs {
                    clip: &clip,
                    picture: &picture,
                    captions: Some(&captions), matte: None,
                    sound: Some(&sound),
                    out: &out,
                    mode: Mode::Final,
                    size: Size::P1080,
                },
                &Cancel::default(),
                &mut |_| {},
            )
            .unwrap();
            assert!(made.report.passed(), "{n}: {:?}", made.report.problems);
            assert_eq!(made.report.frames, 88, "{n}");
        }
    }

    #[test]
    fn a_clip_whose_last_part_was_moved_to_the_front_is_rendered_with_every_frame_where_it_now_plays() {
        let folder = scratch("export-moved");
        let Some((mut clip, video, sound, _)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        clip.zooms.clear();
        let render_to = |clip: &ClipFile, name: &str| {
            let out = folder.join(name);
            let made = render(
                &folder.join("home"),
                &Inputs { clip, picture: &picture, captions: None, matte: None, sound: Some(&sound), out: &out, mode: Mode::Preview, size: Size::P1080 },
                &Cancel::default(),
                &mut |_| {},
            )
            .unwrap();
            assert!(made.report.passed(), "{:?}", made.report.problems);
            assert_eq!(made.report.frames, 88);
            out
        };
        let straight = render_to(&clip, "straight.mp4");
        // The straight clip has 14, 43 and 31 frames (of 88); moved, the 31 of 14.88-16.12 come first, then 14 and 43.
        clip.kept.rotate_right(1);
        clip.cuts.rotate_right(1);
        (clip.cuts[0].earliest, clip.cuts[0].latest) = (clip.kept[0].end, clip.kept[1].start);
        (clip.cuts[1].earliest, clip.cuts[1].latest) = (clip.kept[1].end, clip.kept[2].start);
        let moved = render_to(&clip, "moved.mp4");
        let frame = |file: &Path, number: u32| {
            std::process::Command::new(crate::intake::media::tool("ffmpeg").unwrap())
                .args(["-v", "error", "-i"])
                .arg(file)
                .args(["-vf", &format!("select=eq(n\\,{number}),scale=90:160,format=gray"), "-frames:v", "1", "-f", "rawvideo", "-"])
                .output()
                .unwrap()
                .stdout
        };
        let apart = |a: &[u8], b: &[u8]| a.iter().zip(b).map(|(a, b)| f64::from(a.abs_diff(*b))).sum::<f64>() / a.len() as f64;
        for (now, before) in [(0, 57), (20, 77), (31, 0), (50, 19), (87, 56)] {
            let (got, wanted) = (frame(&moved, now), frame(&straight, before));
            assert!(got.len() == 90 * 160 && wanted.len() == got.len());
            assert!(apart(&got, &wanted) < 2.0, "frame {now} is not frame {before} of the straight clip: {}", apart(&got, &wanted));
        }
        assert!(apart(&frame(&moved, 0), &frame(&straight, 0)) > 2.0, "the pictures differ from frame to frame, so the check means something");
    }

    #[test]
    fn every_effect_is_drawn_in_the_one_pass_and_the_render_still_passes_its_checks() {
        use crate::clips::{Effect, EffectKind::*};
        let folder = scratch("export-effects");
        let Some((mut clip, video, sound, captions)) = set_up(&folder) else {
            return;
        };
        // The clip's kept parts: 9.88-10.42, 10.88-12.62 and 14.88-16.12 of a picture that starts at 9.0, so 0 to 3.6 s long.
        // One effect of each kind, some over a cut (a zoom and a look), and a second look-free stretch for the partial look.
        for effect in [
            Effect::new(Zoom, 10.3, 11.3),
            Effect::new(PushIn, 11.5, 12.5),
            Effect::new(Shake, 15.0, 15.4),
            Effect::new(Flash, 10.9, 11.2),
            Effect::new(Whip, 12.2, 12.6),
            Effect::new(ProgressBar, 9.88, 16.12),
            Effect::new(Look, 10.0, 15.0).with("name", json!("film")),
        ] {
            clip.add_effect(effect).unwrap();
        }
        let picture = probe(&video, 9.0).unwrap();
        let home = folder.join("home");
        let mut sizes = Vec::new();
        for mode in [Mode::Preview, Mode::Final] {
            let out = folder.join(format!("fx-{}.mp4", mode.name()));
            let made = render(
                &home,
                &Inputs {
                    clip: &clip,
                    picture: &picture,
                    captions: Some(&captions), matte: None,
                    sound: Some(&sound),
                    out: &out,
                    mode,
                    size: Size::P720,
                },
                &Cancel::default(),
                &mut |_| {},
            )
            .unwrap();
            assert!(made.report.passed(), "{mode:?}: {:?}", made.report.problems);
            assert_eq!((made.report.width, made.report.frames), (720, 88));
            sizes.push(out);
        }
        // And without captions, with the progress bar last.
        let out = folder.join("fx-nocaptions.mp4");
        let made = render(
            &home,
            &Inputs {
                clip: &clip,
                picture: &picture,
                captions: None, matte: None,
                sound: Some(&sound),
                out: &out,
                mode: Mode::Preview,
                size: Size::P1080,
            },
            &Cancel::default(),
            &mut |_| {},
        )
        .unwrap();
        assert!(made.report.passed(), "{:?}", made.report.problems);
    }

    #[test]
    fn every_size_is_rendered_at_its_own_pixels_and_passes_its_own_checks() {
        let folder = scratch("export-sizes");
        let Some((clip, video, sound, captions)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        for size in size::ALL {
            let out = folder.join(format!("{}.mp4", size.width()));
            let made = render(
                &folder.join("home"),
                &Inputs {
                    clip: &clip,
                    picture: &picture,
                    captions: Some(&captions), matte: None,
                    sound: Some(&sound),
                    out: &out,
                    mode: Mode::Preview,
                    size,
                },
                &Cancel::default(),
                &mut |_| {},
            )
            .unwrap();
            assert!(made.report.passed(), "{size:?}: {:?}", made.report.problems);
            assert_eq!(
                (made.report.width, made.report.height, made.report.frames),
                (size.width(), size.height(), 88)
            );
        }
    }

    #[test]
    fn a_render_can_be_stopped_and_leaves_nothing_behind() {
        let folder = scratch("export-cancel");
        let Some((clip, video, sound, captions)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        let (cancel, out) = (Cancel::default(), folder.join("stopped.mp4"));
        cancel.cancel();
        let error = render(
            &folder.join("home"),
            &Inputs {
                clip: &clip,
                picture: &picture,
                captions: Some(&captions), matte: None,
                sound: Some(&sound),
                out: &out,
                mode: Mode::Final,
                size: Size::P1080,
            },
            &cancel,
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(Problem::of(&error).code, Code::Cancelled);
        assert!(!out.exists() && !paths::partial(&out).exists());
    }

    #[test]
    fn missing_caption_pictures_are_a_plain_problem() {
        let folder = scratch("export-no-captions");
        let Some((clip, video, sound, _)) = set_up(&folder) else {
            return;
        };
        let picture = probe(&video, 9.0).unwrap();
        let empty = folder.join("none");
        std::fs::create_dir_all(&empty).unwrap();
        let error = render(
            &folder.join("home"),
            &Inputs {
                clip: &clip,
                picture: &picture,
                captions: Some(&empty), matte: None,
                sound: Some(&sound),
                out: &folder.join("x.mp4"),
                mode: Mode::Preview,
                size: Size::P1080,
            },
            &Cancel::default(),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(Problem::of(&error).code, Code::NoCaptions);
    }

    #[test]
    fn modes_are_named_and_read_back() {
        assert_eq!(Mode::parse("final").unwrap(), Mode::Final);
        assert_eq!(Mode::parse("preview").unwrap().name(), "preview");
        assert_eq!(
            Problem::of(&Mode::parse("best").unwrap_err()).code,
            Code::BadInput
        );
        assert_eq!((Songs::default(), Songs::parse("clean").unwrap()), (Songs::With, Songs::Clean));
        assert_eq!(Problem::of(&Songs::parse("some").unwrap_err()).code, Code::BadInput);
    }
}
