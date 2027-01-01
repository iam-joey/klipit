//! Clips that are ready before the rest. In a long video the strong model is at once asked about the first minutes by
//! themselves, and while the first pass is still reading, its strongest finds go to the strong model a few at a time. Each pass
//! the same checks as every clip (the ending check too) and is handed on at once, so that its video can be made while the
//! picking goes on. A clip handed on is always among the chosen; whether it takes one of the places asked for is decided by the
//! final ranking (see [`kept_first`]).

use super::checks;
use super::Settled;
use super::Pick;
use crate::speech::Sentence;

/// The most clips handed on early. The rest are chosen by the ranking of all of them together.
pub const MOST: usize = 3;
/// The most finds asked about ahead of the rest, and in how many requests at most: each request costs its instructions again,
/// so the good finds of one window go together.
pub(super) const MOST_ASKED: usize = 4;
pub(super) const MOST_REQUESTS: usize = 2;
/// The opening that is picked from by itself, at once, while the whole video is still being read: its length in seconds, the
/// least length of a video for which that is worth a request of its own, and how many clips are asked of it. It counts as one
/// of the [`MOST_REQUESTS`].
pub(super) const OPENING_SECONDS: f64 = 8.0 * 60.0;
pub(super) const OPENING_AT_LEAST: f64 = 12.0 * 60.0;
pub(super) const OPENING_CLIPS: usize = 2;
/// How good the first pass has to say a find is to be asked about on its own...
pub(super) const FIND_AT_LEAST: u8 = 7;
/// ...and the total the finished clip has to reach to be handed on.
pub(super) const TOTAL_AT_LEAST: f32 = 7.0;

/// Whether two stretches of sentences are the same clip, as [`checks::merge_overlaps`] judges it: more than half of the shorter.
fn same_stretch(a: (usize, usize), b: (usize, usize), sentences: &[Sentence]) -> bool {
    let span = |(first, last): (usize, usize)| (sentences[first - 1].start, sentences[last - 1].end);
    let ((from, to), (other_from, other_to)) = (span(a), span(b));
    to.min(other_to) - from.max(other_from) > 0.5 * (to - from).min(other_to - other_from)
}

/// Whether there is a place for `pick` among those handed on: no more than [`MOST`] or than were asked for, none of its kind
/// beyond that kind's share, and no repeat.
pub(super) fn has_room(pick: &Pick, handed_on: &[Pick], settled: &Settled, sentences: &[Sentence]) -> bool {
    let of_its_kind = handed_on.iter().filter(|other| other.length_kind == pick.length_kind).count();
    // With short and long clips looked for, a clip of no kind is never among the chosen.
    let share = match pick.length_kind {
        _ if settled.lengths.len() < 2 => settled.count,
        Some(kind) => settled.quota(kind),
        None => 0,
    };
    handed_on.len() < MOST.min(settled.count)
        && of_its_kind < share
        && !handed_on.iter().any(|other| other.length_kind == pick.length_kind && same_stretch((other.first, other.last), (pick.first, pick.last), sentences))
}

/// [`checks::best_first`] over all of them together, with the clips handed on in front, in the order they were handed on. They
/// take a place only when they are among the best: each stands in the ranking with the total it was given there (`rest` still
/// holds its double), or with its own when it has none. One that is not among the best is still among the chosen, since its
/// video is made, and takes no place from a better moment: there is then one clip more than was asked for.
pub(super) fn kept_first(handed_on: Vec<Pick>, mut rest: Vec<Pick>, settled: &Settled, sentences: &[Sentence]) -> (Vec<Pick>, usize) {
    if handed_on.is_empty() {
        return checks::best_first(rest, settled);
    }
    let same = |a: &Pick, b: &Pick| a.length_kind == b.length_kind && same_stretch((a.first, a.last), (b.first, b.last), sentences);
    let mut standing = Vec::new();
    for clip in &handed_on {
        // `rest` is best first: the first double found is the best version of the moment.
        let total = rest.iter().find(|other| same(other, clip)).map_or(clip.total, |double| double.total);
        rest.retain(|other| !same(other, clip));
        standing.push(Pick { total, ..clip.clone() });
    }
    let is_handed_on = |pick: &Pick| handed_on.iter().any(|clip| (clip.first, clip.last, clip.length_kind) == (pick.first, pick.last, pick.length_kind));
    let mut all = rest;
    all.extend(standing);
    all.sort_by(|a, b| b.total.total_cmp(&a.total));
    let (ranked, places) = checks::best_first(all, settled);
    let (mut best, mut others): (Vec<Pick>, Vec<Pick>) = (handed_on.clone(), Vec::new());
    for (at, pick) in ranked.into_iter().enumerate().filter(|(_, pick)| !is_handed_on(pick)) {
        if at < places { best.push(pick) } else { others.push(pick) }
    }
    let chosen = best.len();
    best.extend(others);
    (best, chosen)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eight seconds of talk in every ten.
    fn talk() -> Vec<Sentence> {
        (0..100).map(|at| Sentence { text: format!("Line {at}."), start: at as f64 * 10.0, end: at as f64 * 10.0 + 8.0, first_word: 0, word_count: 1 }).collect()
    }

    fn pick(first: usize, total: f32) -> Pick {
        serde_json::from_value(serde_json::json!({"first": first, "last": first + 3, "start": (first - 1) as f64 * 10.0, "end": (first + 3) as f64 * 10.0,
            "category": "funny", "scores": {"hook": 5, "moment": 5, "stands_alone": 5, "energy": 5, "share": 5}, "total": total, "title": "t", "reason": "r", "risky": false}))
        .unwrap()
    }

    fn kept(handed_on: Vec<Pick>, rest: Vec<Pick>, count: usize) -> Vec<(usize, f32)> {
        let settled = Settled { instruction: None, categories: Vec::new(), lengths: Vec::new(), shortest: 20.0, longest: 60.0, count, from: 0.0, to: 1000.0, content_type: "podcast".into() };
        let (picks, chosen) = kept_first(handed_on, rest, &settled, &talk());
        picks[..chosen].iter().map(|pick| (pick.first, pick.total)).collect()
    }

    #[test]
    fn a_clip_handed_on_takes_a_place_only_when_it_is_among_the_best() {
        // Among the best two: it takes one of the two places.
        assert_eq!(kept(vec![pick(1, 9.0)], vec![pick(20, 8.0), pick(40, 7.0)], 2), [(1, 9.0), (20, 8.0)]);
        // Two later moments are better: both keep their places, and the clip whose video is made comes on top.
        assert_eq!(kept(vec![pick(1, 7.5)], vec![pick(20, 9.0), pick(40, 8.0), pick(60, 6.0)], 2), [(1, 7.5), (20, 9.0), (40, 8.0)]);
        // The ranking that saw them all says what it is worth: its double there, not the total it was handed on with.
        assert_eq!(kept(vec![pick(1, 9.5)], vec![pick(20, 9.0), pick(40, 8.0), pick(1, 6.0)], 2), [(1, 9.5), (20, 9.0), (40, 8.0)]);
        assert_eq!(kept(vec![pick(1, 7.0)], vec![pick(1, 9.9), pick(20, 9.0), pick(40, 8.0)], 2), [(1, 7.0), (20, 9.0)]);
        // One clip asked for.
        assert_eq!(kept(vec![pick(1, 7.5)], vec![pick(20, 9.0)], 1), [(1, 7.5), (20, 9.0)]);
    }
}
