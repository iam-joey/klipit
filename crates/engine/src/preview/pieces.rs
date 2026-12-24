//! Cutting a clip's finished frames into pieces, and telling when a piece made earlier is still the right one.
//!
//! A piece is a stretch of the finished clip that is made on its own and joined to its neighbours without being made again.
//! Where a piece starts and ends depends only on the kept parts and a grid on the *source's* frames, so a cut or an effect
//! somewhere in the clip leaves every piece that is not next to it where it was. What a piece shows is a pure function of its
//! ffmpeg job (the crops, the effects on the piece's own clock, the encoder) and of the files that job reads: the picture and the
//! caption pictures. [`key`] boils those down to a name; a piece with that name made already is the piece.

use std::collections::HashMap;
use std::path::Path;

use anyhow::Result;

use crate::export::plan::{CaptionFrame, CaptionList, Window};
use crate::export::source::FrameSpan;
use crate::intake::fnv1a;

/// How long pieces are, in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lengths {
    /// No piece is longer, unless two short ones were joined.
    pub most: i64,
    /// A stretch shorter than this is joined to a neighbour.
    pub least: i64,
}

impl Lengths {
    pub fn new(piece_seconds: f64, shortest_seconds: f64, fps: f64) -> Self {
        Self {
            most: ((piece_seconds * fps).round() as i64).max(2),
            least: ((shortest_seconds * fps).round() as i64).max(1),
        }
    }
}

/// The pieces of the finished clip, in order, from the frames of its kept parts.
///
/// A piece that starts on one of the picture's key frames costs nothing to start (an ffmpeg that is asked for a frame has to decode from
/// the key frame before it, and throw away what it decoded to get there, which for a piece of three seconds out of a stream with a key
/// frame every five is as much work as the piece). So where the picture has key frames, `keyframes` (numbers of frames of the
/// picture file), they are the lines the clip is cut on, and a stretch between two that is longer than `most` is cut further, `most`
/// frames after the key frame, and again. With none known the lines are the multiples of `most`. Either way they are fixed by the picture, not
/// by the clip, so the cuts do not move when something before them in the clip does. A kept part is cut where it starts and ends.
/// Stretches too short to be worth a piece are joined to the one after them, or the one before at the end of the clip.
pub fn split(spans: &[FrameSpan], lengths: Lengths, keyframes: &[i64]) -> Vec<Window> {
    let lines = lines(spans, lengths, keyframes);
    let mut stretches: Vec<Window> = Vec::new();
    let mut at = 0;
    for span in spans {
        let end = at + span.count;
        let mut from = at;
        let first = lines.partition_point(|line| *line <= span.first);
        for line in lines[first..]
            .iter()
            .take_while(|line| **line < span.first + span.count)
        {
            let to = at + (line - span.first);
            stretches.push(Window { from, to });
            from = to;
        }
        stretches.push(Window { from, to: end });
        at = end;
    }
    let mut pieces: Vec<Window> = Vec::new();
    let mut open: Option<Window> = None;
    for stretch in stretches {
        let joined = match open.take() {
            Some(held) => Window {
                from: held.from,
                to: stretch.to,
            },
            None => stretch,
        };
        if joined.to - joined.from >= lengths.least {
            pieces.push(joined);
        } else {
            open = Some(joined);
        }
    }
    if let Some(left) = open {
        match pieces.last_mut() {
            Some(last) => last.to = left.to,
            None => pieces.push(left),
        }
    }
    pieces
}

/// `pieces` with the first made long enough to hold `frames` (the opening of a style: it is drawn on the piece that starts the clip, so that
/// piece must hold all of it).
pub fn hold_start(mut pieces: Vec<Window>, frames: i64) -> Vec<Window> {
    while pieces.len() > 1 && pieces[0].to < frames {
        let next = pieces.remove(1);
        pieces[0].to = next.to;
    }
    pieces
}

/// `pieces` with the last made long enough to hold `frames` (the fade to black, which is drawn on the piece that ends the clip).
pub fn hold_end(mut pieces: Vec<Window>, frames: i64) -> Vec<Window> {
    while pieces.len() > 1 && pieces[pieces.len() - 1].to - pieces[pieces.len() - 1].from < frames {
        let last = pieces.pop().expect("there are two");
        let before = pieces.len() - 1;
        pieces[before].to = last.to;
    }
    pieces
}

/// `pieces` with the edges that are within `reach` frames of one of `cuts` (the first frame after a cut of the clip) moved to `reach` frames after that cut: a
/// move at a cut blends the frames on both sides of it, so the piece before the cut holds it whole, and the piece after starts when the move is over. The
/// pieces stay as many and about as long as they were; one that the move would leave with fewer than `reach` frames goes to the piece before it.
pub fn hold_cuts(mut pieces: Vec<Window>, cuts: &[i64], reach: i64) -> Vec<Window> {
    if reach <= 0 || cuts.is_empty() {
        return pieces;
    }
    for n in 1..pieces.len() {
        let edge = pieces[n].from;
        let Some(cut) = cuts.iter().find(|cut| (**cut - edge).abs() < reach) else {
            continue;
        };
        let moved = cut + reach;
        let to = if pieces[n].to - moved < reach {
            pieces[n].to
        } else {
            moved
        };
        (pieces[n - 1].to, pieces[n].from) = (to, to);
    }
    pieces.retain(|piece| piece.to > piece.from);
    pieces
}

/// The frames of the picture file that pieces start on, within what the clip's kept parts use, in order.
fn lines(spans: &[FrameSpan], lengths: Lengths, keyframes: &[i64]) -> Vec<i64> {
    let (Some(low), Some(high)) = (
        spans.iter().map(|span| span.first).min(),
        spans.iter().map(|span| span.first + span.count).max(),
    ) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    if keyframes.is_empty() {
        let mut line = low - low.rem_euclid(lengths.most);
        while line < high {
            lines.push(line);
            line += lengths.most;
        }
        return lines;
    }
    // From the key frame at or before the first frame used to the end of what is used.
    let begin = keyframes
        .partition_point(|key| *key <= low)
        .saturating_sub(1);
    for (index, key) in keyframes[begin..].iter().enumerate() {
        if *key >= high {
            break;
        }
        let next = keyframes
            .get(begin + index + 1)
            .copied()
            .unwrap_or(i64::MAX);
        let mut line = *key;
        // The key frame itself, then every `most` frames after it while at least `least` of the stretch is left.
        lines.push(line);
        line += lengths.most;
        while line < high && next - line >= lengths.least {
            lines.push(line);
            line += lengths.most;
        }
    }
    lines
}

/// What every caption picture of a clip holds, as a number: the pictures are told apart by their bytes, so that drawing the same
/// pictures again (under other names, or at other times) makes no difference to a piece.
pub struct PictureHashes(HashMap<String, u64>);

impl PictureHashes {
    pub fn read(folder: &Path, list: &CaptionList) -> Result<Self> {
        let mut hashes = HashMap::new();
        for frame in list.frames.iter().chain(&list.behind) {
            if !hashes.contains_key(&frame.file) {
                hashes.insert(
                    frame.file.clone(),
                    fnv1a(&std::fs::read(folder.join(&frame.file))?),
                );
            }
        }
        // The news ticker's strip is a picture of the clip too.
        if let Some(strip) = &list.ticker {
            hashes.insert(
                strip.file.clone(),
                fnv1a(&std::fs::read(folder.join(&strip.file))?),
            );
        }
        Ok(Self(hashes))
    }

    /// The pictures of a window's list and how many frames each is on screen: all a piece takes from them.
    pub fn runs(&self, list: &CaptionList, fps: f64) -> String {
        let ticker = list.ticker.as_ref().map_or_else(String::new, |strip| {
            format!(
                ";ticker{:016x}",
                self.0.get(&strip.file).copied().unwrap_or_default()
            )
        });
        let run = |frames: &[CaptionFrame]| {
            frames
                .iter()
                .map(|frame| {
                    format!(
                        "{:016x}x{}",
                        self.0.get(&frame.file).copied().unwrap_or_default(),
                        ((frame.end - frame.start) * fps).round() as i64
                    )
                })
                .collect::<Vec<_>>()
                .join(",")
        };
        // The pictures that go behind the speaker are a second list; a clip with none is named as it always was.
        let behind = if list.behind.is_empty() {
            String::new()
        } else {
            format!(";behind{}", run(&list.behind))
        };
        run(&list.frames) + &ticker + &behind
    }
}

/// The name of a piece: everything its job and its inputs say, boiled down. `job` is ffmpeg's arguments (with the names of the
/// files made for it left out, as they are not part of what it makes), `captions` is [`PictureHashes::runs`] and `files` says
/// which picture it is cut from.
pub fn key(version: u32, job: &[String], captions: &str, files: &str) -> String {
    let whole = format!("{version}\n{}\n{captions}\n{files}", job.join("\n"));
    format!("{:016x}", fnv1a(whole.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span(first: i64, count: i64) -> FrameSpan {
        FrameSpan {
            first,
            count,
            from: 0.0,
        }
    }

    const LENGTHS: Lengths = Lengths {
        most: 75,
        least: 25,
    };

    fn lengths(pieces: &[Window]) -> Vec<i64> {
        pieces.iter().map(|piece| piece.to - piece.from).collect()
    }

    #[test]
    fn pieces_that_meet_at_a_cut_with_a_move_over_it_meet_after_the_move_instead_and_the_others_stay(
    ) {
        let pieces = vec![
            Window { from: 0, to: 90 },
            Window { from: 90, to: 180 },
            Window { from: 180, to: 270 },
            Window { from: 270, to: 360 },
        ];
        // A cut at 90 (where two pieces meet) and one at 268 (two frames before where two meet); the dissolve needs four frames either side. The pieces are
        // as many as they were, and each cut is four frames or more from both ends of the piece that holds it.
        let held = hold_cuts(pieces.clone(), &[90, 268], 4);
        assert_eq!(
            held,
            [
                Window { from: 0, to: 94 },
                Window { from: 94, to: 180 },
                Window { from: 180, to: 272 },
                Window { from: 272, to: 360 }
            ]
        );
        for cut in [90, 268] {
            let piece = held
                .iter()
                .find(|piece| piece.from <= cut && cut < piece.to)
                .unwrap();
            assert!(
                cut - piece.from >= 4 && piece.to - cut >= 4,
                "{cut} in {piece:?}"
            );
        }
        // A cut in the middle of a piece, or four frames from its edge, is held already; and with no move nothing changes.
        assert_eq!(hold_cuts(pieces.clone(), &[45, 176, 274], 4), pieces);
        assert_eq!(hold_cuts(pieces.clone(), &[90], 0), pieces);
        assert_eq!(hold_cuts(pieces.clone(), &[], 4), pieces);
        // A piece the move would leave almost nothing of goes to the one before it.
        assert_eq!(
            hold_cuts(
                vec![
                    Window { from: 0, to: 90 },
                    Window { from: 90, to: 96 },
                    Window { from: 96, to: 200 }
                ],
                &[90],
                4
            ),
            [Window { from: 0, to: 96 }, Window { from: 96, to: 200 }]
        );
    }

    #[test]
    fn pieces_cover_the_clip_without_gaps_and_are_no_longer_than_the_grid() {
        let spans = [span(100, 400), span(900, 130), span(2000, 7)];
        let pieces = split(&spans, LENGTHS, &[]);
        assert_eq!(pieces.first().unwrap().from, 0);
        assert_eq!(pieces.last().unwrap().to, 537);
        for pair in pieces.windows(2) {
            assert_eq!(pair[0].to, pair[1].from);
        }
        assert!(lengths(&pieces)
            .iter()
            .all(|frames| (1..=75 + 24).contains(frames)));
    }

    #[test]
    fn a_cut_leaves_the_pieces_after_it_as_they_were() {
        // One part of 600 frames from frame 1000 of the picture; the same part with a stretch cut out of its middle.
        let whole = split(&[span(1000, 600)], LENGTHS, &[]);
        let cut = split(&[span(1000, 200), span(1330, 270)], LENGTHS, &[]);
        // What matters is what each piece is made from: frames of the picture, not the clip's frame numbers.
        let from_picture = |spans: &[FrameSpan], pieces: &[Window]| -> Vec<(i64, i64)> {
            let mut at = 0;
            let mut starts = Vec::new();
            for s in spans {
                starts.push((at, s.first));
                at += s.count;
            }
            pieces
                .iter()
                .map(|piece| {
                    let (begin, first) = *starts
                        .iter()
                        .rev()
                        .find(|(begin, _)| *begin <= piece.from)
                        .unwrap();
                    (first + piece.from - begin, piece.to - piece.from)
                })
                .collect()
        };
        let before = from_picture(&[span(1000, 600)], &whole);
        let after = from_picture(&[span(1000, 200), span(1330, 270)], &cut);
        // The last pieces of the clip, after the cut, are made from the same frames in both.
        assert_eq!(before.last(), after.last());
        assert_eq!(before[before.len() - 2], after[after.len() - 2]);
    }

    #[test]
    fn the_first_piece_is_made_to_hold_an_opening() {
        let pieces = vec![
            Window { from: 0, to: 20 },
            Window { from: 20, to: 70 },
            Window { from: 70, to: 100 },
        ];
        assert_eq!(hold_start(pieces.clone(), 10), pieces);
        assert_eq!(
            hold_start(pieces.clone(), 40),
            [Window { from: 0, to: 70 }, Window { from: 70, to: 100 }]
        );
        assert_eq!(hold_start(pieces, 500), [Window { from: 0, to: 100 }]);
    }

    #[test]
    fn the_last_piece_is_made_to_hold_a_fade() {
        let pieces = vec![
            Window { from: 0, to: 70 },
            Window { from: 70, to: 90 },
            Window { from: 90, to: 100 },
        ];
        assert_eq!(hold_end(pieces.clone(), 5), pieces);
        assert_eq!(
            hold_end(pieces.clone(), 15),
            [Window { from: 0, to: 70 }, Window { from: 70, to: 100 }]
        );
        assert_eq!(hold_end(pieces, 500), [Window { from: 0, to: 100 }]);
    }

    #[test]
    fn a_stretch_too_short_to_stand_alone_joins_a_neighbour() {
        // A 10 frame stretch after a long one is joined to the one after it; one at the end, to the one before.
        let pieces = split(
            &[span(0, 75), span(500, 10), span(900, 75), span(2000, 5)],
            LENGTHS,
            &[],
        );
        assert_eq!(lengths(&pieces), [75, 90]);
        let alone = split(&[span(0, 8)], LENGTHS, &[]);
        assert_eq!(lengths(&alone), [8]);
    }

    #[test]
    fn the_key_changes_with_the_job_the_pictures_and_the_files_and_with_nothing_else() {
        let job = vec!["-i".to_string(), "a.mp4".to_string()];
        let base = key(1, &job, "aax25", "f|1|2");
        assert_eq!(base, key(1, &job, "aax25", "f|1|2"));
        assert_ne!(base, key(2, &job, "aax25", "f|1|2"));
        assert_ne!(
            base,
            key(1, &["-i".into(), "b.mp4".into()], "aax25", "f|1|2")
        );
        assert_ne!(base, key(1, &job, "bbx25", "f|1|2"));
        assert_ne!(base, key(1, &job, "aax25", "f|1|3"));
    }

    #[test]
    fn caption_runs_go_by_what_the_pictures_hold_not_what_they_are_called() {
        let folder = crate::process::scratch("preview-hashes");
        std::fs::write(folder.join("0000.png"), "same").unwrap();
        std::fs::write(folder.join("0007.png"), "same").unwrap();
        std::fs::write(folder.join("0008.png"), "other").unwrap();
        let list = |names: &[&str]| CaptionList {
            frames: names
                .iter()
                .enumerate()
                .map(|(n, file)| CaptionFrame {
                    start: n as f64,
                    end: n as f64 + 1.0,
                    file: (*file).into(),
                })
                .collect(),
            width: None,
            endcard: None,
            ticker: None,
            ..Default::default()
        };
        let (a, b, c) = (
            list(&["0000.png"]),
            list(&["0007.png"]),
            list(&["0008.png"]),
        );
        let hashes =
            PictureHashes::read(&folder, &list(&["0000.png", "0007.png", "0008.png"])).unwrap();
        assert_eq!(hashes.runs(&a, 25.0), hashes.runs(&b, 25.0));
        assert_ne!(hashes.runs(&a, 25.0), hashes.runs(&c, 25.0));
    }
}
