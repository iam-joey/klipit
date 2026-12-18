//! What works: learns from the posted Reels' numbers which kinds of clips do best.
//!
//! * Posts are compared at the same age: each one by its views at the reading nearest to 48 hours after it went out (a reading more than a day away
//!   from that is no use). A post younger than 48 hours is left out, since it has not had its two days yet.
//! * Exception, for a post that was only tracked after its first three days (Clipkit's stats started later than the post): its earliest reading is used,
//!   because views mostly settle after two or three days. Such a post is marked ([`BestReel::from_first_reading`], [`Lessons::from_first_reading`]).
//!   A post tracked from birth keeps the strict rule: a gap in its readings around 48 hours leaves it out.
//! * A group of posts is summed up by its median, never its mean, so that one reel that went huge does not decide.
//! * A lesson is shown only when each group compared has at least [`MIN_GROUP`] posts and the better one is at least [`MIN_RATIO`] times the other.
//! * The factors: hook at the start, music, podcast or gaming, how long the clip is, the caption look, the time of day and the day of the week it was
//!   posted (the person's own clock), and the account. Share rate and average watch time are second signals on the same groups.
//!
//! All of it is plain arithmetic on what is passed in ([`Input`]), so it is tested without Instagram, a clock or a disk.

use serde::Serialize;

use crate::queue::{ClipFacts, Post, State};
use crate::stats::{PostStats, Snapshot};

/// A post is compared by how it was doing this long after it went out.
pub const COMPARE_AT: i64 = 48 * 3600;
/// The reading used must be at most this far from [`COMPARE_AT`].
pub const MOST_OFF: i64 = 24 * 3600;
/// Posts needed in each group before a lesson is drawn from it.
pub const MIN_GROUP: usize = 3;
/// How many times better a group must be before it is called better.
pub const MIN_RATIO: f64 = 1.3;
/// Posts with a fair reading needed before any lesson is looked for: two groups of [`MIN_GROUP`].
pub const MIN_POSTS: usize = 2 * MIN_GROUP;
/// The most lessons shown.
pub const MOST_LESSONS: usize = 5;

/// One post with what is known of it.
pub struct Input<'a> {
    pub post: &'a Post,
    pub stats: Option<&'a PostStats>,
    /// What its clip was like: written down at posting, or looked up in the clip for an older post; none when neither is possible.
    pub recipe: Option<ClipFacts>,
}

/// One post's numbers at the fair age.
#[derive(Debug, Clone, PartialEq)]
struct Row<'a> {
    post: &'a Post,
    recipe: Option<ClipFacts>,
    views: u64,
    /// Shares per view, when Instagram gave the shares.
    share_rate: Option<f64>,
    avg_watch_ms: Option<u64>,
    posted_at: i64,
    /// Its numbers are the first reading Clipkit has, taken after the two-day window, not the reading at two days.
    from_first_reading: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lesson {
    /// Which factor: "hook", "music", "kind", "length", "captions", "hour", "weekend", "account".
    pub factor: String,
    /// "views", "share_rate" or "watch_time": what was compared.
    pub metric: String,
    /// The lesson in a sentence.
    pub text: String,
    /// What else the same groups show, in short sentences ("They were also shared more.").
    pub also: Vec<String>,
    /// How many times better the better group is.
    pub ratio: f64,
    pub better_posts: usize,
    pub other_posts: usize,
}

/// The reel with the most views at the fair age.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BestReel {
    pub post_id: String,
    pub title: String,
    pub caption: String,
    pub username: String,
    pub permalink: Option<String>,
    pub posted_at: i64,
    pub views: u64,
    /// The views are from the first reading Clipkit took (after the first three days), not from two days after posting.
    pub from_first_reading: bool,
    /// What it was like, in a few words each ("Hook at the start", "Podcast", "38 s").
    pub traits: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    /// Fewer than [`MIN_POSTS`] posts have their two days: not enough to compare.
    NotEnough,
    /// Enough posts, and no difference big enough to call.
    NothingStandsOut,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Lessons {
    pub status: Status,
    /// Posts that could be compared.
    pub counted: usize,
    /// Posts needed before lessons are looked for.
    pub needed: usize,
    /// Posted reels still younger than two days (or with no reading near that age yet): they count once they have.
    pub waiting: usize,
    /// Of the posts counted, how many are counted by their first reading because none was taken around two days (they were posted before stats began).
    pub from_first_reading: usize,
    pub lessons: Vec<Lesson>,
    pub best: Option<BestReel>,
}

/// The reading nearest to 48 hours after posting, when one is within a day of it.
pub fn fair_reading(posted_at: i64, snapshots: &[Snapshot]) -> Option<&Snapshot> {
    let target = posted_at + COMPARE_AT;
    snapshots.iter().filter(|snapshot| snapshot.numbers.views.is_some()).min_by_key(|snapshot| (snapshot.taken_at - target).abs()).filter(|snapshot| (snapshot.taken_at - target).abs() <= MOST_OFF)
}

/// The reading to compare a post by, and whether it is its first reading rather than one at two days: the one near 48 hours when there is one
/// ([`fair_reading`]); otherwise, for a post whose readings all began after that window, its earliest reading with views.
pub fn fair_or_first_reading(posted_at: i64, snapshots: &[Snapshot]) -> Option<(&Snapshot, bool)> {
    if let Some(fair) = fair_reading(posted_at, snapshots) {
        return Some((fair, false));
    }
    let first = snapshots.iter().filter(|snapshot| snapshot.numbers.views.is_some()).min_by_key(|snapshot| snapshot.taken_at)?;
    (first.taken_at - (posted_at + COMPARE_AT) > MOST_OFF).then_some((first, true))
}

/// The middle value (the mean of the two middle ones for an even count).
pub fn median(values: &[f64]) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let mid = sorted.len() / 2;
    match sorted.len() {
        0 => None,
        len if len % 2 == 1 => Some(sorted[mid]),
        _ => Some((sorted[mid - 1] + sorted[mid]) / 2.0),
    }
}

/// How long a clip is, in the buckets the lessons use. The label is what the screen says.
pub fn length_bucket(seconds: f64) -> &'static str {
    if seconds < 30.0 {
        "under 30 s"
    } else if seconds < 45.0 {
        "30 to 45 s"
    } else if seconds <= 60.0 {
        "45 to 60 s"
    } else {
        "over 60 s"
    }
}

/// Morning (5 to 12), afternoon (12 to 17), evening (17 to 22) or night (22 to 5), by the hour on the person's clock.
pub fn hour_bucket(hour: i64) -> &'static str {
    match hour {
        5..=11 => "morning",
        12..=16 => "afternoon",
        17..=21 => "evening",
        _ => "night",
    }
}

/// The person's local hour (0 to 23) and whether it is a Saturday or Sunday, for a time in seconds since 1970 and the clock's offset from UTC then.
pub fn local_parts(at: i64, utc_offset: i64) -> (i64, bool) {
    let local = at + utc_offset;
    let hour = local.rem_euclid(86_400) / 3600;
    // 1 January 1970 was a Thursday; Monday is 0.
    let weekday = (local.div_euclid(86_400) + 3).rem_euclid(7);
    (hour, weekday >= 5)
}

/// The offset of this computer's clock from UTC at `at`, in seconds.
pub fn local_offset(at: i64) -> i64 {
    use chrono::{Local, Offset, TimeZone};
    Local.timestamp_opt(at, 0).single().map_or(0, |time| i64::from(time.offset().fix().local_minus_utc()))
}

fn rows<'a>(inputs: &'a [Input<'a>], now: i64) -> (Vec<Row<'a>>, usize) {
    let mut rows = Vec::new();
    let mut waiting = 0;
    for input in inputs.iter().filter(|input| input.post.state == State::Posted) {
        let Some(posted_at) = input.post.posted_at else { continue };
        if now - posted_at < COMPARE_AT {
            waiting += 1;
            continue;
        }
        let Some((reading, from_first_reading)) = input.stats.and_then(|stats| fair_or_first_reading(posted_at, &stats.snapshots)) else { continue };
        let views = reading.numbers.views.unwrap_or(0);
        rows.push(Row {
            post: input.post,
            recipe: input.recipe.clone(),
            views,
            share_rate: reading.numbers.shares.filter(|_| views > 0).map(|shares| shares as f64 / views as f64),
            avg_watch_ms: reading.numbers.avg_watch_ms,
            posted_at,
            from_first_reading,
        });
    }
    (rows, waiting)
}

/// A factor: which group each post is in (none when the post says nothing about it), and how the groups are told in a sentence.
struct Factor<'a> {
    name: &'static str,
    /// The post's group label, or none.
    group: Box<dyn Fn(&Row) -> Option<String> + 'a>,
    /// "Clips with a hook at the start" for a group label.
    phrase: Box<dyn Fn(&str) -> String>,
    /// For a factor of two groups, the better group's sentence says no more; for several it names the group it beat.
    two_groups: bool,
}

fn factors<'a>(offset: &'a dyn Fn(i64) -> i64) -> Vec<Factor<'a>> {
    let yes_no = |on: bool| if on { "yes" } else { "no" }.to_string();
    vec![
        Factor {
            name: "hook",
            group: Box::new(move |row| row.recipe.as_ref().map(|recipe| yes_no(recipe.hook_on))),
            phrase: Box::new(|label| if label == "yes" { "Clips with a hook at the start".into() } else { "Clips without a hook at the start".into() }),
            two_groups: true,
        },
        Factor {
            name: "music",
            group: Box::new(move |row| row.recipe.as_ref().map(|recipe| yes_no(recipe.music_on))),
            phrase: Box::new(|label| if label == "yes" { "Clips with music".into() } else { "Clips without music".into() }),
            two_groups: true,
        },
        Factor {
            name: "kind",
            group: Box::new(|row| row.recipe.as_ref().and_then(|recipe| recipe.kind.clone()).filter(|kind| !kind.trim().is_empty())),
            phrase: Box::new(|label| format!("{} clips", capitalised(label))),
            two_groups: false,
        },
        Factor {
            name: "length",
            group: Box::new(|row| row.recipe.as_ref().filter(|recipe| recipe.seconds > 0.0).map(|recipe| length_bucket(recipe.seconds).to_string())),
            phrase: Box::new(|label| format!("Clips {label} long")),
            two_groups: false,
        },
        Factor {
            name: "captions",
            group: Box::new(|row| row.recipe.as_ref().map(|recipe| recipe.caption_look.clone()).filter(|look| !look.trim().is_empty())),
            phrase: Box::new(|label| format!("Clips with the \u{201c}{}\u{201d} captions", look_name(label))),
            two_groups: false,
        },
        Factor {
            name: "hour",
            group: Box::new(move |row| Some(hour_bucket(local_parts(row.posted_at, offset(row.posted_at)).0).to_string())),
            phrase: Box::new(|label| if label == "night" { "Reels posted at night".to_string() } else { format!("Reels posted in the {label}") }),
            two_groups: false,
        },
        Factor {
            name: "weekend",
            group: Box::new(move |row| Some(if local_parts(row.posted_at, offset(row.posted_at)).1 { "weekends" } else { "weekdays" }.to_string())),
            phrase: Box::new(|label| format!("Reels posted on {label}")),
            two_groups: true,
        },
        Factor { name: "account", group: Box::new(|row| Some(row.post.username.clone())), phrase: Box::new(|label| format!("Reels on @{label}")), two_groups: false },
    ]
}

fn capitalised(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

/// "podcast_punch" as people would say it: "Podcast punch".
fn look_name(style: &str) -> String {
    capitalised(&style.replace(['_', '-'], " "))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    Views,
    ShareRate,
    WatchTime,
}

impl Metric {
    fn name(self) -> &'static str {
        match self {
            Metric::Views => "views",
            Metric::ShareRate => "share_rate",
            Metric::WatchTime => "watch_time",
        }
    }

    fn of(self, row: &Row) -> Option<f64> {
        match self {
            Metric::Views => Some(row.views as f64),
            Metric::ShareRate => row.share_rate,
            Metric::WatchTime => row.avg_watch_ms.map(|ms| ms as f64),
        }
    }
}

/// The two groups of a factor that are compared on a metric: the one with the highest median and the one with the lowest, among groups of at least
/// [`MIN_GROUP`] posts. None when there are not two such groups, or the lowest is zero (nothing to say "times" about).
#[derive(Debug, Clone, PartialEq)]
struct Contest {
    better: String,
    other: String,
    better_posts: usize,
    other_posts: usize,
    better_median: f64,
    other_median: f64,
}

impl Contest {
    fn ratio(&self) -> f64 {
        self.better_median / self.other_median
    }
}

fn contest(rows: &[Row], factor: &Factor, metric: Metric) -> Option<Contest> {
    let mut groups: Vec<(String, Vec<f64>)> = Vec::new();
    for row in rows {
        let (Some(label), Some(value)) = ((factor.group)(row), metric.of(row)) else { continue };
        match groups.iter_mut().find(|(have, _)| *have == label) {
            Some((_, values)) => values.push(value),
            None => groups.push((label, vec![value])),
        }
    }
    let mut medians: Vec<(String, usize, f64)> = groups.into_iter().filter(|(_, values)| values.len() >= MIN_GROUP).filter_map(|(label, values)| Some((label, values.len(), median(&values)?))).collect();
    if medians.len() < 2 {
        return None;
    }
    medians.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.0.cmp(&b.0)));
    let (better, other) = (medians.first()?.clone(), medians.last()?.clone());
    (other.2 > 0.0).then_some(Contest { better: better.0, other: other.0, better_posts: better.1, other_posts: other.1, better_median: better.2, other_median: other.2 })
}

fn times(ratio: f64) -> String {
    format!("{ratio:.1}\u{d7}")
}

fn posts_words(better: usize, other: usize) -> String {
    format!("{better} vs {other} posts")
}

fn sentence(factor: &Factor, metric: Metric, found: &Contest) -> String {
    let who = (factor.phrase)(&found.better);
    let ratio = times(found.ratio());
    let counts = posts_words(found.better_posts, found.other_posts);
    let versus = if factor.two_groups { String::new() } else { format!(" than {}", lower_first(&(factor.phrase)(&found.other))) };
    match metric {
        Metric::Views => format!("{who} got {ratio} more views{versus} ({counts})"),
        Metric::ShareRate => format!("{who} were shared {ratio} as often per view{versus} ({counts})"),
        Metric::WatchTime => format!("{who} kept people watching {ratio} longer{versus} ({counts})"),
    }
}

/// "Clips without music" as it reads after "than": the first letter small, unless it starts with an @ name or a quote.
fn lower_first(text: &str) -> String {
    let mut letters = text.chars();
    match letters.next() {
        Some(first) if first.is_alphabetic() => first.to_lowercase().chain(letters).collect(),
        _ => text.to_string(),
    }
}

/// How a metric of the better group compares, as a short note on a lesson about views, when the same groups show the same way on it.
fn also(rows: &[Row], factor: &Factor, found: &Contest, metric: Metric) -> Option<String> {
    let same = contest(rows, factor, metric)?;
    if same.better != found.better || same.ratio() < MIN_RATIO {
        return None;
    }
    Some(match metric {
        Metric::ShareRate => "They were shared more per view, too.".to_string(),
        Metric::WatchTime => "People watched them for longer, too.".to_string(),
        Metric::Views => return None,
    })
}

fn traits(recipe: &ClipFacts) -> Vec<String> {
    let mut found = vec![if recipe.hook_on { "Hook at the start" } else { "No hook at the start" }.to_string()];
    found.push(if recipe.music_on { "With music" } else { "No music" }.to_string());
    if let Some(kind) = recipe.kind.as_deref().filter(|kind| !kind.trim().is_empty()) {
        found.push(capitalised(kind));
    }
    if recipe.seconds > 0.0 {
        found.push(format!("{:.0} s long", recipe.seconds));
    }
    if !recipe.caption_look.trim().is_empty() {
        found.push(format!("{} captions", look_name(&recipe.caption_look)));
    }
    found
}

/// Works out the lessons. `now` is in seconds since 1970; `utc_offset(at)` is the clock's offset from UTC at that time, for the hour and the day.
pub fn lessons(inputs: &[Input], now: i64, utc_offset: &dyn Fn(i64) -> i64) -> Lessons {
    let (rows, waiting) = rows(inputs, now);
    let best = rows.iter().max_by_key(|row| (row.views, row.posted_at)).map(|row| BestReel {
        post_id: row.post.id.clone(),
        title: row.recipe.as_ref().map(|recipe| recipe.title.clone()).filter(|title| !title.trim().is_empty()).unwrap_or_else(|| row.post.title.clone()),
        caption: row.post.caption.clone(),
        username: row.post.username.clone(),
        permalink: row.post.permalink.clone(),
        posted_at: row.posted_at,
        views: row.views,
        from_first_reading: row.from_first_reading,
        traits: row.recipe.as_ref().map(traits).unwrap_or_default(),
    });
    let mut done = Lessons { status: Status::NotEnough, counted: rows.len(), needed: MIN_POSTS, waiting, from_first_reading: rows.iter().filter(|row| row.from_first_reading).count(), lessons: Vec::new(), best };
    if rows.len() < MIN_POSTS {
        return done;
    }
    let mut found: Vec<Lesson> = Vec::new();
    for factor in factors(utc_offset) {
        // The views come first; when they show nothing, the share rate or the watch time can still.
        let by_views = contest(&rows, &factor, Metric::Views).filter(|found| found.ratio() >= MIN_RATIO);
        let chosen = match by_views {
            Some(views) => Some((Metric::Views, views)),
            None => [Metric::ShareRate, Metric::WatchTime].into_iter().find_map(|metric| contest(&rows, &factor, metric).filter(|found| found.ratio() >= MIN_RATIO).map(|found| (metric, found))),
        };
        let Some((metric, contested)) = chosen else { continue };
        let notes = if metric == Metric::Views { [Metric::ShareRate, Metric::WatchTime].into_iter().filter_map(|other| also(&rows, &factor, &contested, other)).collect() } else { Vec::new() };
        found.push(Lesson {
            factor: factor.name.to_string(),
            metric: metric.name().to_string(),
            text: sentence(&factor, metric, &contested),
            also: notes,
            ratio: contested.ratio(),
            better_posts: contested.better_posts,
            other_posts: contested.other_posts,
        });
    }
    found.sort_by(|a, b| b.ratio.total_cmp(&a.ratio).then_with(|| a.factor.cmp(&b.factor)));
    found.truncate(MOST_LESSONS);
    done.status = if found.is_empty() { Status::NothingStandsOut } else { Status::Ready };
    done.lessons = found;
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::Numbers;
    use crate::queue::Progress;

    const HOUR: i64 = 3600;
    const DAY: i64 = 24 * HOUR;
    /// A Monday, 09:00 UTC (2024-01-01 was a Monday).
    const MONDAY_9: i64 = 1_704_099_600;

    fn post(n: usize, account: &str, posted_at: i64) -> Post {
        Post {
            id: format!("post-{n}"),
            video_key: format!("yt-{n}"),
            clip_id: format!("clip-{n}"),
            title: format!("Title {n}"),
            account: account.into(),
            username: account.into(),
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
            permalink: Some(format!("https://instagram.com/reel/{n}")),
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

    fn reading(taken_at: i64, views: u64, shares: u64, watch_ms: u64) -> Snapshot {
        Snapshot { taken_at, numbers: Numbers { views: Some(views), shares: Some(shares), avg_watch_ms: Some(watch_ms), ..Numbers::default() } }
    }

    fn stats(post: &Post, views: u64) -> PostStats {
        let at = post.posted_at.unwrap();
        PostStats { post_id: post.id.clone(), snapshots: vec![reading(at + COMPARE_AT, views, views / 100, 8000)], ..PostStats::default() }
    }

    fn facts(hook: bool, music: bool, seconds: f64) -> ClipFacts {
        ClipFacts { title: "A title".into(), seconds, music_on: music, hook_on: hook, kind: Some("podcast".into()), caption_look: "podcast_punch".into(), ..ClipFacts::default() }
    }

    fn no_offset(_: i64) -> i64 {
        0
    }

    /// Builds posts (all the same hour and account unless changed after) with their views and recipes.
    struct Set {
        posts: Vec<Post>,
        stats: Vec<PostStats>,
        recipes: Vec<Option<ClipFacts>>,
    }

    impl Set {
        fn new() -> Self {
            Set { posts: Vec::new(), stats: Vec::new(), recipes: Vec::new() }
        }

        fn add(&mut self, views: u64, recipe: Option<ClipFacts>) -> &mut Post {
            let n = self.posts.len() + 1;
            let post = post(n, "podcastpage", MONDAY_9 + n as i64 * 60);
            self.stats.push(stats(&post, views));
            self.posts.push(post);
            self.recipes.push(recipe);
            self.posts.last_mut().unwrap()
        }

        fn run(&self, now: i64) -> Lessons {
            let inputs: Vec<Input> = self.posts.iter().zip(&self.stats).zip(&self.recipes).map(|((post, stats), recipe)| Input { post, stats: Some(stats), recipe: recipe.clone() }).collect();
            lessons(&inputs, now, &no_offset)
        }
    }

    const LATER: i64 = MONDAY_9 + 10 * DAY;

    #[test]
    fn the_reading_used_is_the_one_nearest_to_two_days() {
        let at = 1_000_000;
        let snaps = vec![reading(at + HOUR, 10, 0, 0), reading(at + 40 * HOUR, 90, 0, 0), reading(at + 50 * HOUR, 100, 0, 0), reading(at + 5 * DAY, 900, 0, 0)];
        assert_eq!(fair_reading(at, &snaps).unwrap().numbers.views, Some(100), "50 h is nearer to 48 h than 40 h");
        let early = vec![reading(at + HOUR, 10, 0, 0), reading(at + 20 * HOUR, 50, 0, 0)];
        assert!(fair_reading(at, &early).is_none(), "a reading more than a day from 48 h is no use");
        let late = vec![reading(at + 10 * DAY, 5000, 0, 0)];
        assert!(fair_reading(at, &late).is_none());
        let edge = vec![reading(at + 72 * HOUR, 7, 0, 0)];
        assert_eq!(fair_reading(at, &edge).unwrap().numbers.views, Some(7), "exactly a day away is still fair");
        let empty = vec![Snapshot { taken_at: at + COMPARE_AT, numbers: Numbers::default() }];
        assert!(fair_reading(at, &empty).is_none(), "a reading with no views is not one");
    }

    #[test]
    fn medians_are_the_middle_value() {
        assert_eq!(median(&[]), None);
        assert_eq!(median(&[5.0]), Some(5.0));
        assert_eq!(median(&[9.0, 1.0, 4.0]), Some(4.0));
        assert_eq!(median(&[1.0, 2.0, 10.0, 100.0]), Some(6.0));
        // One reel that went huge does not move it.
        assert_eq!(median(&[10.0, 11.0, 12.0, 13.0, 1_000_000.0]), Some(12.0));
    }

    #[test]
    fn the_buckets_of_length_and_hour_and_the_weekend() {
        assert_eq!(length_bucket(29.9), "under 30 s");
        assert_eq!(length_bucket(30.0), "30 to 45 s");
        assert_eq!(length_bucket(44.9), "30 to 45 s");
        assert_eq!(length_bucket(45.0), "45 to 60 s");
        assert_eq!(length_bucket(60.0), "45 to 60 s");
        assert_eq!(length_bucket(60.1), "over 60 s");
        assert_eq!([4, 5, 11, 12, 16, 17, 21, 22, 0].map(hour_bucket), ["night", "morning", "morning", "afternoon", "afternoon", "evening", "evening", "night", "night"]);
        assert_eq!(local_parts(MONDAY_9, 0), (9, false));
        assert_eq!(local_parts(MONDAY_9 + 5 * DAY, 0), (9, true), "Saturday");
        assert_eq!(local_parts(MONDAY_9 + 6 * DAY, 0), (9, true), "Sunday");
        assert_eq!(local_parts(MONDAY_9 + 7 * DAY, 0), (9, false));
        // 23:00 UTC on Sunday is already Monday 04:00 in UTC+5 and 12:00 in UTC-11 on Sunday.
        let sunday_23 = MONDAY_9 + 6 * DAY + 14 * HOUR;
        assert_eq!(local_parts(sunday_23, 0), (23, true));
        assert_eq!(local_parts(sunday_23, 5 * HOUR), (4, false));
        assert_eq!(local_parts(sunday_23, -11 * HOUR), (12, true));
    }

    #[test]
    fn a_post_younger_than_two_days_is_left_out_and_counted_as_waiting() {
        let mut set = Set::new();
        for _ in 0..3 {
            set.add(1000, Some(facts(true, false, 40.0)));
        }
        set.add(5000, Some(facts(true, false, 40.0)));
        let day_one = set.posts[3].posted_at.unwrap() + DAY;
        let done = set.run(day_one);
        assert_eq!((done.counted, done.waiting), (0, 4), "none of them is two days old yet");
        let after = set.posts[3].posted_at.unwrap() + COMPARE_AT - 1;
        assert_eq!(set.run(after).waiting, 1, "the newest is a second short of its two days");
        assert_eq!(set.run(after + 1).waiting, 0);
        assert_eq!(set.run(after + 1).counted, 4);
    }

    #[test]
    fn not_enough_posts_gives_a_count_and_no_lessons() {
        let mut set = Set::new();
        for _ in 0..5 {
            set.add(1000, Some(facts(true, false, 40.0)));
        }
        let done = set.run(LATER);
        assert_eq!(done.status, Status::NotEnough);
        assert_eq!((done.counted, done.needed), (5, MIN_POSTS));
        assert!(done.lessons.is_empty());
        assert_eq!(done.best.as_ref().map(|best| best.views), Some(1000), "the best reel is shown even before lessons");
    }

    #[test]
    fn a_hook_lesson_needs_three_in_each_group_and_a_difference_of_1_3_times() {
        let mut set = Set::new();
        for views in [2300, 2400, 2200] {
            set.add(views, Some(facts(true, false, 40.0)));
        }
        for views in [1000, 1100, 900] {
            set.add(views, Some(facts(false, false, 40.0)));
        }
        let done = set.run(LATER);
        assert_eq!(done.status, Status::Ready);
        let hook = done.lessons.iter().find(|lesson| lesson.factor == "hook").expect("a hook lesson");
        assert_eq!(hook.text, "Clips with a hook at the start got 2.3\u{d7} more views (3 vs 3 posts)");
        assert_eq!((hook.better_posts, hook.other_posts, hook.metric.as_str()), (3, 3, "views"));
        // Nothing else varies, so it is the only lesson.
        assert_eq!(done.lessons.len(), 1, "{:?}", done.lessons);

        // Two in the smaller group: no lesson.
        let mut small = Set::new();
        for views in [2300, 2400, 2200] {
            small.add(views, Some(facts(true, false, 40.0)));
        }
        for views in [1000, 1100] {
            small.add(views, Some(facts(false, false, 40.0)));
        }
        small.add(1000, None);
        let done = small.run(LATER);
        assert_eq!(done.status, Status::NothingStandsOut);
        assert!(done.lessons.is_empty());

        // 1.25 times is under the bar, 1.3 times is on it.
        let mut close = Set::new();
        for _ in 0..3 {
            close.add(1250, Some(facts(true, false, 40.0)));
            close.add(1000, Some(facts(false, false, 40.0)));
        }
        assert!(close.run(LATER).lessons.is_empty());
        let mut on_it = Set::new();
        for _ in 0..3 {
            on_it.add(1300, Some(facts(true, false, 40.0)));
            on_it.add(1000, Some(facts(false, false, 40.0)));
        }
        assert_eq!(on_it.run(LATER).lessons.len(), 1);
    }

    #[test]
    fn the_median_decides_not_one_big_reel() {
        let mut set = Set::new();
        // The hook group has one reel that went huge but three ordinary ones; the no-hook group is steady.
        for views in [900, 950, 1000, 500_000] {
            set.add(views, Some(facts(true, false, 40.0)));
        }
        for views in [1000, 1000, 1000] {
            set.add(views, Some(facts(false, false, 40.0)));
        }
        // Medians are 975 and 1000: no lesson, although the mean of the hook group is huge.
        assert!(set.run(LATER).lessons.iter().all(|lesson| lesson.factor != "hook"));
    }

    #[test]
    fn a_post_with_no_recipe_still_counts_for_the_factors_that_do_not_need_one() {
        let mut set = Set::new();
        for views in [3000, 3100, 3200] {
            set.add(views, None);
            set.posts.last_mut().unwrap().username = "gamingpage".into();
        }
        for views in [1000, 1000, 1100] {
            set.add(views, None);
            set.posts.last_mut().unwrap().username = "podcastpage".into();
        }
        let done = set.run(LATER);
        assert_eq!(done.counted, 6);
        let kinds: Vec<&str> = done.lessons.iter().map(|lesson| lesson.factor.as_str()).collect();
        assert_eq!(kinds, ["account"], "only the account is known without a recipe");
        assert!(done.lessons[0].text.starts_with("Reels on @gamingpage got 3.1\u{d7} more views than reels on @podcastpage"), "{}", done.lessons[0].text);
        assert!(done.best.unwrap().traits.is_empty(), "no recipe, no traits");
    }

    #[test]
    fn length_buckets_compare_the_best_against_the_worst_group_with_enough_posts() {
        let mut set = Set::new();
        for views in [4000, 4200, 3900] {
            set.add(views, Some(facts(false, false, 50.0)));
        }
        for views in [1000, 1200, 900] {
            set.add(views, Some(facts(false, false, 20.0)));
        }
        // Two clips of another length: too few to take part, however good.
        for views in [90_000, 80_000] {
            set.add(views, Some(facts(false, false, 70.0)));
        }
        let done = set.run(LATER);
        let length = done.lessons.iter().find(|lesson| lesson.factor == "length").unwrap();
        assert_eq!(length.text, "Clips 45 to 60 s long got 4.0\u{d7} more views than clips under 30 s long (3 vs 3 posts)");
    }

    #[test]
    fn hour_weekday_and_the_clock_offset() {
        let mut set = Set::new();
        // Three posted at 09:00 UTC on a Monday (the "morning") and three at 20:00 (the "evening").
        for (n, views) in [(0, 500), (1, 520), (2, 480)] {
            let post = set.add(views, None);
            post.posted_at = Some(MONDAY_9 + n * 60);
        }
        for (n, views) in [(0, 1500), (1, 1520), (2, 1480)] {
            let post = set.add(views, None);
            post.posted_at = Some(MONDAY_9 + 11 * HOUR + n * 60);
        }
        for (post, stat) in set.posts.iter().zip(set.stats.iter_mut()) {
            stat.snapshots[0].taken_at = post.posted_at.unwrap() + COMPARE_AT;
        }
        let inputs: Vec<Input> = set.posts.iter().zip(&set.stats).map(|(post, stats)| Input { post, stats: Some(stats), recipe: None }).collect();
        let found = lessons(&inputs, LATER, &no_offset);
        let hour = found.lessons.iter().find(|lesson| lesson.factor == "hour").unwrap();
        assert!(hour.text.starts_with("Reels posted in the evening got 3.0\u{d7} more views than reels posted in the morning"), "{}", hour.text);
        // On a clock 4 hours ahead the same posts fall at 13:00 and at 00:00 the next day: afternoon and night.
        let shifted = lessons(&inputs, LATER, &|_| 4 * HOUR);
        let hour = shifted.lessons.iter().find(|lesson| lesson.factor == "hour").unwrap();
        assert_eq!(hour.text, "Reels posted at night got 3.0\u{d7} more views than reels posted in the afternoon (3 vs 3 posts)");
        // All on a Monday: no weekend lesson.
        assert!(found.lessons.iter().all(|lesson| lesson.factor != "weekend"));
    }

    #[test]
    fn a_weekend_lesson_names_the_better_days() {
        let mut set = Set::new();
        for (n, views) in [(0, 900), (1, 1000), (2, 1100)] {
            let post = set.add(views, None);
            post.posted_at = Some(MONDAY_9 + n * 60);
        }
        for (n, views) in [(0, 2900), (1, 3000), (2, 3100)] {
            let post = set.add(views, None);
            post.posted_at = Some(MONDAY_9 + 5 * DAY + n * 60);
        }
        for (post, stat) in set.posts.iter().zip(set.stats.iter_mut()) {
            stat.snapshots[0].taken_at = post.posted_at.unwrap() + COMPARE_AT;
        }
        let found = set.run(LATER + 6 * DAY);
        let weekend = found.lessons.iter().find(|lesson| lesson.factor == "weekend").unwrap();
        assert_eq!(weekend.text, "Reels posted on weekends got 3.0\u{d7} more views (3 vs 3 posts)");
    }

    #[test]
    fn share_rate_and_watch_time_are_second_signals() {
        let mut set = Set::new();
        for views in [2000, 2100, 2200] {
            set.add(views, Some(facts(true, false, 40.0)));
        }
        for views in [1000, 1100, 1200] {
            set.add(views, Some(facts(false, false, 40.0)));
        }
        // The hook group shares more per view and is watched for longer.
        for (index, stat) in set.stats.iter_mut().enumerate() {
            let views = stat.snapshots[0].numbers.views.unwrap();
            let hook = index < 3;
            stat.snapshots[0].numbers.shares = Some(if hook { views / 25 } else { views / 100 });
            stat.snapshots[0].numbers.avg_watch_ms = Some(if hook { 12_000 } else { 7_000 });
        }
        let done = set.run(LATER);
        let hook = done.lessons.iter().find(|lesson| lesson.factor == "hook").unwrap();
        assert_eq!(hook.also, ["They were shared more per view, too.", "People watched them for longer, too."]);
    }

    #[test]
    fn a_factor_the_views_do_not_separate_can_still_show_by_share_rate() {
        let mut set = Set::new();
        for _ in 0..3 {
            set.add(1000, Some(facts(true, false, 40.0)));
        }
        for _ in 0..3 {
            set.add(1000, Some(facts(false, false, 40.0)));
        }
        for (index, stat) in set.stats.iter_mut().enumerate() {
            stat.snapshots[0].numbers.shares = Some(if index < 3 { 50 } else { 20 });
            stat.snapshots[0].numbers.avg_watch_ms = Some(8000);
        }
        let done = set.run(LATER);
        assert_eq!(done.lessons.len(), 1);
        assert_eq!(done.lessons[0].metric, "share_rate");
        assert_eq!(done.lessons[0].text, "Clips with a hook at the start were shared 2.5\u{d7} as often per view (3 vs 3 posts)");
    }

    #[test]
    fn lessons_are_ranked_by_strength_and_at_most_five() {
        let mut set = Set::new();
        // Hook (3x), music (2x) and length (1.5x) all differ; each combination has three posts so every group has enough.
        for hook in [true, false] {
            for music in [true, false] {
                for long in [true, false] {
                    for _ in 0..3 {
                        let mut views = 1000.0;
                        if hook {
                            views *= 3.0;
                        }
                        if music {
                            views *= 2.0;
                        }
                        if long {
                            views *= 1.5;
                        }
                        set.add(views as u64, Some(facts(hook, music, if long { 50.0 } else { 20.0 })));
                    }
                }
            }
        }
        let done = set.run(LATER);
        let order: Vec<&str> = done.lessons.iter().map(|lesson| lesson.factor.as_str()).collect();
        assert_eq!(order, ["hook", "music", "length"]);
        assert!(done.lessons.windows(2).all(|pair| pair[0].ratio >= pair[1].ratio));
        assert!(done.lessons.len() <= MOST_LESSONS);
    }

    #[test]
    fn the_best_reel_is_the_one_with_most_views_at_two_days() {
        let mut set = Set::new();
        set.add(1000, Some(facts(true, true, 38.0)));
        set.add(7000, Some(facts(true, false, 38.0)));
        set.add(3000, None);
        let done = set.run(LATER);
        let best = done.best.unwrap();
        assert_eq!((best.post_id.as_str(), best.views), ("post-2", 7000));
        assert_eq!(best.traits, ["Hook at the start", "No music", "Podcast", "38 s long", "Podcast punch captions"]);
        assert_eq!(best.title, "A title");
    }

    #[test]
    fn posts_that_are_not_posted_or_have_no_numbers_are_ignored() {
        let mut set = Set::new();
        set.add(1000, None);
        set.add(1000, None).state = State::Failed;
        set.add(1000, None).posted_at = None;
        set.stats[0].snapshots.clear();
        let done = set.run(LATER);
        assert_eq!((done.counted, done.waiting), (0, 0));
        assert!(done.best.is_none());
    }

    #[test]
    fn a_post_tracked_only_after_its_first_three_days_counts_by_its_first_reading() {
        let at = 1_000_000;
        // Stats began 10 days after posting: the first reading is the one used, and it is marked.
        let late = vec![reading(at + 10 * DAY, 5000, 0, 0), reading(at + 11 * DAY, 5400, 0, 0)];
        let (used, first) = fair_or_first_reading(at, &late).unwrap();
        assert_eq!((used.numbers.views, first), (Some(5000), true));
        // Exactly at the edge of the window (72 h) the fair reading still wins, unmarked.
        let edge = vec![reading(at + 72 * HOUR, 7, 0, 0), reading(at + 9 * DAY, 70, 0, 0)];
        assert_eq!(fair_or_first_reading(at, &edge).map(|(snap, first)| (snap.numbers.views, first)), Some((Some(7), false)));
        // A reel tracked from birth keeps the 48 h rule: a reading at 49 h beats a later one, unmarked.
        let born = vec![reading(at + HOUR, 10, 0, 0), reading(at + 49 * HOUR, 90, 0, 0), reading(at + 9 * DAY, 400, 0, 0)];
        assert_eq!(fair_or_first_reading(at, &born).map(|(snap, first)| (snap.numbers.views, first)), Some((Some(90), false)));
        // Tracked from birth but with a gap around 48 h (readings at 1 h and 20 h, then only after day 4): the first reading is NOT after the window, so left out.
        let gap = vec![reading(at + HOUR, 10, 0, 0), reading(at + 20 * HOUR, 50, 0, 0), reading(at + 4 * DAY, 300, 0, 0)];
        assert!(fair_or_first_reading(at, &gap).is_none());
        // A first reading with no views is not a reading.
        let empty = vec![Snapshot { taken_at: at + 10 * DAY, numbers: Numbers::default() }];
        assert!(fair_or_first_reading(at, &empty).is_none());
    }

    #[test]
    fn old_reels_with_only_late_readings_still_give_lessons_and_are_marked() {
        let mut set = Set::new();
        for views in [2300, 2400, 2200] {
            set.add(views, Some(facts(true, false, 40.0)));
        }
        for views in [1000, 1100, 900] {
            set.add(views, Some(facts(false, false, 40.0)));
        }
        // Stats only began after day 6 for all of them: one reading each, 6 days after posting.
        for (post, stat) in set.posts.iter().zip(set.stats.iter_mut()) {
            stat.snapshots[0].taken_at = post.posted_at.unwrap() + 6 * DAY;
        }
        let done = set.run(LATER);
        assert_eq!((done.counted, done.from_first_reading, done.status), (6, 6, Status::Ready));
        assert!(done.lessons.iter().any(|lesson| lesson.factor == "hook"));
        assert!(done.best.unwrap().from_first_reading);
        // One tracked from birth next to them is counted at two days and not marked.
        set.add(500, None);
        let done = set.run(LATER);
        assert_eq!((done.counted, done.from_first_reading), (7, 6));
    }
}
