//! Clips that are ready before the rest. In a long video the strong model is at once asked about the first minutes by
//! themselves, and while the first pass is still reading, its strongest finds go to the strong model a few at a time. Each pass
//! the same checks as every clip (the ending check too) and is handed on at once, so that its video can be made while the
//! picking goes on. A clip handed on keeps its place whatever is found later.

use super::checks::{self, Draft};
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

/// Whether `draft` repeats one of the clips handed on.
pub(super) fn repeats(draft: &Draft, handed_on: &[Pick], sentences: &[Sentence]) -> bool {
    handed_on.iter().any(|pick| pick.length_kind == draft.length_kind && same_stretch((pick.first, pick.last), (draft.first, draft.last), sentences))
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

/// [`checks::best_first`] with the clips handed on in front, in the order they were handed on, and always among the chosen.
pub(super) fn kept_first(handed_on: Vec<Pick>, rest: Vec<Pick>, settled: &Settled) -> (Vec<Pick>, usize) {
    if handed_on.is_empty() {
        return checks::best_first(rest, settled);
    }
    let early = handed_on.len();
    // Totals no clip can reach, so that they are chosen first; their own are put back after.
    let mut all: Vec<Pick> = handed_on.iter().enumerate().map(|(at, pick)| Pick { total: 1000.0 - at as f32, ..pick.clone() }).collect();
    all.extend(rest);
    let (mut picks, chosen) = checks::best_first(all, settled);
    for (pick, own) in picks.iter_mut().zip(handed_on) {
        *pick = own;
    }
    debug_assert!(chosen >= early);
    (picks, chosen)
}
