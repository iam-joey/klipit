//! What a long stream is made of: stretches of real play, and the stretches that are not (a break, "starting soon" and ending screens, a
//! change to something that is not the game).
//!
//! A stream of eleven hours has a streamer who steps away, shows a "be right back" screen, talks to the chat with no game, watches videos
//! and comes back. None of that is a clip, and it must not:
//!
//! * become a clip, or the setup or the hook of one (the stretch has no signal strength, so no window is made of it);
//! * make what is usual look different: the sound's rare-second scale (see [`super::audio::calibrate`]) and the chat's usual rate (see
//!   [`super::chat::track`]) are read over real play only, and the burst of chat that greets the streamer coming back is not a moment;
//! * be crossed by a clip: a clip that starts in one stretch and ends in another is cut back to the stretch its moment is in
//!   ([`enforce`]).
//!
//! Where the stretches are comes from two places: the site's own chapters when it has them (Twitch writes a chapter at each change of
//! category: a "Just Chatting" chapter in a game stream), and the sound: a break is a long stretch with no speech and no game, a steady
//! level or silence ([`breaks`]). The picture is not read for this: what is read of it (see [`super::gate`]) already drops a clip that is a
//! frozen or blurred screen.

use serde::{Deserialize, Serialize};

use crate::intake::Chapter;
use crate::picks::Pick;
use crate::speech::Transcript;

/// A stretch of sound is read in blocks of this many seconds.
const BLOCK: usize = 20;
/// A block is dull (no speech, no game: music at a steady level, or silence) when the level moves less than this much in it, in dB
/// (the span from the quietest to the loudest of its seconds, leaving out the extreme tenth on each side)...
const DULL_SPREAD: f32 = 4.0;
/// ...or is quieter than this, in dB under what the stream's own sound is mostly at.
const DULL_QUIET: f32 = 30.0;
/// A run of dull blocks this long (seconds) is a break. A streamer who stops talking for a minute while the game goes on is not on a break.
const BREAK_LEAST: usize = 150;
/// What a stretch of dull sound is called. It cannot be told what it is from the sound: a "be right back" screen with music, silence, and someone
/// else's video playing (steady sound, the streamer saying nothing) all look the same, and none of them is a clip of the streamer playing.
const BREAK_TITLE: &str = "no speech and no game sound: a break, a screen, or a video playing";
/// A single block that is not dull inside a run of dull ones (a cough, a chat sound) does not end it.
const BREAK_GAP: usize = 1;
/// The burst of chat that welcomes the streamer back is not a moment: chat counts for nothing this many seconds after a return.
pub const GREETING: usize = 90;
/// A clip cut back to its stretch must keep at least this much.
pub const LEAST_CLIP: f64 = 15.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The streamer playing: where the clips are.
    Play,
    /// A break, a starting-soon or an ending screen.
    Break,
    /// A chapter that is not the game (Just Chatting, a watch party, music): left out of the find.
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start: f64,
    pub end: f64,
    pub kind: Kind,
    /// The chapter's title, or what was found ("break").
    pub title: String,
}

impl Segment {
    pub fn seconds(&self) -> f64 {
        self.end - self.start
    }
}

/// Categories that are not a game. A chapter with one of these titles is not the streamer playing, whatever else it shows.
const NOT_GAMES: [&str; 22] = [
    "just chatting",
    "irl",
    "talk shows & podcasts",
    "music",
    "art",
    "asmr",
    "travel & outdoors",
    "science & technology",
    "sports",
    "special events",
    "pools, hot tubs & beaches",
    "just sleeping",
    "makers & crafting",
    "fitness & health",
    "food & drink",
    "i'm only sleeping",
    "software and game development",
    "animals, aquariums & zoos",
    "beauty & body art",
    "politics",
    "watch party",
    "slots & casino",
];

/// Whether a chapter's title is a game (or anything that is not on the list of what is not).
pub fn is_game(title: &str) -> bool {
    let title = title.trim().to_lowercase();
    !NOT_GAMES.contains(&title.as_str())
}

/// The stretches of a stream of `duration` seconds: its chapters (the ones that are not a game are [`Kind::Other`]) with the breaks found in
/// `level` (the sound's level for each second, in dB) cut out of the stretches of play. They cover the stream from 0 to `duration`, in order.
pub fn find(duration: f64, chapters: &[Chapter], level: &[f32]) -> Vec<Segment> {
    let mut parts: Vec<Segment> = chapters
        .iter()
        .filter(|chapter| chapter.end > chapter.start)
        .map(|chapter| Segment {
            start: chapter.start.clamp(0.0, duration),
            end: chapter.end.clamp(0.0, duration),
            kind: if is_game(&chapter.title) {
                Kind::Play
            } else {
                Kind::Other
            },
            title: chapter.title.clone(),
        })
        .filter(|segment| segment.end > segment.start)
        .collect();
    parts.sort_by(|a, b| a.start.total_cmp(&b.start));
    // Chapters that do not cover the stream (a site that gives none, or gaps between them) leave the rest as play.
    let mut covered: Vec<Segment> = Vec::new();
    let mut at = 0.0;
    for part in parts {
        let start = part.start.max(at);
        if start >= part.end {
            continue;
        }
        if start > at + 0.5 {
            covered.push(Segment {
                start: at,
                end: start,
                kind: Kind::Play,
                title: String::new(),
            });
        }
        covered.push(Segment {
            start,
            ..part.clone()
        });
        at = part.end;
    }
    if at < duration - 0.5 {
        covered.push(Segment {
            start: at,
            end: duration,
            kind: Kind::Play,
            title: String::new(),
        });
    }
    let mut out = Vec::new();
    let runs = breaks(level);
    for part in covered {
        if part.kind != Kind::Play {
            out.push(part);
            continue;
        }
        let mut from = part.start;
        for (a, b) in &runs {
            let (a, b) = (a.max(from), b.min(part.end));
            if b - a < BREAK_LEAST as f64 * 0.9 {
                continue;
            }
            if a > from {
                out.push(Segment {
                    start: from,
                    end: a,
                    kind: Kind::Play,
                    title: part.title.clone(),
                });
            }
            out.push(Segment {
                start: a,
                end: b,
                kind: Kind::Break,
                title: BREAK_TITLE.into(),
            });
            from = b;
        }
        if from < part.end {
            out.push(Segment {
                start: from,
                end: part.end,
                kind: Kind::Play,
                title: part.title.clone(),
            });
        }
    }
    out
}

/// The runs of the sound with no speech and no game in them: each (start, end) in seconds. A block is dull when its level hardly moves or it is
/// nearly silent (see [`DULL_SPREAD`] and [`DULL_QUIET`]); a break is [`BREAK_LEAST`] seconds of them or more.
pub fn breaks(level: &[f32]) -> Vec<(f64, f64)> {
    let blocks: Vec<&[f32]> = level.chunks(BLOCK).collect();
    if blocks.is_empty() {
        return Vec::new();
    }
    // What the stream is mostly at: the middle of the loud half of its seconds.
    let mut sorted: Vec<f32> = level.iter().copied().filter(|v| v.is_finite()).collect();
    sorted.sort_unstable_by(f32::total_cmp);
    let usual = sorted.get(sorted.len() * 3 / 4).copied().unwrap_or(0.0);
    let dull: Vec<bool> = blocks
        .iter()
        .map(|block| {
            let mut values: Vec<f32> = block.iter().copied().filter(|v| v.is_finite()).collect();
            if values.len() < BLOCK / 2 {
                return false;
            }
            values.sort_unstable_by(f32::total_cmp);
            let (low, high) = (
                values[values.len() / 10],
                values[values.len() - 1 - values.len() / 10],
            );
            high - low < DULL_SPREAD || values[values.len() / 2] < usual - DULL_QUIET
        })
        .collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < dull.len() {
        if !dull[at] {
            at += 1;
            continue;
        }
        // Take the run, letting [`BREAK_GAP`] blocks that are not dull sit inside it.
        let (mut end, mut gap) = (at, 0);
        let mut last_dull = at;
        while end < dull.len() {
            if dull[end] {
                last_dull = end;
                gap = 0;
            } else {
                gap += 1;
                if gap > BREAK_GAP {
                    break;
                }
            }
            end += 1;
        }
        let (from, to) = (at * BLOCK, ((last_dull + 1) * BLOCK).min(level.len()));
        if to - from >= BREAK_LEAST {
            out.push((from as f64, to as f64));
        }
        at = end.max(last_dull + 1);
    }
    out
}

/// For each of `seconds` seconds: whether it is real play (a stretch that is not a break or another chapter).
pub fn play_mask(segments: &[Segment], seconds: usize) -> Vec<bool> {
    let mut mask = vec![segments.is_empty(); seconds];
    for segment in segments.iter().filter(|segment| segment.kind == Kind::Play) {
        for second in
            segment.start.floor().max(0.0) as usize..(segment.end.ceil() as usize).min(seconds)
        {
            mask[second] = true;
        }
    }
    mask
}

/// The stretch of play that holds `second`: its start and end. `None` when the second is in a break or another chapter. A stream whose
/// stretches are not known (an empty list) is all one.
pub fn play_around(segments: &[Segment], second: f64) -> Option<(f64, f64)> {
    if segments.is_empty() {
        return Some((0.0, f64::MAX));
    }
    segments
        .iter()
        .find(|segment| {
            segment.kind == Kind::Play && segment.start <= second && second < segment.end
        })
        .map(|segment| (segment.start, segment.end))
}

/// The stretches of play of a length that is worth a camera of their own (see `gaming::look`).
pub fn plays(segments: &[Segment]) -> Vec<(f64, f64)> {
    segments
        .iter()
        .filter(|segment| segment.kind == Kind::Play)
        .map(|segment| (segment.start, segment.end))
        .collect()
}

/// Cuts each pick back to the stretch of play its moment is in, and drops one that has nothing left worth a clip. A pick whose moment (its
/// peak, or its middle) is in a break or another chapter goes. Returns how many were cut back and how many dropped.
pub fn enforce(
    picks: &mut Vec<Pick>,
    transcript: &Transcript,
    segments: &[Segment],
) -> (usize, usize) {
    if segments.is_empty() {
        return (0, 0);
    }
    let (mut cut, mut dropped) = (0, 0);
    picks.retain_mut(|pick| {
        let at = pick.peak_at.map_or((pick.start + pick.end) / 2.0, |share| pick.start + f64::from(share) * (pick.end - pick.start));
        let Some((from, to)) = play_around(segments, at) else {
            dropped += 1;
            return false;
        };
        let (start, end) = (pick.start.max(from), pick.end.min(to));
        if start == pick.start && end == pick.end {
            return true;
        }
        if end - start < LEAST_CLIP {
            dropped += 1;
            return false;
        }
        let was = (pick.start, pick.end);
        crate::gaming::shape::retarget(pick, transcript, start, end, at.clamp(start, end));
        pick.adjustments.push(crate::picks::Adjustment {
            points: 0.0,
            reason: format!("gaming segments: the clip ran from {:.0} s to {:.0} s across the end of a stretch of play; it is cut back to {:.0} to {:.0} s", was.0, was.1, start, end),
        });
        cut += 1;
        true
    });
    (cut, dropped)
}

/// The words for a person: what a stretch is.
pub fn describe(segment: &Segment) -> String {
    let what = match segment.kind {
        Kind::Play => "play",
        Kind::Break => "break",
        Kind::Other => "not the game",
    };
    if segment.title.is_empty() || segment.title == what {
        format!("{what} ({})", crate::moments::clock(segment.start))
    } else {
        format!(
            "{what}, {} ({})",
            segment.title,
            crate::moments::clock(segment.start)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(start: f64, end: f64, title: &str) -> Chapter {
        Chapter {
            start,
            end,
            title: title.into(),
        }
    }

    /// A stream's level: speech and game (the level jumps about), with `dull` stretches of a steady level and `silent` ones.
    fn level(seconds: usize, dull: &[(usize, usize)], silent: &[(usize, usize)]) -> Vec<f32> {
        (0..seconds)
            .map(|second| {
                if silent.iter().any(|(a, b)| (*a..*b).contains(&second)) {
                    -75.0
                } else if dull.iter().any(|(a, b)| (*a..*b).contains(&second)) {
                    -30.0 + (second % 2) as f32
                } else {
                    -28.0 + [0.0, 9.0, -6.0, 4.0, -11.0, 7.0, 2.0][second % 7]
                }
            })
            .collect()
    }

    #[test]
    fn a_game_chapter_is_play_and_a_chat_chapter_is_not() {
        assert!(is_game("Grand Theft Auto VI") && is_game("Fortnite") && is_game("Counter-Strike"));
        assert!(
            !is_game("Just Chatting")
                && !is_game(" just chatting ")
                && !is_game("Music")
                && !is_game("IRL")
        );
        let parts = find(
            39755.0,
            &[
                chapter(0.0, 8691.0, "Grand Theft Auto VI"),
                chapter(8691.0, 10099.0, "Just Chatting"),
                chapter(10099.0, 39755.0, "Grand Theft Auto VI"),
            ],
            &[],
        );
        let kinds: Vec<(f64, f64, Kind)> = parts.iter().map(|s| (s.start, s.end, s.kind)).collect();
        assert_eq!(
            kinds,
            vec![
                (0.0, 8691.0, Kind::Play),
                (8691.0, 10099.0, Kind::Other),
                (10099.0, 39755.0, Kind::Play)
            ]
        );
    }

    #[test]
    fn a_stream_with_no_chapters_is_one_stretch_of_play() {
        let parts = find(3600.0, &[], &level(3600, &[], &[]));
        assert_eq!(
            parts,
            vec![Segment {
                start: 0.0,
                end: 3600.0,
                kind: Kind::Play,
                title: String::new()
            }]
        );
    }

    #[test]
    fn a_long_steady_stretch_and_a_long_silence_are_breaks_and_a_short_one_is_not() {
        // 0-3600 s: a steady stretch of 300 s (music over a be-right-back screen) at 1000 s, silence for 240 s at 2000 s, 60 s of steady at 3000 s.
        let sound = level(3600, &[(1000, 1300), (3000, 3060)], &[(2000, 2240)]);
        let found = breaks(&sound);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(
            (found[0].0 - 1000.0).abs() <= 20.0 && (found[0].1 - 1300.0).abs() <= 20.0,
            "{found:?}"
        );
        assert!(
            (found[1].0 - 2000.0).abs() <= 20.0 && (found[1].1 - 2240.0).abs() <= 20.0,
            "{found:?}"
        );
        let parts = find(3600.0, &[], &sound);
        let kinds: Vec<Kind> = parts.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![Kind::Play, Kind::Break, Kind::Play, Kind::Break, Kind::Play]
        );
        // They cover the stream with no gap.
        assert!(
            parts
                .windows(2)
                .all(|pair| (pair[0].end - pair[1].start).abs() < 1e-9)
                && parts[0].start == 0.0
                && parts.last().unwrap().end == 3600.0
        );
    }

    #[test]
    fn a_stream_that_is_quiet_all_through_has_no_break_to_find() {
        // A streamer who never talks over a game that is nearly silent: the stream's own usual is the quiet one.
        let sound: Vec<f32> = (0..3600)
            .map(|second| -60.0 + [0.0, 12.0, -8.0, 5.0, 9.0][second % 5])
            .collect();
        assert!(breaks(&sound).is_empty());
        assert!(breaks(&[]).is_empty());
    }

    #[test]
    fn a_break_inside_a_chat_chapter_is_left_as_the_chapter() {
        let sound = level(3600, &[(1000, 1300)], &[]);
        let parts = find(
            3600.0,
            &[
                chapter(0.0, 900.0, "Fortnite"),
                chapter(900.0, 1500.0, "Just Chatting"),
                chapter(1500.0, 3600.0, "Fortnite"),
            ],
            &sound,
        );
        let kinds: Vec<Kind> = parts.iter().map(|s| s.kind).collect();
        assert_eq!(kinds, vec![Kind::Play, Kind::Other, Kind::Play]);
    }

    #[test]
    fn the_play_mask_and_the_stretch_around_a_second_leave_breaks_out() {
        let parts = find(3600.0, &[], &level(3600, &[(1000, 1300)], &[]));
        let mask = play_mask(&parts, 3600);
        assert!(mask[500] && !mask[1100] && mask[2000]);
        assert_eq!(
            play_around(&parts, 500.0).map(|(a, b)| (a, b)),
            Some((0.0, parts[0].end))
        );
        assert!(play_around(&parts, 1100.0).is_none());
        assert_eq!(play_around(&[], 5.0), Some((0.0, f64::MAX)));
        assert!(play_mask(&[], 10).iter().all(|play| *play));
    }

    #[test]
    fn a_clip_is_cut_back_to_the_stretch_its_moment_is_in_and_one_in_a_break_goes() {
        use crate::gaming::shape::tests::{a_pick_scored, talk};
        let transcript = talk(1000);
        let segments = vec![
            Segment {
                start: 0.0,
                end: 500.0,
                kind: Kind::Play,
                title: String::new(),
            },
            Segment {
                start: 500.0,
                end: 700.0,
                kind: Kind::Break,
                title: "break".into(),
            },
            Segment {
                start: 700.0,
                end: 1000.0,
                kind: Kind::Play,
                title: String::new(),
            },
        ];
        let mut inside = a_pick_scored(200.0, 240.0, 7.0);
        let mut crossing = a_pick_scored(470.0, 520.0, 7.0);
        crossing.peak_at = Some(0.2);
        let mut in_break = a_pick_scored(560.0, 600.0, 7.0);
        let mut too_little = a_pick_scored(490.0, 510.0, 7.0);
        too_little.peak_at = Some(0.2);
        inside.peak_at = None;
        in_break.peak_at = None;
        let mut picks = vec![inside, crossing, in_break, too_little];
        let (cut, dropped) = enforce(&mut picks, &transcript, &segments);
        assert_eq!((cut, dropped), (1, 2));
        assert_eq!(picks.len(), 2);
        assert_eq!((picks[0].start, picks[0].end), (200.0, 240.0));
        assert_eq!((picks[1].start, picks[1].end), (470.0, 500.0));
        assert!(picks[1]
            .adjustments
            .last()
            .unwrap()
            .reason
            .contains("cut back"));
        // Nothing is known of a stream's stretches: nothing is touched.
        let mut one = vec![a_pick_scored(100.0, 140.0, 7.0)];
        assert_eq!(enforce(&mut one, &transcript, &[]), (0, 0));
    }
}
