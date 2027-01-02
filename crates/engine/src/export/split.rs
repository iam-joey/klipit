//! A long clip made in pieces, each on a machine of its own, and joined as they are (`docs/phase2-editing.md`).
//!
//! A piece is the same clip keeping only its part of the kept spans, so framing, captions, motion and zooms are made for
//! it exactly as for any clip. Every kept span is first made a whole number of frames long, counted as the export counts
//! them, so the pieces add up to the clip's length to the frame. Pieces are rendered without sound: the clip's sound is
//! mixed and levelled once, over all of it, and laid on the joined picture, so nothing is heard at the joins.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use anyhow::Result;

use super::plan::EASE;
use super::source::{aligned, Colour, Picture};
use crate::clips::{Censor, ClipFile, Cut, OverlayKind, Span, Title};
use crate::intake::media::{guard_inputs, tool};
use crate::problem::{Code, Problem};
use crate::process::run;
use crate::sounds::{mix_long, Library};
use crate::paths;

/// How long a piece is aimed to be, in seconds of the finished video. A piece is from four fifths of it to six fifths,
/// where the cuts allow.
pub const PIECE_SECONDS: f64 = 75.0;
/// The most pieces one clip is made in.
pub const MOST_PIECES: usize = 10;

/// Whether the clip can be made in pieces: nothing on it runs across the whole video, or across a join.
pub fn splittable(clip: &ClipFile) -> bool {
    let plain = clip.recipe.as_ref().is_none_or(|recipe| {
        recipe.opening.is_none()
            && recipe.ending.card.is_none()
            && recipe.ending.fade_out.is_none()
            && recipe.ending.audio_fade.is_none()
            && recipe.ending.follow.is_none()
            && recipe.ending.logo.is_none()
            && recipe.cuts.is_none()
            && recipe.template.is_none()
            && !recipe.best_first
    });
    // B-roll stays within one piece; a logo or picture is over all of the video.
    let inserts = clip.overlays.iter().all(|overlay| overlay.kind == OverlayKind::Video);
    plain && inserts && clip.effects.is_empty() && clip.music.is_none() && clip.in_source_order()
}

/// How many frames each kept span is: by the running clock, as the export rounds them, so that they add up to the clip.
fn counts(clip: &ClipFile, fps: f64) -> Vec<i64> {
    let (mut clock, mut so_far) = (0.0, 0);
    clip.kept
        .iter()
        .map(|span| {
            clock += span.seconds();
            let up_to = (clock * fps).round() as i64;
            let count = up_to - so_far;
            so_far = up_to;
            count
        })
        .collect()
}

/// A stretch of one kept span: the span it is of, where it starts in the source and how many frames it is.
#[derive(Debug, Clone, Copy)]
struct Part {
    span: usize,
    start: f64,
    frames: i64,
}

/// `clip` keeping `parts` only, each a whole number of frames.
fn keeping(clip: &ClipFile, parts: &[Part], fps: f64) -> ClipFile {
    let mut piece = clip.clone();
    piece.kept = parts
        .iter()
        .enumerate()
        .map(|(at, part)| {
            let next = parts.get(at + 1).map_or(clip.video.duration, |next| next.start);
            Span { start: part.start, end: (part.start + part.frames as f64 / fps).min(next) }
        })
        .collect();
    piece.cuts = parts
        .windows(2)
        .zip(piece.kept.windows(2))
        .map(|(pair, kept)| {
            let was = &clip.cuts[pair[1].span - 1];
            Cut { reason: was.reason, earliest: kept[0].end, latest: kept[1].start, hide: was.hide }
        })
        .collect();
    let (from, to) = piece.extent();
    piece.motion.retain(|motion| motion.end > from && motion.start < to);
    piece.overlays.retain(|overlay| overlay.end > from && overlay.start < to);
    piece.best_moment = None;
    piece
}

/// The kept spans as parts, leaving out those too short to hold a frame.
fn parts(clip: &ClipFile, fps: f64) -> Vec<Part> {
    counts(clip, fps)
        .into_iter()
        .enumerate()
        .filter(|(_, frames)| *frames > 0)
        .map(|(span, frames)| Part { span, start: clip.kept[span].start, frames })
        .collect()
}

/// How many frames the clip's finished video is.
pub fn frames(clip: &ClipFile, fps: f64) -> i64 {
    counts(clip, fps).iter().sum()
}

/// The clip with every kept span a whole number of frames long: what the pieces together show, and what the sound is made from.
pub fn on_frames(clip: &ClipFile, fps: f64) -> ClipFile {
    keeping(clip, &parts(clip, fps), fps)
}

/// Takes off a later piece what the video shows once, as it opens: its opening words and a title that does not stay on.
/// The first piece has them.
fn opened(piece: &mut ClipFile) {
    piece.hook_words = None;
    if let Some(recipe) = piece.recipe.as_mut() {
        if !matches!(recipe.title, Some(Title::Bar { .. })) {
            recipe.title = Some(Title::Off);
        }
    }
}

/// The stretches of the source something drawn over the picture is on for, which a join must not part.
fn drawn(clip: &ClipFile) -> impl Iterator<Item = (f64, f64)> + '_ {
    clip.motion.iter().map(|motion| (motion.start, motion.end)).chain(clip.overlays.iter().map(|overlay| (overlay.start, overlay.end)))
}

/// Whether a piece may end at `at`, a moment of the source inside a kept span: not within a word (a join is on a frame, so
/// half a frame into one is its edge), not within a motion graphic or an insert, and not while a punch-in of the clean look
/// eases.
fn quiet(clip: &ClipFile, fps: f64, at: f64) -> bool {
    let half = 0.5 / fps;
    !clip.words.iter().any(|word| word.start + half < at && at < word.end - half)
        && !drawn(clip).any(|(start, end)| start < at && end > at)
        && !(clip.clean() && clip.zooms.iter().any(|step| step.at < at && at < step.at + EASE))
}

/// The frame of the finished video to end a piece on, as near to `target` as can be: on a cut no further than `reach` from
/// it, else between two words of a long span no further than that, else the nearest frame that is within no word and no
/// motion graphic. None when there is no such frame within five times `reach`: the pieces on both sides are then one.
fn boundary(clip: &ClipFile, parts: &[Part], fps: f64, target: i64, reach: i64) -> Option<i64> {
    let drawn_across = |from: f64, to: f64| drawn(clip).any(|(start, end)| start < from && end > to);
    let mut ends = Vec::with_capacity(parts.len());
    let mut so_far = 0;
    for part in parts {
        so_far += part.frames;
        ends.push(so_far);
    }
    let cut = ends
        .iter()
        .enumerate()
        .take(parts.len().saturating_sub(1))
        .filter(|(at, end)| (**end - target).abs() <= reach && !drawn_across(clip.kept[parts[*at].span].end, parts[at + 1].start))
        .map(|(_, end)| *end)
        .min_by_key(|end| (end - target).abs());
    if cut.is_some() {
        return cut;
    }
    // Whether the video may be parted after `frame` of its frames.
    let may = |frame: i64| {
        let at = ends.partition_point(|end| *end <= frame).min(parts.len() - 1);
        if at > 0 && ends[at - 1] == frame {
            return !drawn_across(clip.kept[parts[at - 1].span].end, parts[at].start);
        }
        quiet(clip, fps, parts[at].start + (frame - (ends[at] - parts[at].frames)) as f64 / fps)
    };
    let at = ends.partition_point(|end| *end <= target).min(parts.len() - 1);
    let (part, before) = (parts[at], ends[at] - parts[at].frames);
    let end = part.start + part.frames as f64 / fps;
    let wanted = part.start + (target - before) as f64 / fps;
    let gap = clip
        .words
        .windows(2)
        .filter(|pair| pair[0].end <= pair[1].start)
        .map(|pair| (pair[0].end + pair[1].start) / 2.0)
        .filter(|gap| *gap > part.start && *gap < end && ((gap - wanted) * fps).abs() <= reach as f64)
        .map(|gap| before + ((gap - part.start) * fps).round() as i64)
        .filter(|frame| may(*frame))
        .min_by_key(|frame| (frame - target).abs());
    gap.or_else(|| (0..=reach * 5).flat_map(|away| [target - away, target + away]).find(|frame| (1..so_far).contains(frame) && may(*frame)))
}

/// The clip's pieces, in the order they play: none when it is not worth cutting up (or cannot be).
pub fn pieces(clip: &ClipFile, fps: f64) -> Vec<ClipFile> {
    if !splittable(clip) || !(fps.is_finite() && fps >= 1.0) {
        return Vec::new();
    }
    let parts = parts(clip, fps);
    let total: i64 = parts.iter().map(|part| part.frames).sum();
    let count = ((total as f64 / fps / PIECE_SECONDS).round() as usize).min(MOST_PIECES);
    if count < 2 {
        return Vec::new();
    }
    let (count, second) = (count as i64, fps.round() as i64);
    let mut edges: Vec<i64> = Vec::new();
    for k in 1..count {
        let Some(edge) = boundary(clip, &parts, fps, total * k / count, total / count / 5) else { continue };
        if edge > edges.last().copied().unwrap_or(0) + second && edge < total - second {
            edges.push(edge);
        }
    }
    if edges.is_empty() {
        return Vec::new();
    }
    let mut groups: Vec<Vec<Part>> = vec![Vec::new(); edges.len() + 1];
    let mut at = 0;
    for part in parts {
        let (mut from, end) = (at, at + part.frames);
        while from < end {
            let group = edges.partition_point(|edge| *edge <= from);
            let to = edges.get(group).map_or(end, |edge| end.min(*edge));
            groups[group].push(Part { span: part.span, start: part.start + (from - at) as f64 / fps, frames: to - from });
            from = to;
        }
        at = end;
    }
    groups
        .iter()
        .enumerate()
        .map(|(n, group)| {
            let mut piece = keeping(clip, group, fps);
            // The zoom that hides jump cuts is in on every other kept part (`layouts::plan`): a piece is told whether its first
            // is one. The punch-ins of the clean look are at their own moments, which every piece has.
            piece.zoomed_in = !clip.clean() && group.first().is_some_and(|part| part.span % 2 == 1);
            if n > 0 {
                opened(&mut piece);
            }
            piece
        })
        .collect()
}

/// The clip's finished sound, mixed and levelled over the whole of it, written to `out` as AAC at `kbps`. `audio` is the
/// source's sound, from `audio_from` seconds into it.
pub fn sound(home: &Path, clip: &ClipFile, fps: (u32, u32), (audio, audio_from): (&Path, f64), out: &Path, kbps: u32) -> Result<()> {
    // The grid the pictures of the pieces are on: a picture that starts where the source does.
    let grid = Picture { file: Default::default(), source_start: 0.0, width: 2, height: 2, fps, first_frame_at: 0.0, colour: Colour::standard() };
    let whole = aligned(&on_frames(clip, grid.fps_value()), &grid);
    let library = Library::open(home)?;
    let censor = Censor::for_clip(home, &whole)?;
    paths::in_scratch_dir("piece-sound", |scratch| {
        let mixed = scratch.join("sound.wav");
        mix_long(&whole, &library, (audio, audio_from), &mixed, &censor)?;
        let mut args: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-v", "error", "-i"].map(String::from).to_vec();
        args.push(mixed.display().to_string());
        let mut args = guard_inputs(&args);
        args.extend(["-c:a", "aac", "-b:a"].map(String::from));
        args.push(format!("{kbps}k"));
        args.extend(["-ar", "48000", "-ac", "2", "-f", "mp4"].map(String::from));
        args.push(out.display().to_string());
        ffmpeg(&args, "The sound could not be made.")
    })
}

/// Joins the pieces' pictures and the clip's sound into `out`, encoding nothing again.
pub fn join(pieces: &[&Path], sound: &Path, out: &Path) -> Result<()> {
    paths::in_scratch_dir("join", |scratch| {
        let mut list = String::from("ffconcat version 1.0\n");
        for piece in pieces {
            let text = piece.display().to_string();
            if text.chars().any(char::is_control) {
                return Err(Problem::new(Code::Unexpected, "A piece of the video has a name that cannot be used.").into());
            }
            list.push_str(&format!("file '{}'\n", text.replace('\'', "'\\''")));
        }
        let file = scratch.join("pieces.ffconcat");
        std::fs::write(&file, list)?;
        let mut args: Vec<String> = ["-hide_banner", "-nostdin", "-y", "-v", "error", "-f", "concat", "-safe", "0", "-i"].map(String::from).to_vec();
        args.push(file.display().to_string());
        args.extend(["-i".into(), sound.display().to_string()]);
        let mut args = guard_inputs(&args);
        args.extend(["-map", "0:v:0", "-map", "1:a:0", "-c", "copy", "-movflags", "+faststart", "-f", "mp4"].map(String::from));
        args.push(out.display().to_string());
        ffmpeg(&args, "The pieces of the video could not be joined.")
    })
}

fn ffmpeg(args: &[String], what: &str) -> Result<()> {
    let mut command = Command::new(tool("ffmpeg")?);
    command.args(args);
    let done = run(&mut command, None, Duration::from_secs(600))?;
    if !done.success {
        return Err(Problem::new(Code::Unexpected, what).detail(done.last_error_line()).into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips;
    use crate::clips::tests::made;
    use crate::clips::{ClipWord, HookWords, Motion, Overlay, Zoom};

    /// A clip of `spans` spans of `seconds` each, a second apart, with a word each 0.5 s.
    fn long(spans: usize, seconds: f64) -> ClipFile {
        let mut clip = made();
        let step = seconds + 1.0;
        clip.video.duration = spans as f64 * step + 1.0;
        clip.kept = (0..spans).map(|n| Span { start: n as f64 * step, end: n as f64 * step + seconds }).collect();
        let cut = clip.cuts[0].clone();
        clip.cuts = clip.kept.windows(2).map(|pair| Cut { earliest: pair[0].end, latest: pair[1].start, ..cut.clone() }).collect();
        clip.words = (0..(clip.video.duration * 2.0) as usize)
            .map(|n| ClipWord { text: "word".into(), start: n as f64 / 2.0, end: n as f64 / 2.0 + 0.4, confidence: 1.0, fix: None })
            .collect();
        clip.patches.clear();
        clip.parts.truncate(1);
        clip.parts[0].start = 0.0;
        clip.zooms.clear();
        clip.effects.clear();
        clip.overlays.clear();
        clip.motion.clear();
        clip.sounds.cues.clear();
        clip.music = None;
        clip.best_moment = None;
        clip.recipe = Some(serde_json::from_value(serde_json::json!({"name": "edit"})).unwrap());
        clips::check(&clip).unwrap();
        clip
    }

    #[test]
    fn the_pieces_add_up_to_the_clip_to_the_frame_and_end_on_its_cuts() {
        // 250 spans of 2.237 s: about 9.3 minutes, with spans that are no whole number of frames.
        let clip = long(250, 2.237);
        for fps in [30.0, 30000.0 / 1001.0, 25.0] {
            let pieces = pieces(&clip, fps);
            assert!((6..=MOST_PIECES).contains(&pieces.len()), "{}", pieces.len());
            assert_eq!(pieces.iter().map(|piece| frames(piece, fps)).sum::<i64>(), frames(&clip, fps));
            for piece in &pieces {
                clips::check(piece).unwrap();
                let seconds = frames(piece, fps) as f64 / fps;
                assert!((45.0..=120.0).contains(&seconds), "{seconds}");
            }
            // Every join is a cut of the clip: a piece ends where a kept span does.
            for piece in &pieces[..pieces.len() - 1] {
                let end = piece.kept.last().unwrap().end;
                assert!(clip.kept.iter().any(|span| (span.end - end).abs() < 1.0 / fps), "{end}");
            }
        }
    }

    #[test]
    fn what_opens_the_video_is_on_the_first_piece_only_and_the_zoom_goes_on_across_a_join() {
        let mut clip = long(100, 2.237);
        clip.hook_words = Some(HookWords { text: "Test opening words".into(), seconds: 3.0 });
        let made = pieces(&clip, 30.0);
        assert!(made.len() > 1);
        for (n, piece) in made.iter().enumerate() {
            clips::check(piece).unwrap();
            assert_eq!(piece.hook_words.is_some(), n == 0);
            assert_eq!(piece.recipe.as_ref().unwrap().title == Some(Title::Off), n > 0);
            // A piece that begins in every other kept span begins zoomed in, as the jump cuts before it left the picture.
            let span = clip.kept.iter().position(|span| span.end > piece.kept[0].start).unwrap();
            assert_eq!(piece.zoomed_in, span % 2 == 1);
        }
        // A title that stays on is on every piece.
        clip.recipe = Some(serde_json::from_value(serde_json::json!({"name": "edit", "title": {"mode": "bar"}})).unwrap());
        assert!(pieces(&clip, 30.0).iter().all(|piece| matches!(piece.recipe.as_ref().unwrap().title, Some(Title::Bar { .. }))));
    }

    #[test]
    fn a_clean_video_is_not_parted_while_a_punch_in_eases() {
        let mut clip = long(1, 240.0);
        clip.motion_style = Some(serde_json::from_value(serde_json::json!({"look": "clean", "accent": "#ffe23d", "fonts": "bold"})).unwrap());
        let join = |clip: &ClipFile| pieces(clip, 30.0)[1].kept[0].start;
        let usual = join(&clip);
        clip.zooms = vec![Zoom { at: usual - 0.1, zoom: 1.12 }, Zoom { at: usual + 20.0, zoom: 1.0 }];
        let moved = join(&clip);
        assert!(moved <= usual - 0.1 || moved >= usual - 0.1 + EASE, "{usual} {moved}");
        // Its punch-ins are at their own moments, which every piece has.
        assert!(pieces(&clip, 30.0).iter().all(|piece| !piece.zoomed_in && piece.zooms == clip.zooms));
    }

    #[test]
    fn a_long_span_is_cut_between_two_words_and_never_within_a_motion_graphic() {
        let clip = long(1, 300.0);
        let pieces_of = pieces(&clip, 30.0);
        assert_eq!(pieces_of.len(), 4);
        assert_eq!(pieces_of.iter().map(|piece| frames(piece, 30.0)).sum::<i64>(), 9000);
        for pair in pieces_of.windows(2) {
            let (end, start) = (pair[0].kept.last().unwrap().end, pair[1].kept[0].start);
            assert!((end - start).abs() < 1e-6);
            assert!(clip.words.iter().all(|word| end <= word.start + 1.0 / 60.0 || end >= word.end - 1.0 / 60.0), "{end} is within a word");
        }
        // A graphic over the place a join would fall moves the join out of it.
        let mut drawn = clip.clone();
        let at = pieces_of[0].kept[0].end;
        drawn.motion = vec![Motion { kind: crate::clips::MotionKind::SideText, start: at - 3.0, end: at + 3.0, text: Some("x".into()), sub: None, value: None, prefix: None, suffix: None, emoji: None }];
        let moved = pieces(&drawn, 30.0);
        assert!(moved.iter().all(|piece| !piece.kept.iter().any(|span| span.end > at - 3.0 && span.end < at + 3.0)));
        // The graphic is drawn by the one piece it is in.
        assert_eq!(moved.iter().map(|piece| piece.motion.len()).sum::<usize>(), 1);
    }

    #[test]
    fn a_join_is_never_within_a_word_or_a_motion_graphic_however_far_that_takes_it() {
        // Words with no gap between them, each 0.4 s, and a graphic over the whole reach of the first join.
        let mut clip = long(1, 300.0);
        for (n, word) in clip.words.iter_mut().enumerate() {
            (word.start, word.end) = (n as f64 * 0.4, (n + 1) as f64 * 0.4);
        }
        let graphic = |start: f64, end: f64| Motion { kind: crate::clips::MotionKind::SideText, start, end, text: Some("x".into()), sub: None, value: None, prefix: None, suffix: None, emoji: None };
        clip.motion = vec![graphic(50.0, 100.2)];
        let cut = pieces(&clip, 30.0);
        assert_eq!(cut.iter().map(|piece| frames(piece, 30.0)).sum::<i64>(), 9000);
        assert_eq!(cut.len(), 4);
        for piece in &cut[..cut.len() - 1] {
            let end = piece.kept.last().unwrap().end;
            assert!(!(50.0 < end && end < 100.2), "{end} is within the graphic");
            assert!(clip.words.iter().all(|word| end <= word.start + 1.0 / 60.0 || end >= word.end - 1.0 / 60.0), "{end} is within a word");
        }
        // Nowhere to part it: it is made in one.
        clip.motion = vec![graphic(0.0, 300.0)];
        assert!(pieces(&clip, 30.0).is_empty());
    }

    #[test]
    fn b_roll_stays_within_one_piece_and_a_logo_keeps_the_clip_in_one() {
        let mut clip = long(1, 300.0);
        let usual = pieces(&clip, 30.0);
        // An insert over the place a join would fall moves the join out of it.
        let at = usual[0].kept[0].end;
        let insert = Overlay { asset: "broll_pexels_1".into(), kind: OverlayKind::Video, start: at - 1.5, end: at + 1.5, from: 0.0, fit: Default::default(), rect: None, opacity: 1.0 };
        clip.overlays = vec![insert.clone()];
        let made = pieces(&clip, 30.0);
        assert!(made.len() > 1 && made.iter().all(|piece| !piece.kept.iter().any(|span| span.end > at - 1.5 && span.end < at + 1.5)));
        assert_eq!(made.iter().flat_map(|piece| &piece.overlays).collect::<Vec<_>>(), [&insert]);
        clip.overlays[0].kind = OverlayKind::Image;
        assert!(!splittable(&clip));
    }

    #[test]
    fn a_short_clip_and_one_with_something_over_the_whole_of_it_are_not_cut_up() {
        assert!(pieces(&long(4, 20.0), 30.0).is_empty());
        let mut clip = long(100, 3.0);
        assert!(!pieces(&clip, 30.0).is_empty());
        clip.recipe.as_mut().unwrap().ending.fade_out = Some(0.5);
        assert!(!splittable(&clip) && pieces(&clip, 30.0).is_empty());
    }

    #[test]
    fn the_pictures_of_the_pieces_are_joined_with_one_sound_and_pass_the_exports_own_check() {
        if tool("ffmpeg").is_err() {
            return;
        }
        let folder = crate::process::scratch("pieces-join");
        let text = |name: &str| folder.join(name).display().to_string();
        let made = |args: &[&str]| assert!(Command::new(tool("ffmpeg").unwrap()).args(["-v", "error", "-y"]).args(args).status().unwrap().success());
        for (name, frames) in [("1.mp4", "45"), ("2.mp4", "31")] {
            made(&["-f", "lavfi", "-i", "testsrc=size=1080x1920:rate=30", "-frames:v", frames, "-c:v", "libx264", "-preset", "ultrafast", "-g", "60", "-pix_fmt", "yuv420p", &text(name)]);
        }
        made(&["-f", "lavfi", "-i", "sine=frequency=300:sample_rate=48000", "-t", &format!("{}", 76.0 / 30.0), "-af", "loudnorm=I=-14:TP=-2", "-ar", "48000", "-c:a", "aac", &text("sound.m4a")]);
        let out = folder.join("out.mp4");
        join(&[&folder.join("1.mp4"), &folder.join("2.mp4")], &folder.join("sound.m4a"), &out).unwrap();
        let rules = crate::export::settings::Checks { loudness_target: -14.0, loudness_within: 1.5, length_frames: 1.0 };
        let expected = super::super::check::Expected { size: crate::export::Size::P1080, shape: Default::default(), fps: 30.0, frames: 76, seconds: 76.0 / 30.0, sound: true };
        let report = super::super::check::check(&out, expected, &rules).unwrap();
        assert!(report.passed(), "{:?}", report.problems);
    }
}
