use super::*;
use crate::clips::tests::made;
use crate::clips::{Effect, EffectKind, Rect, Zoom};
use crate::export::plan::{CaptionFrame, Encoders};
use crate::export::source::Colour;
use crate::process::scratch;
use serde_json::json;
use std::process::Command;

fn picture(file: &Path) -> Picture {
    Picture {
        file: file.to_path_buf(),
        source_start: 9.0,
        width: 1920,
        height: 1080,
        fps: (25, 1),
        first_frame_at: 0.0,
        colour: Colour::standard(),
    }
}

/// The clip of the export's own tests (3 kept parts, 88 frames at 25 a second), planned to crop the middle of the picture.
fn clip() -> ClipFile {
    let mut clip = made();
    clip.video.width = 1920;
    clip.video.height = 1080;
    clip.parts[0].layout = "speaker_focus".into();
    let rect = |x, y, width, height| Rect {
        x,
        y,
        width,
        height,
    };
    clip.parts[0]
        .crop
        .insert("picture".into(), rect(600, 0, 606, 1080));
    clip.parts[0]
        .crop
        .insert("focus".into(), rect(700, 200, 200, 300));
    clip.layout_settings
        .entry("speaker_focus".into())
        .or_default()
        .insert(
            "placement".into(),
            json!({"picture": {"x": 0, "y": 0, "width": 1080, "height": 1920}}),
        );
    clip
}

/// Caption pictures of `size` wide (their content is only a name here), shown half a second each, one after the other.
fn captions(folder: &Path, size: u32) -> CaptionList {
    std::fs::create_dir_all(folder).unwrap();
    for n in 0..8 {
        std::fs::write(folder.join(format!("{n}.png")), format!("picture {n}")).unwrap();
    }
    CaptionList {
        frames: (0..8)
            .map(|n| CaptionFrame {
                start: n as f64 * 0.5,
                end: (n + 1) as f64 * 0.5,
                file: format!("{n}.png"),
            })
            .collect(),
        width: Some(size),
        endcard: None,
        ticker: None,
        ..Default::default()
    }
}

fn settings() -> Settings {
    let mut settings = Settings::load(Path::new("/no/such/home")).unwrap();
    // Pieces of a second, so that the little clip has several.
    settings.draft.piece_seconds = 1.0;
    settings.draft.shortest_piece_seconds = 0.4;
    settings
}

fn sound() -> Sound {
    Sound {
        file: "/none/sound.m4a".into(),
        key: "sound".into(),
        kept: true,
        took: Duration::ZERO,
    }
}

/// The name of each piece of the look of `clip`, in order.
fn names(clip: &ClipFile, folder: &Path, list: &CaptionList, size: Size) -> Vec<String> {
    let picture = picture(Path::new("/none/section.mp4"));
    plan_pieces(&Material {
        clip,
        picture: &picture,
        captions: folder,
        list,
        matte: None,
        sound: &sound(),
        work: folder,
        settings: &settings(),
        size,
        keyframes: &[0],
        encoders: Encoders {
            x264: true,
            videotoolbox: true,
            hevc_videotoolbox: true,
        },
    })
    .unwrap()
    .into_iter()
    .map(|piece| piece.piece.key)
    .collect()
}

/// The name of the picture each piece is made from.
fn bases(clip: &ClipFile, folder: &Path, list: &CaptionList, size: Size) -> Vec<String> {
    let picture = picture(Path::new("/none/section.mp4"));
    plan_pieces(&Material {
        clip,
        picture: &picture,
        captions: folder,
        list,
        matte: None,
        sound: &sound(),
        work: folder,
        settings: &settings(),
        size,
        keyframes: &[0],
        encoders: Encoders {
            x264: true,
            videotoolbox: true,
            hevc_videotoolbox: true,
        },
    })
    .unwrap()
    .into_iter()
    .map(|piece| piece.base.unwrap().key)
    .collect()
}

fn changed(before: &[String], after: &[String]) -> Vec<usize> {
    assert_eq!(
        before.len(),
        after.len(),
        "the pieces are cut in the same places"
    );
    (0..before.len())
        .filter(|n| before[*n] != after[*n])
        .collect()
}

#[test]
fn an_effect_makes_again_only_the_piece_it_is_in_and_taking_it_away_gives_the_old_pieces_back() {
    let folder = scratch("preview-effect");
    let list = captions(&folder, 540);
    let mut clip = clip();
    let before = names(&clip, &folder, &list, Size::P540);
    assert!(before.len() >= 4, "{before:?}");
    // 11.0 to 11.8 of the source is 0.64 to 1.44 s into the clip: inside the second piece.
    clip.add_effect(Effect::new(EffectKind::Zoom, 11.0, 11.8))
        .unwrap();
    let with = names(&clip, &folder, &list, Size::P540);
    assert_eq!(changed(&before, &with), [1]);
    // A flash in the last piece changes that one too, and no other.
    clip.add_effect(Effect::new(EffectKind::Flash, 15.5, 15.8))
        .unwrap();
    let both = names(&clip, &folder, &list, Size::P540);
    assert_eq!(changed(&with, &both), [both.len() - 1]);
    clip.replace_effects(Vec::new()).unwrap();
    assert_eq!(names(&clip, &folder, &list, Size::P540), before);
}

#[test]
fn a_look_over_the_whole_clip_or_a_new_layout_makes_every_piece_again() {
    let folder = scratch("preview-look");
    let list = captions(&folder, 540);
    let mut clip = clip();
    let before = names(&clip, &folder, &list, Size::P540);
    clip.add_effect(Effect::new(EffectKind::Look, 9.88, 16.12).with("name", json!("warm")))
        .unwrap();
    let looked = names(&clip, &folder, &list, Size::P540);
    assert_eq!(changed(&before, &looked).len(), before.len());
    // The same crop moved: every piece is cut from another part of the picture.
    clip.replace_effects(Vec::new()).unwrap();
    clip.parts[0].crop.insert(
        "picture".into(),
        Rect {
            x: 700,
            y: 0,
            width: 606,
            height: 1080,
        },
    );
    assert_eq!(
        changed(&before, &names(&clip, &folder, &list, Size::P540)).len(),
        before.len()
    );
    // And the same clip at another size is not the same pieces.
    assert_eq!(
        changed(
            &before,
            &names(&made_like(), &folder, &captions(&folder, 720), Size::P720)
        )
        .len(),
        before.len()
    );
}

fn made_like() -> ClipFile {
    clip()
}

#[test]
fn caption_pictures_are_told_apart_by_what_they_hold_and_only_the_pieces_that_show_a_changed_one_change(
) {
    let folder = scratch("preview-captions");
    let list = captions(&folder, 540);
    let clip = clip();
    let before = names(&clip, &folder, &list, Size::P540);
    // Drawing the same pictures again (new files, same bytes) changes nothing.
    for n in 0..8 {
        std::fs::write(folder.join(format!("{n}.png")), format!("picture {n}")).unwrap();
    }
    assert_eq!(names(&clip, &folder, &list, Size::P540), before);
    // One picture, on screen from 2.5 to 3.0 s, drawn differently: only the piece that shows it is made again.
    std::fs::write(folder.join("5.png"), "picture five, redrawn").unwrap();
    let after = names(&clip, &folder, &list, Size::P540);
    let touched = changed(&before, &after);
    assert_eq!(touched.len(), 1, "{touched:?}");
}

#[test]
fn a_cut_leaves_the_pieces_before_it_and_the_picture_a_piece_is_cut_from_decides_its_name() {
    let folder = scratch("preview-cut");
    let list = captions(&folder, 540);
    let mut clip = clip();
    let before = names(&clip, &folder, &list, Size::P540);
    // Cut a bit out of the last kept part (15.0 to 15.4 s of the source).
    clip.cut_range(15.0, 15.4, crate::clips::CutReason::Hand)
        .unwrap();
    let after = names(&clip, &folder, &list, Size::P540);
    // The first pieces are the same: nothing about them is in the cut.
    assert_eq!(before[..2], after[..2]);
    assert_ne!(before.last(), after.last());
    // Another picture file (or the same one changed) is another set of pieces.
    let other = {
        let mut moved = picture(Path::new("/none/other.mp4"));
        moved.source_start = 9.0;
        plan_pieces(&Material {
            clip: &clip,
            picture: &moved,
            captions: &folder,
            list: &list,
            matte: None,
            sound: &sound(),
            work: &folder,
            settings: &settings(),
            size: Size::P540,
            keyframes: &[0],
            encoders: Encoders {
                x264: true,
                videotoolbox: true,
                hevc_videotoolbox: true,
            },
        })
        .unwrap()
        .into_iter()
        .map(|piece| piece.piece.key)
        .collect::<Vec<_>>()
    };
    assert_eq!(changed(&after, &other).len(), after.len());
}

#[test]
fn the_effects_of_a_piece_are_on_its_own_clock_and_an_effect_elsewhere_is_not_in_it() {
    let folder = scratch("preview-clock");
    let list = captions(&folder, 540);
    let mut clip = clip();
    // 15.0 to 15.4 of the source is 0.12 s into the third kept part, which starts at frame 57 (14 + 43 frames before it).
    clip.add_effect(Effect::new(EffectKind::Flash, 15.0, 15.4))
        .unwrap();
    let picture = picture(Path::new("/none/section.mp4"));
    let pieces = plan_pieces(&Material {
        clip: &clip,
        picture: &picture,
        captions: &folder,
        list: &list,
        matte: None,
        sound: &sound(),
        work: &folder,
        settings: &settings(),
        size: Size::P540,
        keyframes: &[0],
        encoders: Encoders {
            x264: true,
            videotoolbox: true,
            hevc_videotoolbox: true,
        },
    })
    .unwrap();
    let graph = |piece: &Piece| {
        piece
            .piece
            .args
            .iter()
            .find(|arg| arg.starts_with("[0:v]"))
            .cloned()
            .unwrap()
    };
    let with: Vec<&Piece> = pieces
        .iter()
        .filter(|piece| graph(piece).contains("eq=brightness"))
        .collect();
    assert_eq!(with.len(), 1, "one piece has the flash");
    // The piece starts at frame 57 (2.28 s, where the third kept part starts), so the flash that is 0.12 s into it is at 0.12 s of the piece.
    assert_eq!(with[0].window.from, 57);
    let flash = graph(with[0]);
    assert!(flash.contains("between(t,0.1200,0.5200)"), "{flash}");
    assert!(
        pieces
            .iter()
            .filter(|piece| !graph(piece).contains("eq=brightness"))
            .count()
            == pieces.len() - 1
    );
}

fn ffmpeg_ok(args: &[&str]) -> bool {
    crate::intake::media::tool("ffmpeg").is_ok_and(|program| {
        Command::new(program)
            .args(["-v", "error", "-y"])
            .args(args)
            .status()
            .is_ok_and(|status| status.success())
    })
}

/// PSNR of two videos' frames, from ffmpeg: the average, in dB.
fn psnr(a: &Path, b: &Path, filter: &str) -> Option<f64> {
    let program = crate::intake::media::tool("ffmpeg").ok()?;
    let out = Command::new(program)
        .args(["-v", "info", "-i"])
        .arg(a)
        .arg("-i")
        .arg(b)
        .args(["-lavfi", &format!("{filter}psnr"), "-f", "null", "-"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    let line = text
        .lines()
        .rev()
        .find(|line| line.contains("PSNR") && line.contains("average:"))?;
    let value = line.split("average:").nth(1)?.split_whitespace().next()?;
    if value == "inf" {
        Some(99.0)
    } else {
        value.parse().ok()
    }
}

/// A 3.6 second tone as loud as the sound mix makes every clip, as AAC.
fn tone(folder: &Path, out: &Path) -> bool {
    tone_of(folder, out, 3.6)
}

/// The same tone, `seconds` long.
fn tone_of(folder: &Path, out: &Path, seconds: f64) -> bool {
    let wav = folder.join("tone.wav");
    let make = |volume: f64, to: &Path| {
        ffmpeg_ok(&[
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=300:duration={seconds}"),
            "-af",
            &format!("volume={volume}dB,aformat=channel_layouts=stereo"),
            "-ar",
            "48000",
            to.to_str().unwrap(),
        ])
    };
    let Some(lufs) = make(0.0, &wav)
        .then(|| crate::sounds::loudness(&wav).ok())
        .flatten()
        .map(|(lufs, _)| lufs)
    else {
        return false;
    };
    let loud = folder.join("tone-loud.wav");
    make(crate::sounds::TARGET_LUFS - lufs, &loud)
        && ffmpeg_ok(&[
            "-i",
            loud.to_str().unwrap(),
            "-c:a",
            "aac",
            out.to_str().unwrap(),
        ])
}

/// A picture to cut from, a sound for it, caption pictures at 540 wide, and the clip, in `folder`. `None` without ffmpeg.
fn fixture(folder: &Path) -> Option<(ClipFile, PathBuf, CaptionList, Sound)> {
    let video = folder.join("section.mp4");
    let sound_file = folder.join("sound.m4a");
    let captions_folder = folder.join("captions");
    let list = captions(&captions_folder, 540);
    // Real (transparent) pictures, so that overlaying them is real: a bar of colour in the lower third and a clear one.
    let made_all = ffmpeg_ok(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=1920x1080:rate=25:duration=8",
        "-c:v",
        "libx264",
        "-g",
        "30",
        "-pix_fmt",
        "yuv420p",
        video.to_str()?,
    ]) && (0..8).all(|n| {
        let colour = if n % 2 == 0 { "red@0.6" } else { "black@0.0" };
        ffmpeg_ok(&[
            "-f",
            "lavfi",
            "-i",
            &format!("color=c={colour}:s=540x120,format=rgba,pad=540:960:0:700:color=black@0.0"),
            "-frames:v",
            "1",
            captions_folder.join(format!("{n}.png")).to_str().unwrap(),
        ])
    }) && tone(folder, &sound_file);
    // The one-pass render reads `list.json`, as the caption program writes it.
    let listed = json!({"width": 540, "frames": (0..8).map(|n| json!({"start": n as f64 * 0.5, "end": (n + 1) as f64 * 0.5, "file": format!("{n}.png")})).collect::<Vec<_>>()});
    std::fs::write(captions_folder.join("list.json"), listed.to_string()).ok()?;
    made_all.then(|| {
        (
            clip(),
            video,
            list,
            Sound {
                file: sound_file,
                key: "sound".into(),
                kept: true,
                took: Duration::ZERO,
            },
        )
    })
}

#[test]
fn the_look_joined_from_pieces_matches_the_same_clip_rendered_in_one_pass_and_a_second_look_reuses_the_pieces(
) {
    let folder = scratch("preview-match");
    let Some((mut clip, video, list, sound)) = fixture(&folder) else {
        return;
    };
    // Effects across the pieces and over a cut: a zoom, a push-in, a flash, a look, and a zoom of the layout.
    for effect in [
        Effect::new(EffectKind::Zoom, 10.3, 11.3),
        Effect::new(EffectKind::PushIn, 11.5, 12.5),
        Effect::new(EffectKind::Flash, 15.0, 15.4),
        Effect::new(EffectKind::Look, 10.0, 15.0).with("name", json!("warm")),
        Effect::new(EffectKind::ProgressBar, 9.88, 16.12),
    ] {
        clip.add_effect(effect).unwrap();
    }
    clip.zooms = vec![
        Zoom {
            at: 10.88,
            zoom: 1.12,
        },
        Zoom {
            at: 11.9,
            zoom: 1.0,
        },
    ];
    let picture = probe(&video, 9.0).unwrap();
    let settings = settings();
    let work = folder.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let material = Material {
        clip: &clip,
        picture: &picture,
        captions: &folder.join("captions"),
        list: &list,
        matte: None,
        sound: &sound,
        work: &work,
        settings: &settings,
        size: Size::P540,
        keyframes: &[0, 30],
        encoders: encode::encoders().unwrap(),
    };
    let first = make_look(&material, &Cancel::default()).unwrap();
    assert!(
        first.made >= 4 && first.made == first.pieces,
        "{} of {}",
        first.made,
        first.pieces
    );
    // The whole look is as long as the clip: every frame, and its sound.
    let program = crate::intake::media::tool("ffprobe").unwrap();
    let counted = Command::new(program)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames,width,height",
            "-of",
            "csv=p=0",
        ])
        .arg(&first.file)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&counted.stdout).trim(),
        "540,960,88"
    );

    // The same clip in one pass: the export's own planner and encoder, at the same size, with no pieces.
    let one_pass = folder.join("one-pass.mp4");
    let made_once = crate::export::render(
        Path::new("/no/such/home"),
        &crate::export::Inputs {
            clip: &clip,
            picture: &picture,
            captions: Some(&folder.join("captions")),
            matte: None,
            sound: &sound.file,
            out: &one_pass,
            mode: Mode::Draft,
            size: Size::P540,
        },
        &Cancel::default(),
        &mut |_| {},
    );
    made_once.expect("the one pass renders and passes its checks");

    // Frames at the start, the middle and the end of every piece against the one pass: a tenth of a dB means the same picture.
    for at in [0.1, 0.5, 0.8, 1.2, 1.7, 2.2, 2.6, 3.0, 3.4] {
        let trim = format!("[0:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[a];[1:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[b];[a][b]");
        let db = psnr(&first.file, &one_pass, &trim).expect("ffmpeg measures the two");
        eprintln!("preview pieces against one pass at {at} s: {db:.1} dB");
        assert!(
            db > 45.0,
            "at {at} s the pieces and the one pass differ: {db} dB"
        );
    }

    // A second look of the same clip makes nothing, and one with another zoom makes only the piece it is in.
    let again = make_look(&material, &Cancel::default()).unwrap();
    assert!(again.unchanged && again.made == 0, "{} made", again.made);
    let mut zoomed = clip.clone();
    zoomed
        .add_effect(Effect::new(EffectKind::Zoom, 15.5, 16.0))
        .unwrap();
    let next = make_look(
        &Material {
            clip: &zoomed,
            ..material
        },
        &Cancel::default(),
    )
    .unwrap();
    assert_eq!(next.made, 1, "only the last piece is made again");
    assert_eq!(next.bases_made, 0, "and from the picture it had");
    assert!(!next.unchanged);
}

#[test]
fn the_small_look_is_the_picture_the_final_export_makes_scaled_down() {
    let folder = scratch("preview-final");
    let Some((mut clip, video, list, sound)) = fixture(&folder) else {
        return;
    };
    for effect in [
        Effect::new(EffectKind::Zoom, 10.3, 11.3),
        Effect::new(EffectKind::Flash, 15.0, 15.4),
        Effect::new(EffectKind::Look, 10.0, 15.0).with("name", json!("film")),
    ] {
        clip.add_effect(effect).unwrap();
    }
    let picture = probe(&video, 9.0).unwrap();
    let settings = settings();
    let work = folder.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let look = make_look(
        &Material {
            clip: &clip,
            picture: &picture,
            captions: &folder.join("captions"),
            list: &list,
            matte: None,
            sound: &sound,
            work: &work,
            settings: &settings,
            size: Size::P540,
            keyframes: &[0, 30],
            encoders: encode::encoders().unwrap(),
        },
        &Cancel::default(),
    )
    .unwrap();
    // The same caption pictures at the usual 1080 x 1920, as the caption program draws them for the final video.
    let big = folder.join("captions-1080");
    std::fs::create_dir_all(&big).unwrap();
    for n in 0..8 {
        let colour = if n % 2 == 0 { "red@0.6" } else { "black@0.0" };
        assert!(ffmpeg_ok(&[
            "-f",
            "lavfi",
            "-i",
            &format!(
                "color=c={colour}:s=1080x240,format=rgba,pad=1080:1920:0:1400:color=black@0.0"
            ),
            "-frames:v",
            "1",
            big.join(format!("{n}.png")).to_str().unwrap()
        ]));
    }
    std::fs::write(
        big.join("list.json"),
        json!({"width": 1080, "frames": (0..8).map(|n| json!({"start": n as f64 * 0.5, "end": (n + 1) as f64 * 0.5, "file": format!("{n}.png")})).collect::<Vec<_>>()}).to_string(),
    )
    .unwrap();
    let finished = folder.join("final.mp4");
    crate::export::render(
        Path::new("/no/such/home"),
        &crate::export::Inputs {
            clip: &clip,
            picture: &picture,
            captions: Some(&big),
            matte: None,
            sound: &sound.file,
            out: &finished,
            mode: Mode::Final,
            size: Size::P1080,
        },
        &Cancel::default(),
        &mut |_| {},
    )
    .expect("the final render passes its checks");
    // The final video's frames scaled to the look's size, against the look's: the same picture, to what the encoders and the scaling do.
    let mut worst = 99.0f64;
    for at in [0.1, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.4] {
        let trim = format!("[0:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[a];[1:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS,scale=540:960:flags=area[b];[a][b]");
        let db = psnr(&look.file, &finished, &trim).expect("ffmpeg measures the two");
        eprintln!("quick look against the final video at {at} s: {db:.1} dB");
        worst = worst.min(db);
    }
    assert!(
        worst > 30.0,
        "the look and the final video differ: {worst} dB at worst"
    );
}

fn has_encoder(name: &str) -> bool {
    let Ok(program) = crate::intake::media::tool("ffmpeg") else {
        return false;
    };
    Command::new(program)
        .args(["-hide_banner", "-encoders"])
        .output()
        .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).contains(name))
}

#[test]
fn without_x264_the_pieces_are_made_by_the_hardware_encoder_and_join_without_a_seam() {
    let folder = scratch("preview-hardware");
    if !has_encoder("h264_videotoolbox") {
        return;
    }
    let Some((mut clip, video, list, sound)) = fixture(&folder) else {
        return;
    };
    clip.add_effect(Effect::new(EffectKind::Zoom, 10.3, 11.3))
        .unwrap();
    let picture = probe(&video, 9.0).unwrap();
    let settings = settings();
    let work = folder.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let material = Material {
        clip: &clip,
        picture: &picture,
        captions: &folder.join("captions"),
        list: &list,
        matte: None,
        sound: &sound,
        work: &work,
        settings: &settings,
        size: Size::P540,
        keyframes: &[0, 30],
        encoders: Encoders {
            x264: false,
            videotoolbox: true,
            hevc_videotoolbox: true,
        },
    };
    let hardware = match make_look(&material, &Cancel::default()) {
        Ok(made) => made,
        // A Mac whose encoder cannot be started here (a sandbox, a headless runner) has nothing to test.
        Err(_) => return,
    };
    assert!(hardware.pieces >= 4);
    // Every frame of the clip is there, once: the pieces meet with no gap and no repeated frame.
    let program = crate::intake::media::tool("ffprobe").unwrap();
    let counted = Command::new(program)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(&hardware.file)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&counted.stdout).trim(), "88");
    // And they are the pictures of the clip: the same as x264 makes of it, to what the two encoders do, at the frames on either side of
    // where the pieces meet (0.52 s, 1.64 s and 2.28 s).
    let other = folder.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let software = make_look(
        &Material {
            encoders: encode::encoders().unwrap(),
            work: &other,
            ..material
        },
        &Cancel::default(),
    )
    .unwrap();
    for at in [0.48, 0.52, 1.6, 1.64, 2.24, 2.28] {
        let trim = format!("[0:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[a];[1:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[b];[a][b]");
        let db = psnr(&hardware.file, &software.file, &trim).expect("ffmpeg measures the two");
        eprintln!("hardware pieces against x264 pieces at {at} s: {db:.1} dB");
        assert!(
            db > 25.0,
            "at {at} s the hardware pieces and the x264 ones differ: {db} dB"
        );
    }
}

#[test]
fn effects_looks_and_captions_leave_the_picture_of_each_piece_alone_and_a_crop_or_a_cut_does_not() {
    let folder = scratch("preview-bases");
    let list = captions(&folder, 540);
    let mut clip = clip();
    let before = bases(&clip, &folder, &list, Size::P540);
    // Effects (of every kind), a look and different captions are all things done to the picture after it is cut and scaled.
    for effect in [
        Effect::new(EffectKind::Zoom, 11.0, 11.8),
        Effect::new(EffectKind::Flash, 15.5, 15.8),
        Effect::new(EffectKind::Look, 9.88, 16.12).with("name", json!("film")),
        Effect::new(EffectKind::ProgressBar, 9.88, 16.12),
    ] {
        clip.add_effect(effect).unwrap();
    }
    std::fs::write(folder.join("3.png"), "another picture").unwrap();
    assert_eq!(bases(&clip, &folder, &list, Size::P540), before);
    assert_ne!(
        names(&clip, &folder, &list, Size::P540),
        names(&self::clip(), &folder, &list, Size::P540)
    );
    // A different crop is a different picture in every piece; so is another size.
    let mut moved = self::clip();
    moved.parts[0].crop.insert(
        "picture".into(),
        Rect {
            x: 700,
            y: 0,
            width: 606,
            height: 1080,
        },
    );
    assert_eq!(
        changed(&before, &bases(&moved, &folder, &list, Size::P540)).len(),
        before.len()
    );
    assert_eq!(
        changed(
            &before,
            &bases(&self::clip(), &folder, &captions(&folder, 720), Size::P720)
        )
        .len(),
        before.len()
    );
    // A cut changes the pieces it is in or is before, and no others.
    let mut cut = self::clip();
    cut.cut_range(15.0, 15.4, crate::clips::CutReason::Hand)
        .unwrap();
    let after = bases(&cut, &folder, &list, Size::P540);
    assert_eq!(before[..2], after[..2]);
    assert_ne!(before.last(), after.last());
}

/// Mean volume in dB of `file` between `from` and `to` seconds, from ffmpeg.
fn mean_volume(file: &Path, from: f64, to: f64) -> Option<f64> {
    let program = crate::intake::media::tool("ffmpeg").ok()?;
    let out = Command::new(program)
        .args([
            "-v",
            "info",
            "-ss",
            &from.to_string(),
            "-t",
            &(to - from).to_string(),
            "-i",
        ])
        .arg(file)
        .args(["-vn", "-af", "volumedetect", "-f", "null", "-"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    text.lines()
        .find_map(|line| line.split("mean_volume:").nth(1))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[test]
fn a_style_with_an_opening_an_end_card_fades_and_a_music_bed_is_looked_at_as_the_export_makes_it() {
    for opening in [
        json!({"kind": "vertical_open", "seconds": 1.0, "start_height": 0.05}),
        json!({"kind": "scale_up", "seconds": 0.8, "start_height": 0.4, "start_width": 0.4}),
        json!({"kind": "fade_up", "seconds": 0.6}),
    ] {
        a_style_is_looked_at_as_the_export_makes_it(&opening);
    }
}

fn a_style_is_looked_at_as_the_export_makes_it(opening: &serde_json::Value) {
    let folder = scratch(&format!(
        "preview-style-{}",
        opening["kind"].as_str().unwrap()
    ));
    let Some((mut clip, video, mut list, _)) = fixture(&folder) else {
        return;
    };
    let captions_folder = folder.join("captions");
    // The text of the card, drawn small like the other pictures of the look.
    assert!(ffmpeg_ok(&[
        "-f",
        "lavfi",
        "-i",
        "color=c=red:s=540x960,format=rgba",
        "-frames:v",
        "1",
        captions_folder.join("endcard.png").to_str().unwrap()
    ]));
    let listed = json!({"width": 540, "endcard": "endcard.png", "frames": (0..8).map(|n| json!({"start": n as f64 * 0.5, "end": (n + 1) as f64 * 0.5, "file": format!("{n}.png")})).collect::<Vec<_>>()});
    std::fs::write(captions_folder.join("list.json"), listed.to_string()).unwrap();
    list.endcard = Some("endcard.png".into());
    clip.recipe = Some(
        serde_json::from_value(json!({
            "name": "x",
            "opening": opening,
            "ending": {"fade_out": 0.3, "card": {"seconds": 1.0, "text": "@me"}}
        }))
        .unwrap(),
    );
    clip.add_effect(Effect::new(EffectKind::Zoom, 15.0, 15.4))
        .unwrap();
    let picture = probe(&video, 9.0).unwrap();
    // A voice for the bed to sit under: twenty seconds of source sound.
    let voice = folder.join("voice.wav");
    assert!(ffmpeg_ok(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=220:duration=20",
        "-af",
        "tremolo=f=3:d=0.8,volume=0.3",
        "-ar",
        "48000",
        voice.to_str().unwrap()
    ]));
    let home = &folder.join("home");
    let work = folder.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let plain = sound_for(home, &voice, &clip, &picture, &work).unwrap();
    assert!(!plain.kept);
    // A bed from the shipped library changes the sound, and which bed and how it sits is in its name.
    let bed = folder.join("bed.wav");
    assert!(ffmpeg_ok(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=110:duration=20",
        "-af",
        "volume=0.5",
        "-ar",
        "48000",
        bed.to_str().unwrap()
    ]));
    clip.set_music(crate::clips::Music::new(bed.to_string_lossy()))
        .unwrap();
    let with = sound_for(home, &voice, &clip, &picture, &work).unwrap();
    assert_ne!(with.key, plain.key);
    assert!(
        sound_for(home, &voice, &clip, &picture, &work)
            .unwrap()
            .kept,
        "the same bed is made once"
    );
    let mut louder = clip.clone();
    louder
        .set_music({
            let mut music = louder.music.clone().unwrap();
            music.level = -2.0;
            music
        })
        .unwrap();
    assert_ne!(
        sound_for(home, &voice, &louder, &picture, &work)
            .unwrap()
            .key,
        with.key
    );
    // How long the sound fades out at the end is in its name too: a clip that lands softly is not given the track of one that does not.
    let mut softly = clip.clone();
    softly.recipe.as_mut().unwrap().ending.audio_fade = Some(0.5);
    let faded = sound_for(home, &voice, &softly, &picture, &work).unwrap();
    assert_ne!(faded.key, with.key);
    softly.recipe.as_mut().unwrap().ending.audio_fade = Some(0.2);
    assert_ne!(
        sound_for(home, &voice, &softly, &picture, &work)
            .unwrap()
            .key,
        faded.key
    );

    let settings = settings();
    let material = Material {
        clip: &clip,
        picture: &picture,
        captions: &captions_folder,
        list: &list,
        matte: None,
        sound: &with,
        work: &work,
        settings: &settings,
        size: Size::P540,
        keyframes: &[0, 30],
        encoders: encode::encoders().unwrap(),
    };
    let pieces = plan_pieces(&material).unwrap();
    // The opening is whole in the first piece, and the card is a piece of its own, after the clip's 88 frames.
    assert!(
        pieces[0].window.to >= plan::recipe_frames(&clip, 25.0).opening,
        "{:?}",
        pieces[0].window
    );
    let card = pieces.last().unwrap();
    assert_eq!(
        (card.window.from, card.window.to, card.base.is_none()),
        (88, 113, true)
    );
    let look = make_look(&material, &Cancel::default()).unwrap_or_else(|error| {
        panic!(
            "{} {:?}",
            opening,
            crate::problem::Problem::of(&error).detail
        )
    });
    let program = crate::intake::media::tool("ffprobe").unwrap();
    let counted = Command::new(program)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-count_frames",
            "-show_entries",
            "stream=nb_read_frames",
            "-of",
            "csv=p=0",
        ])
        .arg(&look.file)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&counted.stdout).trim(), "113");
    // The bed plays on over the card, where the voice is over (the last second of the look).
    let card_sound = mean_volume(&look.file, 3.7, 4.4).expect("ffmpeg measures it");
    assert!(card_sound > -60.0, "music over the card: {card_sound} dB");

    // The same clip in one pass at the same size: the opening, the fades, the zoom and the card, frame by frame.
    let one_pass = folder.join("one-pass.mp4");
    crate::export::render(
        home,
        &crate::export::Inputs {
            clip: &clip,
            picture: &picture,
            captions: Some(&captions_folder),
            matte: None,
            sound: &with.file,
            out: &one_pass,
            mode: Mode::Draft,
            size: Size::P540,
        },
        &Cancel::default(),
        &mut |_| {},
    )
    .expect("the one pass renders and passes its checks, card and all");
    for at in [0.0, 0.2, 0.5, 0.9, 1.3, 2.4, 3.2, 3.3, 3.4, 3.5, 3.8, 4.3] {
        let trim = format!("[0:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[a];[1:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[b];[a][b]");
        let db = psnr(&look.file, &one_pass, &trim).expect("ffmpeg measures the two");
        eprintln!("style look against one pass at {at} s: {db:.1} dB");
        // Where the fade to black starts (3.22 s) the two can differ by one frame in how far the fade has got, as the one pass itself does
        // between one opening and another; everywhere else they are the same picture.
        let least = if (3.22..3.5).contains(&at) {
            25.0
        } else {
            40.0
        };
        assert!(
            db > least,
            "at {at} s the look and the one pass differ: {db} dB"
        );
    }
}

/// A clip of 20 seconds (10 to 30 s of the source, frames 25 to 525 of a picture that starts at 9 s) that opens with its best moment, 18.00 to 24.00 s of the
/// source: a lead of 150 frames, from frame 225.
fn leading() -> ClipFile {
    let mut clip = clip();
    clip.kept = vec![clips::Span {
        start: 10.0,
        end: 30.0,
    }];
    clip.cuts.clear();
    clip.recipe = Some(serde_json::from_value(json!({"name": "x", "best_first": true})).unwrap());
    clip.best_moment = Some(clips::BestMoment {
        start: 18.0,
        end: 24.0,
        by: clips::MomentBy::Manual,
    });
    clip
}

fn pieces_of(clip: &ClipFile, folder: &Path, list: &CaptionList) -> Vec<(Window, String, String)> {
    let picture = picture(Path::new("/none/section.mp4"));
    plan_pieces(&Material {
        clip,
        picture: &picture,
        captions: folder,
        list,
        matte: None,
        sound: &sound(),
        work: folder,
        settings: &settings(),
        size: Size::P540,
        keyframes: &[0],
        encoders: Encoders {
            x264: true,
            videotoolbox: true,
            hevc_videotoolbox: true,
        },
    })
    .unwrap()
    .into_iter()
    .map(|piece| (piece.window, piece.base.unwrap().key, piece.piece.key))
    .collect()
}

#[test]
fn the_pieces_of_a_look_with_a_lead_are_the_lead_cut_alone_and_then_the_clip_and_none_holds_both() {
    let folder = scratch("preview-lead-pieces");
    let list = captions(&folder, 540);
    let on = pieces_of(&leading(), &folder, &list);
    // The lead is its own pieces, from frame 0 to 150; the clip's follow from there to the end, without a gap.
    let (lead, clip): (Vec<_>, Vec<_>) = on.iter().partition(|(window, _, _)| window.from < 150);
    assert!(
        lead.len() >= 2 && lead[0].0.from == 0 && lead.last().unwrap().0.to == 150,
        "{:?}",
        lead.iter().map(|piece| piece.0).collect::<Vec<_>>()
    );
    assert!(clip[0].0.from == 150 && clip.last().unwrap().0.to == 150 + 500);
    assert!(on.windows(2).all(|pair| pair[0].0.to == pair[1].0.from));
    // The pictures of the clip's pieces are those they were without the lead (the same grid, the same crops, the same file), and the lead's are new:
    // turning the switch on makes only the lead's pictures, and turning it off again makes none.
    let mut off = leading();
    off.recipe.as_mut().unwrap().best_first = false;
    let before = pieces_of(&off, &folder, &list);
    assert_eq!(
        clip.iter().map(|piece| piece.1.clone()).collect::<Vec<_>>(),
        before
            .iter()
            .map(|piece| piece.1.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(pieces_of(&off, &folder, &list), before);
    // The video is the lead's frames longer.
    assert_eq!(
        video_frames(&leading(), &picture(Path::new("/none/section.mp4"))),
        150 + 500
    );
    assert_eq!(
        video_frames(&off, &picture(Path::new("/none/section.mp4"))),
        500
    );
}

#[test]
fn the_opening_is_held_by_the_lead_and_a_vertical_open_is_left_out_of_a_look_with_one() {
    let folder = scratch("preview-lead-opening");
    let list = captions(&folder, 540);
    let opened = |kind: serde_json::Value| {
        let mut clip = leading();
        clip.recipe = Some(
            serde_json::from_value(json!({"name": "x", "best_first": true, "opening": kind}))
                .unwrap(),
        );
        pieces_of(&clip, &folder, &list)
    };
    // A fade up (21 frames) is drawn on the lead's first piece; the clip's first piece does not hold it.
    let fade = opened(json!({"kind": "fade_up", "seconds": 0.8, "lead": 0.0}));
    assert!(fade[0].0.to >= 21 && fade[0].0.to <= 150);
    // A vertical open of a few seconds would need two pieces of the lead (or all of it) held: it is left out, so the pieces are the plain ones.
    let vertical = opened(json!({"kind": "vertical_open", "seconds": 2.0, "start_height": 0.05}));
    let plain = pieces_of(&leading(), &folder, &list);
    assert_eq!(
        vertical.iter().map(|piece| piece.0).collect::<Vec<_>>(),
        plain.iter().map(|piece| piece.0).collect::<Vec<_>>()
    );
}

#[test]
fn a_look_with_a_lead_is_the_lead_and_the_clip_and_matches_the_same_video_rendered_in_one_pass() {
    let folder = scratch("preview-lead-match");
    let video = folder.join("section.mp4");
    let sound_file = folder.join("sound.m4a");
    // 24 seconds of picture (9 to 33 s of the source), and 26 seconds of sound for the video: the lead (6 s) and the clip (20 s).
    if !ffmpeg_ok(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=1920x1080:rate=25:duration=24",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-g",
        "30",
        "-pix_fmt",
        "yuv420p",
        video.to_str().unwrap(),
    ]) || !tone_of(&folder, &sound_file, 26.0)
    {
        return;
    }
    let captions_folder = folder.join("captions");
    let list = captions(&captions_folder, 540);
    // Real (transparent) pictures, so that overlaying them is real: a bar of colour in the lower third and a clear one.
    for n in 0..8 {
        let colour = if n % 2 == 0 { "red@0.6" } else { "black@0.0" };
        assert!(ffmpeg_ok(&[
            "-f",
            "lavfi",
            "-i",
            &format!("color=c={colour}:s=540x120,format=rgba,pad=540:960:0:700:color=black@0.0"),
            "-frames:v",
            "1",
            captions_folder.join(format!("{n}.png")).to_str().unwrap()
        ]));
    }
    let listed = json!({"width": 540, "frames": list.frames.iter().map(|frame| json!({"start": frame.start, "end": frame.end, "file": frame.file})).collect::<Vec<_>>()});
    std::fs::write(captions_folder.join("list.json"), listed.to_string()).unwrap();
    let mut clip = leading();
    clip.add_effect(Effect::new(EffectKind::ProgressBar, 10.0, 30.0))
        .unwrap();
    let picture = probe(&video, 9.0).unwrap();
    let (settings, work) = (settings(), folder.join("work"));
    std::fs::create_dir_all(&work).unwrap();
    let sound = Sound {
        file: sound_file.clone(),
        key: "sound".into(),
        kept: true,
        took: Duration::ZERO,
    };
    let material = Material {
        clip: &clip,
        picture: &picture,
        captions: &captions_folder,
        list: &list,
        matte: None,
        sound: &sound,
        work: &work,
        settings: &settings,
        size: Size::P540,
        keyframes: &[0, 30],
        encoders: encode::encoders().unwrap(),
    };
    let first = make_look(&material, &Cancel::default()).unwrap();
    let counted = |file: &Path| {
        let out = Command::new(crate::intake::media::tool("ffprobe").unwrap())
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-count_frames",
                "-show_entries",
                "stream=nb_read_frames,width,height",
                "-of",
                "csv=p=0",
            ])
            .arg(file)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    assert_eq!(
        counted(&first.file),
        "540,960,650",
        "the lead's 150 frames and the clip's 500"
    );
    let one_pass = folder.join("one-pass.mp4");
    crate::export::render(
        Path::new("/no/such/home"),
        &crate::export::Inputs {
            clip: &clip,
            picture: &picture,
            captions: Some(&captions_folder),
            matte: None,
            sound: &sound_file,
            out: &one_pass,
            mode: Mode::Draft,
            size: Size::P540,
        },
        &Cancel::default(),
        &mut |_| {},
    )
    .expect("the one pass renders (two readings of the picture) and passes its checks");
    assert_eq!(counted(&one_pass), "540,960,650");
    // The pieces against the one pass, in the lead, either side of the join and in the clip.
    for at in [0.1, 1.0, 3.0, 5.5, 5.9, 6.1, 6.5, 8.0, 12.0, 16.0, 22.0] {
        let trim = format!("[0:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[a];[1:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[b];[a][b]");
        let db = psnr(&first.file, &one_pass, &trim).expect("ffmpeg measures the two");
        eprintln!("lead: pieces against one pass at {at} s: {db:.1} dB");
        assert!(
            db > 40.0,
            "at {at} s the pieces and the one pass differ: {db} dB"
        );
    }
    // The lead shows what the clip shows at the moment: with the captions and the bar off (they are over the picture and are not the same there), the
    // frames at 0.3 s and at the moment, 8 s into the clip and 6 s into the video, are the same picture.
    let bare = folder.join("bare.mp4");
    let plain = leading();
    crate::export::render(
        Path::new("/no/such/home"),
        &crate::export::Inputs {
            clip: &plain,
            picture: &picture,
            captions: None,
            matte: None,
            sound: &sound_file,
            out: &bare,
            mode: Mode::Draft,
            size: Size::P540,
        },
        &Cancel::default(),
        &mut |_| {},
    )
    .expect("the video with no captions renders");
    for at in [0.3, 2.5, 5.5] {
        let moment = 6.0 + 8.0 + at;
        let trim = format!("[0:v]trim=start={at}:duration=0.04,setpts=PTS-STARTPTS[a];[1:v]trim=start={moment}:duration=0.04,setpts=PTS-STARTPTS[b];[a][b]");
        let db = psnr(&bare, &bare, &trim).expect("ffmpeg measures the two");
        eprintln!("lead against the clip at the moment, {at} s in: {db:.1} dB");
        assert!(
            db > 40.0,
            "the lead is not the moment of the clip at {at} s: {db} dB"
        );
    }
}
