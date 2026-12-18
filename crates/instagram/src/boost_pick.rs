//! Which posted Reel is worth boosting (running as an ad), and which is not, from its own numbers.
//!
//! Every verdict is relative to the account's own reels, never to global numbers: each signal is the reel's value divided by the median of the account's
//! reels (the median, so that one reel that went huge does not set the bar). 1.0 is "a usual reel of yours".
//!
//! * Not judged at all: a reel that already has a boost that cost or may cost money ([`counts_as_boosted`]), one older than [`MAX_AGE`] (boosting an old
//!   reel rarely pays) and one younger than [`MIN_AGE`] or with fewer than [`MIN_VIEWS`] views (too early to tell).
//! * Baseline: the account's posted, not boosted reels that are at least [`MIN_AGE`] old (boosted reels have ad views in them). A rate (shares, saves,
//!   likes per view, completion) is only taken from a reel with at least [`MIN_VIEWS`] views, so 3 views with 1 share can neither win nor set the bar.
//!   A signal needs at least [`MIN_BASELINE`] reels to take its median from; with fewer it is skipped.
//! * Signals and weights (shares bring new people, so they weigh most):
//!   share rate 0.35, views against the median at the same age 0.20, save rate 0.20, watch completion 0.15, like rate 0.10.
//!   The score is the weighted mean of the signals that could be worked out (at least two are needed, else "not enough to compare").
//! * A rate is smoothed, `(rate + k) / (median + k)`, with a small `k` (about a tenth of a typical rate), so that a median of zero does not divide by
//!   zero and a single share on a small reel cannot make a huge ratio. Each ratio is held between 0 and [`CAP`].
//! * Completion is the average watch time over the clip's length (from the post's recipe); without a length the signal is skipped.
//! * Views at the same age: the reel's views at its own age (at most 48 hours) against the other reels' views at that age, from the nearest reading;
//!   from 48 hours on, each reel's reading near two days, or its first reading when it was tracked late (see [`crate::lessons::fair_or_first_reading`]).
//! * A score of at least [`GOOD_AT`] is "Good to boost", but only for the best [`MOST_GOOD`] reels (the others that clear the bar are "Maybe"); below
//!   [`DONT_BELOW`] is "Don't boost"; in between is "Maybe". One veto: a reel people leave in under half the usual watch time (completion below
//!   [`LEAVE_EARLY`] of the usual) is "Don't boost" whatever its other numbers say, because an ad would pay to show it to people who leave.
//!
//! All plain arithmetic on what is passed in, so it is tested without Instagram, a clock or a disk.

use serde::Serialize;

use crate::boost::Stage;
use crate::lessons::{fair_or_first_reading, median, COMPARE_AT};
use crate::queue::{Post, State};
use crate::stats::{PostStats, Snapshot};

pub const HOUR: i64 = 3600;
pub const DAY: i64 = 24 * HOUR;
/// A reel younger than this has not had its numbers settle.
pub const MIN_AGE: i64 = DAY;
/// Boosting a reel older than this rarely pays.
pub const MAX_AGE: i64 = 21 * DAY;
/// Views a reel needs before its rates mean anything.
pub const MIN_VIEWS: u64 = 100;
/// Reels needed to take a median from.
pub const MIN_BASELINE: usize = 3;
/// A score this many times the account's usual reel is "clearly above".
pub const GOOD_AT: f64 = 1.3;
/// A score below this is "Don't boost".
pub const DONT_BELOW: f64 = 0.8;
/// A reel whose average watch is under this share of the usual is "Don't boost" however the rest looks (the score is held under [`DONT_BELOW`]).
const LEAVE_EARLY: f64 = 0.5;
/// The most reels called "Good to boost" at one time.
pub const MOST_GOOD: usize = 2;
/// No single signal counts for more than this many times the usual.
const CAP: f64 = 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Good,
    Maybe,
    /// "Don't boost".
    Dont,
    TooEarly,
    AlreadyBoosted,
    TooOld,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Pick {
    pub post_id: String,
    pub verdict: Verdict,
    /// One line in plain words.
    pub reason: String,
    /// 1.0 is a usual reel of the account; none when the reel was not scored.
    pub score: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BoostPicks {
    /// One for each posted reel, in the order given.
    pub picks: Vec<Pick>,
    /// The ids of the reels called "Good to boost", best first (at most [`MOST_GOOD`]).
    pub best: Vec<String>,
}

/// One post with what is known of it.
pub struct Input<'a> {
    pub post: &'a Post,
    pub stats: Option<&'a PostStats>,
    /// The clip's length in seconds, from its recipe, when known.
    pub seconds: Option<f64>,
    /// The stages of the boosts this post had.
    pub boosts: Vec<Stage>,
}

/// Whether a boost means the reel is "already boosted": one that is open or over. A boost that failed or was turned down by Meta spent nothing.
pub fn counts_as_boosted(stage: Stage) -> bool {
    !matches!(stage, Stage::Failed | Stage::Rejected)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Share,
    Views,
    Save,
    Watch,
    Like,
}

impl Kind {
    fn weight(self) -> f64 {
        match self {
            Kind::Share => 0.35,
            Kind::Views => 0.20,
            Kind::Save => 0.20,
            Kind::Watch => 0.15,
            Kind::Like => 0.10,
        }
    }

    /// About a tenth of a typical rate (shares are around 0.5% of views, saves 1%, likes 1% to 5%).
    fn prior(self) -> f64 {
        match self {
            Kind::Share => 0.0005,
            Kind::Save => 0.001,
            Kind::Like => 0.003,
            Kind::Views | Kind::Watch => 0.0,
        }
    }
}

/// How one signal of a reel compares with the account's usual.
#[derive(Debug, Clone, Copy)]
struct Signal {
    kind: Kind,
    /// Smoothed and capped: what the score is made of.
    ratio: f64,
    /// The plain value over the median, when the median is above zero: what the sentence says.
    plain: Option<f64>,
}

/// A posted reel with its newest numbers.
struct Reel<'a> {
    input: &'a Input<'a>,
    posted_at: i64,
    age: i64,
    latest: Option<&'a Snapshot>,
    boosted: bool,
}

impl Reel<'_> {
    fn views(&self) -> u64 {
        self.latest.and_then(|snapshot| snapshot.numbers.views).unwrap_or(0)
    }

    /// A count per view, when Instagram gave the count and the reel has enough views for a rate.
    fn rate(&self, count: impl Fn(&Snapshot) -> Option<u64>) -> Option<f64> {
        let latest = self.latest?;
        let views = latest.numbers.views.filter(|views| *views >= MIN_VIEWS)?;
        count(latest).map(|count| count as f64 / views as f64)
    }

    /// How much of the clip people watched on average (1.0 is all of it), when the length and the watch time are known.
    fn completion(&self) -> Option<f64> {
        let latest = self.latest?;
        latest.numbers.views.filter(|views| *views >= MIN_VIEWS)?;
        let seconds = self.input.seconds.filter(|seconds| *seconds > 0.0)?;
        latest.numbers.avg_watch_ms.map(|ms| ms as f64 / 1000.0 / seconds)
    }
}

/// The reel's views at `target` seconds after posting. From two days on it is the reading near two days (or the first one, for a reel tracked late);
/// before that, the nearest reading when it is within a quarter of the target (at least 3 hours) of it.
fn views_at(posted_at: i64, snapshots: &[Snapshot], target: i64) -> Option<f64> {
    if target >= COMPARE_AT {
        return fair_or_first_reading(posted_at, snapshots).and_then(|(snapshot, _)| snapshot.numbers.views).map(|views| views as f64);
    }
    let allowed = (target / 4).max(3 * HOUR);
    let off = |snapshot: &&Snapshot| (snapshot.taken_at - posted_at - target).abs();
    snapshots.iter().filter(|snapshot| snapshot.numbers.views.is_some()).min_by_key(off).filter(|snapshot| off(snapshot) <= allowed).and_then(|snapshot| snapshot.numbers.views).map(|views| views as f64)
}

/// `value` over `usual`, each helped by `prior` so that a zero usual is not divided by, and held to the range 0 to [`CAP`].
fn smoothed(value: f64, usual: f64, prior: f64) -> f64 {
    if usual + prior <= 0.0 {
        return 1.0;
    }
    ((value + prior) / (usual + prior)).clamp(0.0, CAP)
}

/// One signal: `value` against the median of `others`, when there are enough of them.
fn signal(kind: Kind, value: Option<f64>, others: &[f64]) -> Option<Signal> {
    let value = value?;
    if others.len() < MIN_BASELINE {
        return None;
    }
    let usual = median(others)?;
    Some(Signal { kind, ratio: smoothed(value, usual, kind.prior()), plain: (usual > 0.0).then(|| value / usual) })
}

/// The newest reading that has views.
fn latest_reading(stats: Option<&PostStats>) -> Option<&Snapshot> {
    stats?.snapshots.iter().filter(|snapshot| snapshot.numbers.views.is_some()).max_by_key(|snapshot| snapshot.taken_at)
}

enum Step {
    Done(Verdict, String),
    Scored(f64, Vec<Signal>),
}

impl Step {
    fn score(&self) -> Option<f64> {
        match self {
            Step::Scored(score, _) => Some(*score),
            Step::Done(..) => None,
        }
    }
}

/// A verdict for each posted post in `inputs`. `now` is in seconds since 1970.
pub fn pick(inputs: &[Input], now: i64) -> BoostPicks {
    let reels: Vec<Reel> = inputs
        .iter()
        .filter(|input| input.post.state == State::Posted)
        .map(|input| {
            let posted_at = input.post.posted_at.unwrap_or(input.post.updated_at);
            Reel { input, posted_at, age: now - posted_at, latest: latest_reading(input.stats), boosted: input.boosts.iter().copied().any(counts_as_boosted) }
        })
        .collect();
    let baseline: Vec<&Reel> = reels.iter().filter(|reel| !reel.boosted && reel.latest.is_some() && reel.age >= MIN_AGE).collect();
    let shares: Vec<f64> = baseline.iter().filter_map(|reel| reel.rate(|snapshot| snapshot.numbers.shares)).collect();
    let saves: Vec<f64> = baseline.iter().filter_map(|reel| reel.rate(|snapshot| snapshot.numbers.saved)).collect();
    let likes: Vec<f64> = baseline.iter().filter_map(|reel| reel.rate(|snapshot| snapshot.numbers.likes)).collect();
    let completions: Vec<f64> = baseline.iter().filter_map(|reel| reel.completion()).collect();

    let steps: Vec<Step> = reels
        .iter()
        .map(|reel| {
            if reel.boosted {
                return Step::Done(Verdict::AlreadyBoosted, "You already boosted this reel".into());
            }
            if reel.age > MAX_AGE {
                return Step::Done(Verdict::TooOld, "Posted over 3 weeks ago. Boosting an old reel rarely pays".into());
            }
            if reel.age < MIN_AGE {
                return Step::Done(Verdict::TooEarly, "Posted less than a day ago. Give it time to show how it does".into());
            }
            if reel.views() < MIN_VIEWS {
                return Step::Done(Verdict::TooEarly, format!("Only {} so far. Too few to tell", if reel.views() == 1 { "1 view".to_string() } else { format!("{} views", reel.views()) }));
            }
            let target = reel.age.min(COMPARE_AT);
            let views_usual: Vec<f64> = baseline.iter().filter_map(|other| views_at(other.posted_at, &other.input.stats?.snapshots, target)).collect();
            let own_views = reel.input.stats.and_then(|stats| views_at(reel.posted_at, &stats.snapshots, target));
            let signals: Vec<Signal> = [
                signal(Kind::Share, reel.rate(|snapshot| snapshot.numbers.shares), &shares),
                signal(Kind::Views, own_views, &views_usual),
                signal(Kind::Save, reel.rate(|snapshot| snapshot.numbers.saved), &saves),
                signal(Kind::Watch, reel.completion(), &completions),
                signal(Kind::Like, reel.rate(|snapshot| snapshot.numbers.likes), &likes),
            ]
            .into_iter()
            .flatten()
            .collect();
            if signals.len() < 2 {
                return Step::Done(Verdict::Maybe, "Not enough numbers to compare it with your other reels yet".into());
            }
            let weight: f64 = signals.iter().map(|signal| signal.kind.weight()).sum();
            let score = signals.iter().map(|signal| signal.kind.weight() * signal.ratio).sum::<f64>() / weight;
            // People leaving in half the time they usually stay makes an ad a waste, whatever the rest says.
            let leaves_early = signals.iter().any(|signal| signal.kind == Kind::Watch && signal.ratio < LEAVE_EARLY);
            Step::Scored(if leaves_early { score.min(DONT_BELOW - 0.01) } else { score }, signals)
        })
        .collect();

    // The best few above the bar are "Good to boost"; a tie goes to the newer reel.
    let mut above: Vec<(usize, f64)> = steps.iter().enumerate().filter_map(|(index, step)| step.score().filter(|score| *score >= GOOD_AT).map(|score| (index, score))).collect();
    above.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| reels[b.0].posted_at.cmp(&reels[a.0].posted_at)));
    let good: Vec<usize> = above.iter().take(MOST_GOOD).map(|(index, _)| *index).collect();

    let picks = reels
        .iter()
        .zip(steps)
        .enumerate()
        .map(|(index, (reel, step))| {
            let post_id = reel.input.post.id.clone();
            match step {
                Step::Done(verdict, reason) => Pick { post_id, verdict, reason, score: None },
                Step::Scored(score, signals) => {
                    let (verdict, reason) = if good.contains(&index) {
                        (Verdict::Good, high_words(reel, strongest(&signals)))
                    } else if score >= GOOD_AT {
                        (Verdict::Maybe, "Does well, but your top picks are stronger".to_string())
                    } else if score < DONT_BELOW {
                        (Verdict::Dont, weakest_words(reel, &signals))
                    } else {
                        (Verdict::Maybe, middling_words(reel, &signals))
                    };
                    Pick { post_id, verdict, reason, score: Some(score) }
                }
            }
        })
        .collect();
    BoostPicks { picks, best: good.iter().map(|index| reels[*index].input.post.id.clone()).collect() }
}

fn times(ratio: f64) -> String {
    if (ratio - ratio.round()).abs() < 0.05 || ratio >= 10.0 {
        format!("{ratio:.0}\u{d7}")
    } else {
        format!("{ratio:.1}\u{d7}")
    }
}

/// "average watch 4 s of 38 s"
fn watch_words(reel: &Reel) -> String {
    let seconds = reel.input.seconds.unwrap_or(0.0);
    let watched = reel.latest.and_then(|snapshot| snapshot.numbers.avg_watch_ms).unwrap_or(0) as f64 / 1000.0;
    format!("average watch {watched:.0} s of {seconds:.0} s")
}

/// What a signal says when it is high.
fn high_words(reel: &Reel, signal: &Signal) -> String {
    let more = |verb: &str, noun: &str| match signal.plain {
        Some(plain) => format!("People {verb} it {} more than your other reels", times(plain)),
        None => format!("People {verb} it, and hardly any of your other reels get {noun}"),
    };
    match signal.kind {
        Kind::Share => more("share", "shares"),
        Kind::Save => more("save", "saves"),
        Kind::Like => more("like", "likes"),
        Kind::Watch => format!("People stay longer than on your other reels: {}", watch_words(reel)),
        Kind::Views => format!("{} the views of your usual reel at this age", times(signal.plain.unwrap_or(1.0))),
    }
}

/// The signal furthest above the usual; the heavier one when two are level.
fn strongest(signals: &[Signal]) -> &Signal {
    signals.iter().max_by(|a, b| a.ratio.total_cmp(&b.ratio).then_with(|| a.kind.weight().total_cmp(&b.kind.weight()))).expect("a scored reel has signals")
}

fn middling_words(reel: &Reel, signals: &[Signal]) -> String {
    let best = strongest(signals);
    if best.ratio >= GOOD_AT {
        format!("{}, but the rest is about average", high_words(reel, best))
    } else {
        "About as well as your usual reel".to_string()
    }
}

fn weakest_words(reel: &Reel, signals: &[Signal]) -> String {
    let weakest = signals.iter().min_by(|a, b| a.ratio.total_cmp(&b.ratio).then_with(|| b.kind.weight().total_cmp(&a.kind.weight()))).expect("a scored reel has signals");
    let low = |kind: Kind| signals.iter().any(|signal| signal.kind == kind && signal.ratio < DONT_BELOW);
    match weakest.kind {
        Kind::Watch => format!("People leave early: {}", watch_words(reel)),
        Kind::Views | Kind::Share if low(Kind::Views) && low(Kind::Share) => "Fewer views and shares than your usual reel".to_string(),
        Kind::Views => "Fewer views than your usual reel at this age".to_string(),
        Kind::Share => "Fewer shares than your other reels".to_string(),
        Kind::Save => "Fewer saves than your other reels".to_string(),
        Kind::Like => "Fewer likes than your other reels".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Numbers;
    use crate::queue::Progress;

    const NOW: i64 = 1_800_000_000;

    fn post(n: usize, posted_at: i64) -> Post {
        Post {
            id: format!("post-{n}"),
            video_key: format!("yt-{n}"),
            clip_id: format!("clip-{n}"),
            title: format!("Title {n}"),
            account: "acct".into(),
            username: "podcastpage".into(),
            caption: format!("Caption {n}"),
            cover: None,
            share_to_feed: true,
            post_at: None,
            state: State::Posted,
            progress: Progress::default(),
            failed_step: None,
            detail: None,
            cover_note: None,
            late_secs: None,
            late_closed: false,
            container: None,
            uploaded: true,
            cover_photo: None,
            media_id: Some(format!("m{n}")),
            permalink: None,
            attempts: 1,
            retry_at: None,
            unsure: false,
            created_at: posted_at,
            updated_at: posted_at,
            posted_at: Some(posted_at),
            practice: false,
            recipe: None,
        }
    }

    /// One reel's numbers: views, shares, saves, likes, average watch in seconds.
    #[derive(Clone, Copy)]
    struct N(u64, u64, u64, u64, u64);

    struct Rig {
        posts: Vec<Post>,
        stats: Vec<PostStats>,
        seconds: Vec<Option<f64>>,
        boosts: Vec<Vec<Stage>>,
    }

    impl Rig {
        fn new() -> Self {
            Rig { posts: Vec::new(), stats: Vec::new(), seconds: Vec::new(), boosts: Vec::new() }
        }

        /// A reel posted `age` seconds before [`NOW`], with one reading taken now, and a 40 s clip.
        fn add(&mut self, age: i64, n: N) -> usize {
            let index = self.posts.len() + 1;
            let post = post(index, NOW - age);
            let numbers = Numbers { views: Some(n.0), shares: Some(n.1), saved: Some(n.2), likes: Some(n.3), avg_watch_ms: Some(n.4 * 1000), ..Numbers::default() };
            self.stats.push(PostStats { post_id: post.id.clone(), snapshots: vec![Snapshot { taken_at: NOW, numbers }], ..PostStats::default() });
            self.posts.push(post);
            self.seconds.push(Some(40.0));
            self.boosts.push(Vec::new());
            index - 1
        }

        /// Five ordinary reels: 1000 views, 5 shares, 10 saves, 40 likes, 12 s of 40 s watched.
        fn usual(&mut self, count: usize) {
            for n in 0..count {
                self.add((5 + n as i64) * DAY, N(1000, 5, 10, 40, 12));
            }
        }

        fn run(&self) -> BoostPicks {
            let inputs: Vec<Input> = (0..self.posts.len()).map(|i| Input { post: &self.posts[i], stats: Some(&self.stats[i]), seconds: self.seconds[i], boosts: self.boosts[i].clone() }).collect();
            pick(&inputs, NOW)
        }
    }

    fn of<'a>(done: &'a BoostPicks, index: usize) -> &'a Pick {
        &done.picks[index]
    }

    #[test]
    fn a_reel_people_share_three_times_more_is_good_and_says_so() {
        let mut rig = Rig::new();
        rig.usual(5);
        let star = rig.add(6 * DAY, N(1000, 15, 10, 40, 12));
        let done = rig.run();
        assert_eq!(of(&done, star).verdict, Verdict::Good);
        assert_eq!(of(&done, star).reason, "People share it 3\u{d7} more than your other reels");
        assert_eq!(done.best, vec!["post-6"]);
        // Usual reels are plain Maybe.
        assert!((0..5).all(|i| of(&done, i).verdict == Verdict::Maybe), "{:?}", done.picks);
        assert_eq!(of(&done, 0).reason, "About as well as your usual reel");
    }

    #[test]
    fn at_most_two_reels_are_good_best_first_and_the_rest_that_clear_the_bar_are_maybe() {
        let mut rig = Rig::new();
        rig.usual(5);
        let a = rig.add(6 * DAY, N(1000, 12, 10, 40, 12));
        let b = rig.add(6 * DAY, N(1000, 20, 10, 40, 12));
        let c = rig.add(6 * DAY, N(1000, 16, 10, 40, 12));
        let done = rig.run();
        assert_eq!(done.best, vec![format!("post-{}", b + 1), format!("post-{}", c + 1)]);
        assert_eq!(of(&done, b).verdict, Verdict::Good);
        assert_eq!(of(&done, c).verdict, Verdict::Good);
        assert_eq!(of(&done, a).verdict, Verdict::Maybe);
        assert_eq!(of(&done, a).reason, "Does well, but your top picks are stronger");
        assert_eq!(done.picks.iter().filter(|pick| pick.verdict == Verdict::Good).count(), 2);
    }

    #[test]
    fn a_score_just_under_one_point_three_times_the_usual_is_not_good() {
        let mut rig = Rig::new();
        rig.usual(5);
        // Shares 1.6x the usual (smoothed 1.55) and the rest usual: 0.35 * 1.55 + 0.65 = 1.19.
        let near = rig.add(6 * DAY, N(1000, 8, 10, 40, 12));
        let done = rig.run();
        assert!(of(&done, near).score.unwrap() < GOOD_AT);
        assert_eq!(of(&done, near).verdict, Verdict::Maybe);
        assert!(done.best.is_empty());
    }

    #[test]
    fn nothing_standing_out_gives_no_best_pick() {
        let mut rig = Rig::new();
        rig.usual(6);
        let done = rig.run();
        assert!(done.best.is_empty());
        assert!(done.picks.iter().all(|pick| pick.verdict == Verdict::Maybe));
    }

    #[test]
    fn a_small_reel_with_a_lucky_share_neither_wins_nor_sets_the_bar() {
        let mut rig = Rig::new();
        rig.usual(5);
        // 3 views with 1 share (a 33% share rate), and 90 views with 9 shares: under the floor of 100 views.
        let tiny = rig.add(3 * DAY, N(3, 1, 0, 0, 1));
        let small = rig.add(4 * DAY, N(90, 9, 3, 10, 12));
        let done = rig.run();
        assert_eq!(of(&done, tiny).verdict, Verdict::TooEarly);
        assert_eq!(of(&done, small).verdict, Verdict::TooEarly);
        assert_eq!(of(&done, tiny).reason, "Only 3 views so far. Too few to tell");
        assert!(done.best.is_empty());
        // Nor did they move the baseline: a usual reel stays at a score of 1.
        assert!((of(&done, 0).score.unwrap() - 1.0).abs() < 1e-9, "{:?}", of(&done, 0));
    }

    #[test]
    fn exactly_one_hundred_views_is_enough_and_a_reel_under_a_day_is_too_early() {
        let mut rig = Rig::new();
        rig.usual(5);
        let hundred = rig.add(3 * DAY, N(100, 1, 1, 4, 12));
        let fresh = rig.add(DAY - 1, N(5000, 200, 50, 400, 30));
        let day = rig.add(DAY, N(5000, 200, 50, 400, 30));
        let done = rig.run();
        assert!(of(&done, hundred).score.is_some());
        assert_eq!(of(&done, fresh).verdict, Verdict::TooEarly);
        assert_eq!(of(&done, fresh).reason, "Posted less than a day ago. Give it time to show how it does");
        assert!(of(&done, day).score.is_some(), "a day old is old enough");
    }

    #[test]
    fn an_old_reel_is_too_old_and_says_why() {
        let mut rig = Rig::new();
        rig.usual(5);
        let edge = rig.add(21 * DAY, N(5000, 200, 50, 400, 30));
        let old = rig.add(21 * DAY + 1, N(5000, 200, 50, 400, 30));
        let done = rig.run();
        assert!(of(&done, edge).score.is_some(), "21 days exactly is still in time");
        assert_eq!(of(&done, old).verdict, Verdict::TooOld);
        assert_eq!(of(&done, old).reason, "Posted over 3 weeks ago. Boosting an old reel rarely pays");
        assert!(!done.best.contains(&"post-7".to_string()));
    }

    #[test]
    fn a_reel_with_a_boost_is_already_boosted_unless_the_boost_never_started() {
        let mut rig = Rig::new();
        rig.usual(5);
        let running = rig.add(6 * DAY, N(60_000, 900, 500, 3000, 30));
        let finished = rig.add(7 * DAY, N(1000, 5, 10, 40, 12));
        let stopped = rig.add(7 * DAY, N(1000, 5, 10, 40, 12));
        let failed = rig.add(7 * DAY, N(1000, 5, 10, 40, 12));
        let rejected = rig.add(7 * DAY, N(1000, 5, 10, 40, 12));
        rig.boosts[running] = vec![Stage::Running];
        rig.boosts[finished] = vec![Stage::Finished];
        rig.boosts[stopped] = vec![Stage::Stopped];
        rig.boosts[failed] = vec![Stage::Failed];
        rig.boosts[rejected] = vec![Stage::Rejected, Stage::Failed];
        let done = rig.run();
        for index in [running, finished, stopped] {
            assert_eq!(of(&done, index).verdict, Verdict::AlreadyBoosted, "{index}");
        }
        assert_eq!(of(&done, failed).verdict, Verdict::Maybe);
        assert_eq!(of(&done, rejected).verdict, Verdict::Maybe);
        // The boosted reel's ad views are not in the baseline: a usual reel is still a usual reel.
        assert!((of(&done, 0).score.unwrap() - 1.0).abs() < 1e-9);
        assert!(done.best.is_empty());
        // It is already boosted even when also old or new.
        rig.posts[running].posted_at = Some(NOW - 40 * DAY);
        assert_eq!(of(&rig.run(), running).verdict, Verdict::AlreadyBoosted);
    }

    #[test]
    fn a_reel_people_leave_early_is_not_worth_boosting_and_says_how_early() {
        let mut rig = Rig::new();
        rig.usual(5);
        rig.seconds[0] = Some(38.0);
        let bad = rig.add(6 * DAY, N(1000, 5, 10, 40, 4));
        rig.seconds[bad] = Some(38.0);
        let done = rig.run();
        assert_eq!(of(&done, bad).verdict, Verdict::Dont);
        assert_eq!(of(&done, bad).reason, "People leave early: average watch 4 s of 38 s");
    }

    #[test]
    fn great_shares_do_not_save_a_reel_people_leave_at_once() {
        let mut rig = Rig::new();
        rig.usual(5);
        let reel = rig.add(6 * DAY, N(1000, 30, 10, 40, 3));
        let done = rig.run();
        assert_eq!(of(&done, reel).verdict, Verdict::Dont);
        assert!(of(&done, reel).score.unwrap() < DONT_BELOW);
        assert!(done.best.is_empty());
        assert_eq!(of(&done, reel).reason, "People leave early: average watch 3 s of 40 s");
    }

    #[test]
    fn few_views_and_few_shares_is_dont_boost() {
        let mut rig = Rig::new();
        rig.usual(5);
        let weak = rig.add(6 * DAY, N(150, 0, 1, 4, 12));
        let done = rig.run();
        assert_eq!(of(&done, weak).verdict, Verdict::Dont);
        assert_eq!(of(&done, weak).reason, "Fewer views and shares than your usual reel");
    }

    #[test]
    fn without_the_clip_length_the_watch_signal_is_skipped_and_the_rest_still_decide() {
        let mut rig = Rig::new();
        rig.usual(5);
        let star = rig.add(6 * DAY, N(1000, 15, 10, 40, 1));
        rig.seconds[star] = None;
        let done = rig.run();
        // Its watch time is awful, but nobody knows its length: it is judged on shares, views, saves and likes.
        assert_eq!(of(&done, star).verdict, Verdict::Good);
        // Without a length on any reel, nothing says "leave early".
        let mut none = Rig::new();
        none.usual(5);
        none.seconds.iter_mut().for_each(|seconds| *seconds = None);
        let poor = none.add(6 * DAY, N(150, 0, 0, 1, 1));
        none.seconds[poor] = None;
        assert!(!of(&none.run(), poor).reason.contains("leave early"));
    }

    #[test]
    fn the_median_decides_so_one_huge_reel_does_not_make_the_rest_look_bad() {
        let mut rig = Rig::new();
        rig.usual(5);
        rig.add(8 * DAY, N(900_000, 20_000, 5000, 40_000, 30));
        let done = rig.run();
        assert!(done.picks[..5].iter().all(|pick| pick.verdict == Verdict::Maybe), "{:?}", done.picks);
    }

    #[test]
    fn a_median_of_zero_shares_does_not_divide_by_zero() {
        let mut rig = Rig::new();
        for n in 0..5 {
            rig.add((5 + n) * DAY, N(1000, 0, 10, 40, 12));
        }
        let shared = rig.add(6 * DAY, N(1000, 8, 10, 40, 12));
        let done = rig.run();
        let pick = of(&done, shared);
        assert!(pick.score.unwrap().is_finite());
        assert_eq!(pick.verdict, Verdict::Good);
        assert_eq!(pick.reason, "People share it, and hardly any of your other reels get shares");
        // And a reel that also has none is a usual reel, not an error.
        assert!((of(&done, 0).score.unwrap() - 1.0).abs() < 0.2);
    }

    #[test]
    fn with_too_few_reels_to_compare_the_answer_is_maybe_and_says_so() {
        let mut rig = Rig::new();
        rig.add(5 * DAY, N(1000, 50, 10, 40, 12));
        rig.add(6 * DAY, N(1000, 5, 10, 40, 12));
        let done = rig.run();
        assert!(done.picks.iter().all(|pick| pick.verdict == Verdict::Maybe && pick.score.is_none()));
        assert_eq!(done.picks[0].reason, "Not enough numbers to compare it with your other reels yet");
        assert!(done.best.is_empty());
    }

    #[test]
    fn a_reel_without_any_reading_is_too_early_and_one_not_posted_is_left_out() {
        let mut rig = Rig::new();
        rig.usual(5);
        let none = rig.add(6 * DAY, N(1000, 5, 10, 40, 12));
        rig.stats[none].snapshots.clear();
        let failed = rig.add(6 * DAY, N(1000, 5, 10, 40, 12));
        rig.posts[failed].state = State::Failed;
        let done = rig.run();
        assert_eq!(done.picks.len(), 6, "the failed post gets no pick");
        assert_eq!(of(&done, none).verdict, Verdict::TooEarly);
        assert_eq!(of(&done, none).reason, "Only 0 views so far. Too few to tell");
    }

    #[test]
    fn a_young_reel_is_compared_with_the_others_at_its_own_age() {
        let at = 1_000_000;
        let snaps = vec![
            Snapshot { taken_at: at + 2 * HOUR, numbers: Numbers { views: Some(10), ..Numbers::default() } },
            Snapshot { taken_at: at + 30 * HOUR, numbers: Numbers { views: Some(300), ..Numbers::default() } },
            Snapshot { taken_at: at + 50 * HOUR, numbers: Numbers { views: Some(500), ..Numbers::default() } },
        ];
        assert_eq!(views_at(at, &snaps, 30 * HOUR), Some(300.0));
        assert_eq!(views_at(at, &snaps, 28 * HOUR), Some(300.0), "within a quarter of the age");
        assert_eq!(views_at(at, &snaps, 12 * HOUR), None, "no reading near 12 h");
        assert_eq!(views_at(at, &snaps, COMPARE_AT), Some(500.0));
        // A reel tracked late has only a first reading: used for the two-day mark, and for nothing younger.
        let late = vec![Snapshot { taken_at: at + 9 * DAY, numbers: Numbers { views: Some(800), ..Numbers::default() } }];
        assert_eq!(views_at(at, &late, COMPARE_AT), Some(800.0));
        assert_eq!(views_at(at, &late, 30 * HOUR), None);
    }

    #[test]
    fn a_day_old_reel_with_a_good_start_is_compared_by_its_age_not_its_final_views() {
        let mut rig = Rig::new();
        // Five reels that had 400 views after about a day and 1000 at two days.
        for n in 0..5 {
            let index = rig.add((5 + n) * DAY, N(1000, 5, 10, 40, 12));
            let posted = rig.posts[index].posted_at.unwrap();
            rig.stats[index].snapshots.insert(0, Snapshot { taken_at: posted + 26 * HOUR, numbers: Numbers { views: Some(400), ..Numbers::default() } });
            rig.stats[index].snapshots.insert(1, Snapshot { taken_at: posted + 48 * HOUR, numbers: Numbers { views: Some(1000), ..Numbers::default() } });
        }
        // 26 h old with 800 views: twice what the others had at that age, though under their final 1000.
        let young = rig.add(26 * HOUR, N(800, 5, 10, 40, 12));
        let done = rig.run();
        let score = of(&done, young).score.unwrap();
        // Views 2x, the rest 1x (800 views at 5 shares is a 0.6% rate against 0.5%: a little above): clearly above the usual.
        assert!(score > 1.2, "{score}");
    }
}
