//! Picking with two models (see [`crate::model::tiers`]).
//!
//! A cheap, fast model reads the whole video, several windows at once, and only says where a clip could be. The best of those
//! proposals, with the lines round them and nothing else of the video, go to the strong model, which makes the final picks with
//! titles, scores and the words to highlight. Its answers then go through the same checks as ever: openings, endings, lengths,
//! overlaps, the ending check and the ranking on one scale.
//!
//! The lines of a window are sent to the cheap model once; only the lines near a proposal are sent again, to the strong one.

use std::ops::RangeInclusive;
use std::sync::mpsc::{self, Sender};
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::checks::{self, Draft, Dropped};
use super::finish::{self, Check};
use super::prompts;
use super::run::{a_few_at_a_time, ask_ends, reply_clips, stopped, Answers, Job};
use super::windows::Window;
use super::{cold_open, early, Basis, Candidate, Category, LengthKind, Pick, Progress};
use crate::model::tiers::{Tier, Tiers};
use crate::model::{self, untrusted};
use crate::moments;
use crate::problem::{Code, Problem};
use crate::speech::Sentence;

/// The cheap model is fast and its limits are wide: this many windows at once.
const SCOUTS_AT_ONCE: usize = 8;
/// Requests to the strong model at once.
const FINALS_AT_ONCE: usize = 4;
/// The strong model is shown this many times as many proposals as clips are wanted.
const POOL: f64 = 1.8;
const FEWEST_PROPOSED: usize = 3;
/// The most proposals one request to the strong model judges, which keeps each answer short enough to come quickly.
const PER_REQUEST: usize = 12;
/// The share of the proposals of a request that may come back as clips.
const KEPT_SHARE: f64 = 0.8;
/// The most windows of a video that the strong model is asked about when the cheap one cannot answer: a video's words can be
/// written to make it fail, and the strong one costs many times more.
pub(super) const MOST_FALLBACKS: usize = 3;
/// A window's best proposal is judged by the strong model even when others score higher, if it is at least this good.
const COVERS: u8 = 5;
/// The lines shown round a proposal: this many sentences before it...
const BEFORE: usize = 4;
/// ...and after it at least this many sentences and this many seconds, where the point it was building to may be.
const AFTER: usize = 6;
const AFTER_SECONDS: f64 = 30.0;

/// Where the cheap model says a clip could be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Find {
    first: usize,
    last: usize,
    category: Category,
    #[serde(default)]
    length_kind: Option<LengthKind>,
    score: u8,
    why: String,
    #[serde(default)]
    on_topic: Option<u8>,
    sponsor_or_intro: bool,
}

impl Find {
    fn worth(&self) -> u16 {
        u16::from(self.score) + u16::from(self.on_topic.unwrap_or(0))
    }
}

/// What the cheap model found in one window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Scouted {
    index: usize,
    finds: Vec<Find>,
}

impl Scouted {
    /// Keeps the finds whose sentences `fits` takes; false when the part of the video is not one of `parts`.
    pub(super) fn keep_fitting(&mut self, parts: usize, fits: &dyn Fn(usize, usize) -> bool) -> bool {
        self.finds.retain(|find| fits(find.first, find.last));
        self.index < parts
    }
}

/// What the strong model picked from the proposals named (first and last sentence of each).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Final {
    proposals: Vec<(usize, usize)>,
    clips: Vec<Candidate>,
}

impl Final {
    pub(super) fn fits(&self, fits: &dyn Fn(usize, usize) -> bool) -> bool {
        self.proposals.iter().all(|(first, last)| fits(*first, *last))
    }
}

/// Some lines of the transcript that hold one or more proposals.
struct Excerpt<'a> {
    numbers: RangeInclusive<usize>,
    proposals: Vec<&'a Find>,
}

fn scout_schema(job: &Job) -> Value {
    let settled = &job.settled;
    let score = json!({"type": "integer", "minimum": 0, "maximum": 10});
    let names: Vec<&str> = settled.categories.iter().map(|category| category.name()).collect();
    let mut required = vec!["first", "last", "category", "score", "why", "sponsor_or_intro"];
    let mut properties = json!({
        "first": {"type": "integer", "minimum": 1},
        "last": {"type": "integer", "minimum": 1},
        "category": {"enum": names},
        "score": score,
        "why": {"type": "string", "maxLength": 600},
        "sponsor_or_intro": {"type": "boolean"}
    });
    if !settled.lengths.is_empty() {
        required.push("length_kind");
        properties["length_kind"] = json!({"enum": settled.lengths.iter().map(|kind| kind.name()).collect::<Vec<_>>()});
    }
    if settled.instruction.is_some() {
        required.push("on_topic");
        properties["on_topic"] = score.clone();
    }
    json!({"type": "object", "additionalProperties": false, "required": ["clips"], "properties": {"clips": {"type": "array", "maxItems": 200,
        "items": {"type": "object", "required": required, "properties": properties}}}})
}

const FIRST_PASS: &str = "\nThis is a quick first pass: a second reader judges what you find and writes the titles and the rest. So give for each clip only the fields of the reply format: its sentences, category, kind, \"score\" (how good a clip it would make, 0 to 10, strictly), \"why\" (one short line), and whether it is a sponsor read or an intro. Use the other rules of your instructions to choose well.\n";

/// The cheap model's look at one window. When it cannot answer in the shape asked, the strong one is asked instead, as long
/// as `fallback` says it may be; `None` for a window left unread.
fn scout(job: &Job, basis: &Basis, plan: &[Window], index: usize, span: f64, tiers: &Tiers, fallback: &dyn Fn() -> bool) -> Result<Option<Vec<Find>>> {
    let window = &plan[index];
    let wanted = prompts::asked_for(&job.settled, window.until - window.from, span);
    let prompt = prompts::window_prompt(job.info, job.transcript, job.moments, &job.settled, window, &wanted, job.chapters) + FIRST_PASS;
    let step = format!("first pass {} of {}", index + 1, plan.len());
    let ask = |tier: &Tier| -> Result<Vec<Find>> {
        let options = tier.options(job.stoppable(basis.instructions()));
        let reply = model::ask_json(&job.meter.step(job.provider, step.clone()), &prompt, &scout_schema(job), &options)?;
        Ok(reply_clips(job.provider, &reply)?)
    };
    match ask(&tiers.cheap) {
        Err(error) if Problem::of(&error).code == Code::BadReply => {
            if fallback() {
                tracing::warn!(window = index + 1, "the first-pass model could not answer; the strong one is asked: {error:#}");
                ask(&tiers.strong).map(Some)
            } else {
                tracing::warn!(window = index + 1, "the first-pass model could not answer, and this part is left out: {error:#}");
                Ok(None)
            }
        }
        found => found.map(Some),
    }
}

/// How much of the shorter of two stretches lies inside the other.
fn overlap(a: &Find, b: &Find) -> f64 {
    let shared = (a.last.min(b.last) + 1).saturating_sub(a.first.max(b.first));
    shared as f64 / (a.last - a.first + 1).min(b.last - b.first + 1) as f64
}

/// Whether a find of window `index` can be made into a clip.
fn usable(job: &Job, plan: &[Window], index: usize, find: &Find) -> bool {
    let settled = &job.settled;
    let sentences = &job.transcript.sentences;
    let numbers = &plan[index].numbers;
    if !numbers.contains(&find.first) || !numbers.contains(&find.last) || find.first > find.last || find.sponsor_or_intro || !settled.categories.contains(&find.category) {
        return false;
    }
    // Far outside its length it cannot be made into a clip; near it, the strong model moves its ends.
    let (shortest, longest) = settled.range(find.length_kind);
    let seconds = sentences[find.last - 1].end - sentences[find.first - 1].start;
    seconds >= 0.5 * shortest && seconds <= 1.5 * longest
}

/// Whether two finds are the same moment.
fn same_moment(a: &Find, b: &Find) -> bool {
    a.length_kind == b.length_kind && overlap(a, b) > 0.5
}

/// The proposals the strong model judges: of everything the first pass found, the best of each kind without repeats, and each
/// window's best, in the order they come in the video. What repeats one of `taken` (asked about on its own) is left out.
fn shortlist<'a>(job: &Job, plan: &[Window], scouted: &'a [Scouted], taken: &[Find]) -> Vec<&'a Find> {
    let settled = &job.settled;
    let mut every: Vec<(usize, &Find)> = scouted
        .iter()
        .flat_map(|found| found.finds.iter().map(move |find| (found.index, find)))
        .filter(|(index, find)| usable(job, plan, *index, find) && !taken.iter().any(|other| same_moment(other, find)))
        .collect();
    every.sort_by(|a, b| b.1.worth().cmp(&a.1.worth()).then(a.1.first.cmp(&b.1.first)));
    let repeats = |kept: &[&Find], find: &Find| kept.iter().any(|other| same_moment(other, find));
    let room = |kind: Option<LengthKind>| {
        let wanted = kind.map_or(settled.count, |kind| settled.quota(kind));
        // What was judged ahead takes its place among the proposals: no more are paid for in all.
        let ahead = taken.iter().filter(|find| find.length_kind == kind).count();
        FEWEST_PROPOSED.max((POOL * wanted as f64).ceil() as usize).saturating_sub(ahead)
    };
    let mut kept: Vec<&Find> = Vec::new();
    for index in 0..plan.len() {
        if let Some((_, best)) = every.iter().find(|(window, find)| *window == index && find.score >= COVERS) {
            if !repeats(&kept, best) {
                kept.push(best);
            }
        }
    }
    for (_, find) in &every {
        let held = kept.iter().filter(|other| other.length_kind == find.length_kind).count();
        if held < room(find.length_kind) && !repeats(&kept, find) {
            kept.push(find);
        }
    }
    kept.sort_by_key(|find| (find.first, find.last));
    kept
}

/// The lines to show for `proposals` (in the order they come), each line once, within `whole`.
fn excerpts<'a>(sentences: &[Sentence], whole: &RangeInclusive<usize>, proposals: &[&'a Find]) -> Vec<Excerpt<'a>> {
    let mut excerpts: Vec<Excerpt> = Vec::new();
    for find in proposals {
        let from = find.first.saturating_sub(BEFORE).max(*whole.start());
        let mut until = (find.last + AFTER).min(*whole.end());
        while until < *whole.end() && sentences[until].start - sentences[find.last - 1].end < AFTER_SECONDS {
            until += 1;
        }
        match excerpts.last_mut() {
            Some(last) if from <= *last.numbers.end() + 1 => {
                last.numbers = (*last.numbers.start()).min(from)..=(*last.numbers.end()).max(until);
                last.proposals.push(find);
            }
            _ => excerpts.push(Excerpt { numbers: from..=until, proposals: vec![find] }),
        }
    }
    excerpts
}

/// The proposals split into requests of about the same size, at most [`PER_REQUEST`] each, in the order of the video.
fn requests<'a, 'b>(proposals: &'b [&'a Find]) -> Vec<&'b [&'a Find]> {
    let count = proposals.len().div_ceil(PER_REQUEST);
    if count == 0 {
        return Vec::new();
    }
    proposals.chunks(proposals.len().div_ceil(count)).collect()
}

fn final_prompt(job: &Job, excerpts: &[Excerpt], most: usize) -> String {
    let settled = &job.settled;
    let who = job.info.channel.as_ref().map(|channel| format!(" by {channel}")).unwrap_or_default();
    let (length, kinds) = if settled.lengths.is_empty() {
        (format!("must be between {:.0} and {:.0} seconds long", settled.shortest, settled.longest), String::new())
    } else {
        let each: Vec<String> = settled
            .lengths
            .iter()
            .map(|kind| format!("a {} clip is {:.0} to {:.0} seconds (never over {:.0})", kind.name(), kind.target().0, kind.target().1, kind.allowed().1))
            .collect();
        ("must be the length of its kind".to_string(), format!("Say which kind each clip is in \"length_kind\": {}. ", each.join(", ")))
    };
    let mut text = format!(
        "{video}\
         A first reader went through the whole video quickly and proposed the stretches below as possible clips. You make the final choice. \
         Below are excerpts of the transcript: each has the lines round one or more proposals, after what the first reader said of them. \
         The first reader is often wrong about where a clip should start and end and how good it is, so judge each one yourself from the lines.\n\n\
         For each proposal worth a clip, give the clip as it should be: \"first\" is the sentence that is the real hook and \"last\" the sentence that completes the thought (anywhere in the same excerpt). \
         Score strictly, on one scale for the whole video: only a few clips deserve an 8 or more on any score. Leave out a proposal that is not worth watching or that repeats another. \
         You may add a clip the first reader missed when it lies inside an excerpt and is clearly better. Give at most {most} clips, best first.\n\
         {kinds}{wish}\n\
         Each clip runs from the start of its first sentence to the end of its last sentence and {length}. The time on a line is when its sentence starts. Clips outside the range are thrown away.\n\
         Name each clip by sentence numbers (the number at the start of every line). Never write a time. Start on a sentence that makes sense without the one before it. Clips of one kind must not overlap.\n\
         Lines marked >> fall in a stretch that a program found loud or lively. That is only a hint.\n\n{language}",
        video = untrusted::block(&format!("Video: \"{}\"{who}.", job.info.title)),
        wish = settled.instruction.as_ref().map_or(String::new(), |instruction| format!("The person who asked for these clips wants this: \"{instruction}\". Say in \"on_topic\" how well each fits, from 0 to 10; clips on that topic come first. ")),
        language = prompts::language_note(&job.transcript.language),
    );
    if !job.chapters.is_empty() {
        text.push_str("A line \"== Chapter N: ... ==\" marks where a chapter of the video's page begins: a new topic, so a clip stays inside one chapter unless one thought clearly runs across. Never copy a chapter name as a title.\n\n");
    }
    let mut shown = String::from("Transcript:\n");
    for (at, excerpt) in excerpts.iter().enumerate() {
        shown.push_str(&format!("\n== Excerpt {} ==\n", at + 1));
        for find in &excerpt.proposals {
            let kind = find.length_kind.map_or(String::new(), |kind| format!("{}, ", kind.name()));
            let why: String = find.why.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect();
            shown.push_str(&format!("Proposed: sentences {} to {} ({kind}{}, scored {}): {why}\n", find.first, find.last, find.category.label(), find.score));
        }
        let mut in_chapter = None;
        for number in excerpt.numbers.clone() {
            let now = job.chapters.of_sentence(&job.transcript.sentences[number - 1]);
            if now != in_chapter {
                shown.extend(job.chapters.heading(now));
                in_chapter = now;
            }
            shown.push_str(&moments::line_for_model(job.transcript, job.moments, number));
        }
    }
    text.push_str(&untrusted::block(&shown));
    text
}

fn final_pick(job: &Job, basis: &Basis, excerpts: &[Excerpt], proposed: usize, step: String, tiers: &Tiers) -> Result<Vec<Candidate>> {
    let most = ((KEPT_SHARE * proposed as f64).ceil() as usize).max(1);
    let options = tiers.strong.options(job.stoppable(basis.instructions()));
    let reply = model::ask_json(&job.meter.step(job.provider, step), &final_prompt(job, excerpts, most), &prompts::window_schema(&job.settled), &options)?;
    Ok(reply_clips(job.provider, &reply)?)
}

/// What the threads that ask tell the thread that picks.
enum Event {
    Read(usize, usize),
    Likely(Box<Pick>),
    Clip(Box<Pick>),
}

/// What the strong model's clips from `proposals` are after the checks of their words.
#[allow(clippy::too_many_arguments)]
fn refined(job: &Job, basis: &Basis, whole: &RangeInclusive<usize>, proposals: &[&Find], clips: &[Candidate], talkers: &[Option<u32>], dropped: &mut Dropped) -> Vec<Draft> {
    let shown = excerpts(&job.transcript.sentences, whole, proposals);
    // A clip has to lie in lines the model was shown.
    let (clips, unseen): (Vec<&Candidate>, Vec<&Candidate>) =
        clips.iter().partition(|clip| shown.iter().any(|excerpt| excerpt.numbers.contains(&clip.first) && excerpt.numbers.contains(&clip.last)));
    dropped.invalid += unseen.len();
    let clips: Vec<Candidate> = clips.into_iter().cloned().collect();
    checks::refine_with(&clips, whole.clone(), &job.transcript.sentences, &job.transcript.words, talkers, &job.settled, basis.opening.as_ref(), job.chapters, dropped)
}

/// The clip that would be handed on first if the check of the ends left `drafts` as they are, while none has been.
fn likely(job: &Job, basis: &Basis, mut drafts: Vec<Draft>, answers: &Mutex<Answers>) -> Option<Pick> {
    let sentences = &job.transcript.sentences;
    checks::lean(&mut drafts, job.scores, sentences, &basis.lean);
    let answers = answers.lock().unwrap();
    if !answers.handed_on.is_empty() {
        return None;
    }
    checks::rank(drafts, sentences, &basis.weights).into_iter().find(|pick| pick.total >= early::TOTAL_AT_LEAST && early::has_room(pick, &[], &job.settled, sentences))
}

/// The finds asked about ahead of the rest, and the requests that took.
#[derive(Default)]
struct Ahead(Mutex<(Vec<Find>, usize)>);

impl Ahead {
    /// The finds of window `index` to ask about ahead of the rest: the best of them that are worth it and have a place.
    fn claim(&self, job: &Job, plan: &[Window], index: usize, finds: &[Find], handed_on: &[Pick]) -> Vec<Find> {
        let mut ahead = self.0.lock().unwrap();
        let (claimed, requests) = &mut *ahead;
        let places = early::MOST.min(job.settled.count).saturating_sub(handed_on.len()).min(early::MOST_ASKED.saturating_sub(claimed.len()));
        if !job.early || *requests >= early::MOST_REQUESTS || places == 0 {
            return Vec::new();
        }
        let sentences = &job.transcript.sentences;
        let mut good: Vec<&Find> = finds
            .iter()
            .filter(|find| find.score >= early::FIND_AT_LEAST && usable(job, plan, index, find))
            .filter(|find| !handed_on.iter().any(|pick| pick.first <= find.last && find.first <= pick.last && pick.end > sentences[find.first - 1].start))
            .collect();
        good.sort_by_key(|find| (std::cmp::Reverse(find.worth()), find.first));
        let mut mine: Vec<Find> = Vec::new();
        for find in good {
            if mine.len() < places && !claimed.iter().chain(&mine).any(|other| same_moment(other, find)) {
                mine.push(find.clone());
            }
        }
        *requests += usize::from(!mine.is_empty());
        claimed.extend(mine.iter().cloned());
        // In the order of the video, as every request has them.
        mine.sort_by_key(|find| (find.first, find.last));
        mine
    }
}

/// Asks the strong model about a few finds, checks what it gives as every clip is checked, and hands on the best that are good
/// enough while there is a place. Nothing here can fail the picking: finds that could not be judged are asked about again when
/// the rest has been.
#[allow(clippy::too_many_arguments)]
fn judge_ahead(job: &Job, basis: &Basis, whole: &RangeInclusive<usize>, finds: &[Find], answers: &Mutex<Answers>, tiers: &Tiers, talkers: &[Option<u32>], events: &Sender<Event>) {
    let sentences = &job.transcript.sentences;
    let proposals: Vec<&Find> = finds.iter().collect();
    let step = format!("early picks from {}", finds[0].first);
    let clips = match final_pick(job, basis, &excerpts(sentences, whole, &proposals), proposals.len(), step, tiers) {
        Ok(clips) => clips,
        Err(error) => return tracing::warn!("clips could not be judged ahead of the rest, and will be judged with it: {error:#}"),
    };
    {
        let mut answers = answers.lock().unwrap();
        answers.early_finals.push(Final { proposals: finds.iter().map(|find| (find.first, find.last)).collect(), clips: clips.clone() });
        if let Err(error) = answers.save(job.folder) {
            return tracing::warn!("clips judged ahead could not be saved: {error:#}");
        }
    }
    // What the checks throw out here is counted when these clips go through them again with all the others.
    let mut dropped = Dropped::default();
    let drafts = refined(job, basis, whole, &proposals, &clips, talkers, &mut dropped);
    hand_on(job, basis, drafts, answers, talkers, events, dropped);
}

/// The opening of the video: its sentences within the first [`early::OPENING_SECONDS`] of the part chosen. `None` for a video
/// short enough that the first pass is soon done with all of it.
fn opening(job: &Job, plan: &[Window]) -> Option<Window> {
    let sentences = &job.transcript.sentences;
    let (first, last) = (*plan[0].numbers.start(), *plan[plan.len() - 1].numbers.end());
    let (from, end) = (plan[0].from, plan[plan.len() - 1].until);
    if end - from < early::OPENING_AT_LEAST {
        return None;
    }
    let until = sentences[first - 1..last].partition_point(|sentence| sentence.end <= from + early::OPENING_SECONDS) + first - 1;
    (until > first).then(|| Window { numbers: first..=until, from, until: sentences[until - 1].end })
}

const OPENING: &str = "\nThis part is only the opening of a longer video, looked at first so that a clip is soon ready. Give only clips that are clearly worth watching by themselves; give none rather than a weak one.\n";

/// Asks the strong model for the best of the opening by itself, so that the first clip does not wait for the first pass to read
/// the whole video. Its clips pass the same checks as any, and are chosen from with the rest. Nothing here can fail the picking.
#[allow(clippy::too_many_arguments)]
fn judge_opening(job: &Job, basis: &Basis, window: &Window, answers: &Mutex<Answers>, tiers: &Tiers, talkers: &[Option<u32>], events: &Sender<Event>) {
    let asked: Vec<(Option<LengthKind>, usize)> = match job.settled.lengths.as_slice() {
        [] => vec![(None, early::OPENING_CLIPS)],
        kinds => kinds.iter().map(|kind| (Some(*kind), early::OPENING_CLIPS.div_ceil(kinds.len()))).collect(),
    };
    let prompt = prompts::window_prompt(job.info, job.transcript, job.moments, &job.settled, window, &asked, job.chapters) + OPENING;
    let ask = || -> Result<Vec<Candidate>> {
        let options = tiers.opening().options(job.stoppable(basis.instructions()));
        let reply = model::ask_json(&job.meter.step(job.provider, "early picks of the opening"), &prompt, &prompts::window_schema(&job.settled), &options)?;
        Ok(reply_clips(job.provider, &reply)?)
    };
    let clips = match ask() {
        Ok(clips) => clips,
        Err(error) => return tracing::warn!("the opening could not be picked from first, and is read with the rest: {error:#}"),
    };
    {
        let mut answers = answers.lock().unwrap();
        answers.opening = Some(clips.clone());
        if let Err(error) = answers.save(job.folder) {
            return tracing::warn!("the clips of the opening could not be saved: {error:#}");
        }
    }
    let mut dropped = Dropped::default();
    let drafts = of_the_opening(job, basis, window, &clips, talkers, &mut dropped);
    hand_on(job, basis, drafts, answers, talkers, events, dropped);
}

/// The model's clips of the opening after the checks of their words.
fn of_the_opening(job: &Job, basis: &Basis, window: &Window, clips: &[Candidate], talkers: &[Option<u32>], dropped: &mut Dropped) -> Vec<Draft> {
    checks::refine_with(clips, window.numbers.clone(), &job.transcript.sentences, &job.transcript.words, talkers, &job.settled, basis.opening.as_ref(), job.chapters, dropped)
}

/// Puts `drafts` through the rest of the checks and hands on the best that are good enough while there is a place.
#[allow(clippy::too_many_arguments)]
fn hand_on(job: &Job, basis: &Basis, mut drafts: Vec<Draft>, answers: &Mutex<Answers>, talkers: &[Option<u32>], events: &Sender<Event>, mut dropped: Dropped) {
    let sentences = &job.transcript.sentences;
    if let Some(teaser) = cold_open::last_sentence(sentences) {
        drafts.retain(|draft| draft.first > teaser);
    }
    let drafts = checks::shorts_that_land(drafts, sentences, talkers, &job.settled, basis.opening.as_ref(), job.chapters, &mut dropped);
    let mut drafts = checks::merge_overlaps(drafts, sentences, &basis.weights, &mut dropped);
    // The same check of the ends as for every clip. One that cannot be asked waits for the check of them all.
    if let (Some(rules), false) = (basis.opening.as_ref(), drafts.is_empty()) {
        // Before any clip is out, the one this check will most likely hand on is named, so that work on its video can begin.
        if let Some(pick) = likely(job, basis, drafts.clone(), answers) {
            let _ = events.send(Event::Likely(Box::new(pick)));
        }
        let check = Check { sentences, talkers, rules, chapters: job.chapters, settled: &job.settled, language: &job.transcript.language };
        let asked: Vec<usize> = (0..drafts.len()).collect();
        let Some(verdicts) = ask_ends(job, &check, &drafts.iter().collect::<Vec<_>>(), "early ending") else { return };
        let said = drafts.iter().zip(&verdicts).filter_map(|(draft, verdict)| Some(finish::Early::of(draft, verdict.clone()?)));
        answers.lock().unwrap().early_ends.extend(said);
        drafts = check.apply(drafts, &asked, &verdicts, &mut dropped);
    }
    checks::lean(&mut drafts, job.scores, sentences, &basis.lean);
    let mut answers = answers.lock().unwrap();
    for pick in checks::rank(drafts, sentences, &basis.weights) {
        if pick.total < early::TOTAL_AT_LEAST || !early::has_room(&pick, &answers.handed_on, &job.settled, sentences) {
            continue;
        }
        answers.handed_on.push(pick.clone());
        // Kept before it is told: a run that is taken up again tells the same clips in the same order.
        if let Err(error) = answers.save(job.folder) {
            answers.handed_on.pop();
            return tracing::warn!("a clip could not be handed on early: {error:#}");
        }
        let _ = events.send(Event::Clip(Box::new(pick)));
    }
}

/// The clips of the video as drafts that passed the checks, and how many requests to the strong model they came from (with
/// more than one, their scores are not on one scale yet). With [`Job::early`], clips are told as they are finished.
#[allow(clippy::too_many_arguments)]
pub(super) fn drafts(
    job: &Job,
    basis: &Basis,
    plan: &[Window],
    answers: &Mutex<Answers>,
    tiers: &Tiers,
    talkers: &[Option<u32>],
    dropped: &mut Dropped,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<(Vec<Draft>, usize)> {
    let whole = *plan[0].numbers.start()..=*plan[plan.len() - 1].numbers.end();
    let ahead = Ahead::default();
    // A run taken up again tells what it had told, and does not ask again about what it had judged.
    if job.early {
        let answers = answers.lock().unwrap();
        let judged: Vec<(usize, usize)> = answers.early_finals.iter().flat_map(|judged| judged.proposals.clone()).collect();
        let mut claimed = ahead.0.lock().unwrap();
        claimed.0.extend(proposals_named(&answers.scouted, &judged).into_iter().cloned());
        claimed.1 = answers.early_finals.len();
        for pick in &answers.handed_on {
            on_progress(Progress::Clip(pick));
        }
    }
    let (events, told) = mpsc::channel();
    let for_job = crate::credits::current();
    // The opening by itself, beside the first pass, as the first of the requests made ahead.
    let start_of_video = opening(job, plan).filter(|_| job.early);
    let ask_opening = start_of_video.as_ref().filter(|_| answers.lock().unwrap().opening.is_none());
    if start_of_video.is_some() {
        ahead.0.lock().unwrap().1 += 1;
    }
    let groups = std::thread::scope(|scope| {
        let (whole, ahead) = (&whole, &ahead);
        if let Some(window) = ask_opening {
            let (events, for_job) = (events.clone(), for_job.clone());
            scope.spawn(move || {
                let _credits = crate::credits::enter_as(for_job);
                judge_opening(job, basis, window, answers, tiers, talkers, &events);
            });
        }
        let asking = std::thread::Builder::new().spawn_scoped(scope, move || {
            let _credits = crate::credits::enter_as(for_job.clone());
            let read = |done: usize, total: usize| {
                let _ = events.send(Event::Read(done, total));
            };
            // What is judged ahead is asked about on a thread of its own, so that the first pass goes on meanwhile.
            let start = |index: usize, finds: &[Find]| {
                let handed_on = answers.lock().unwrap().handed_on.clone();
                let finds = ahead.claim(job, plan, index, finds, &handed_on);
                if !finds.is_empty() {
                    let (events, for_job) = (events.clone(), for_job.clone());
                    scope.spawn(move || {
                        let _credits = crate::credits::enter_as(for_job);
                        judge_ahead(job, basis, whole, &finds, answers, tiers, talkers, &events);
                    });
                }
            };
            asked(job, basis, plan, answers, tiers, ahead, whole, &start, &read)
        })?;
        // Told on this thread, as each thing happens; this ends when nothing is being asked any more.
        for event in told {
            match event {
                Event::Read(done, total) => on_progress(Progress::Read(done, total)),
                Event::Likely(pick) => on_progress(Progress::Likely(&pick)),
                Event::Clip(pick) => on_progress(Progress::Clip(&pick)),
            }
        }
        asking.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })?;

    // A find claimed for a request of its own that did not come back was left out of the proposals: it is asked about now.
    let (missed, scouted) = {
        let answers = answers.lock().unwrap();
        let judged: Vec<(usize, usize)> = answers.early_finals.iter().flat_map(|judged| judged.proposals.clone()).collect();
        let mut missed = ahead.0.lock().unwrap().0.clone();
        missed.retain(|find| !judged.contains(&(find.first, find.last)));
        missed.sort_by_key(|find| (find.first, find.last));
        (missed, answers.scouted.len())
    };
    if !missed.is_empty() {
        let proposals: Vec<&Find> = missed.iter().collect();
        let clips = final_pick(job, basis, &excerpts(&job.transcript.sentences, &whole, &proposals), proposals.len(), "final picks of the rest".into(), tiers)
            .map_err(|error| stopped(job.provider, error, scouted, plan.len()))?;
        let mut answers = answers.lock().unwrap();
        answers.early_finals.push(Final { proposals: missed.iter().map(|find| (find.first, find.last)).collect(), clips });
        answers.save(job.folder)?;
    }

    let answers = answers.lock().unwrap();
    let mut drafts = Vec::new();
    for group in &groups {
        let Some(judged) = answers.finals.iter().find(|judged| judged.proposals == *group) else { continue };
        drafts.extend(refined(job, basis, &whole, &proposals_named(&answers.scouted, group), &judged.clips, talkers, dropped));
    }
    // What was judged ahead and not handed on is chosen from like the rest.
    for judged in &answers.early_finals {
        drafts.extend(refined(job, basis, &whole, &proposals_named(&answers.scouted, &judged.proposals), &judged.clips, talkers, dropped));
    }
    let mut opening_asked = 0;
    if let (Some(window), Some(clips)) = (&start_of_video, &answers.opening) {
        drafts.extend(of_the_opening(job, basis, window, clips, talkers, dropped));
        opening_asked = 1;
    }
    Ok((drafts, groups.len() + answers.early_finals.len() + opening_asked))
}

/// The finds that are the stretches named, in that order.
fn proposals_named<'a>(scouted: &'a [Scouted], named: &[(usize, usize)]) -> Vec<&'a Find> {
    named.iter().filter_map(|at| scouted.iter().flat_map(|found| &found.finds).find(|find| (find.first, find.last) == *at)).collect()
}

/// The requests of the two passes: every window to the cheap model, then the proposals to the strong one. Gives the
/// proposals of each request of the second pass.
#[allow(clippy::too_many_arguments)]
fn asked(
    job: &Job,
    basis: &Basis,
    plan: &[Window],
    answers: &Mutex<Answers>,
    tiers: &Tiers,
    ahead: &Ahead,
    whole: &RangeInclusive<usize>,
    start: &(dyn Fn(usize, &[Find]) + Sync),
    read: &(dyn Fn(usize, usize) + Sync),
) -> Result<Vec<Vec<(usize, usize)>>> {
    let sentences = &job.transcript.sentences;
    let span = plan[plan.len() - 1].until - plan[0].from;
    // How many steps there will be, for the progress: the windows, then about this many requests to the strong model.
    let expected = ((POOL * job.settled.count as f64) as usize).div_ceil(PER_REQUEST).max(1);
    let total = plan.len() + expected;

    let todo: Vec<usize> = {
        let answers = answers.lock().unwrap();
        (0..plan.len()).filter(|index| !answers.scouted.iter().any(|found| found.index == *index)).collect()
    };
    let mut done = plan.len() - todo.len();
    read(done, total);
    a_few_at_a_time(
        &todo,
        SCOUTS_AT_ONCE,
        |index| {
            scout(job, basis, plan, index, span, tiers, &|| {
                let mut answers = answers.lock().unwrap();
                let may = answers.fallbacks < MOST_FALLBACKS;
                answers.fallbacks += usize::from(may);
                may
            })
        },
        |index, finds| {
            let Some(finds) = finds else { return Ok(()) };
            {
                let mut answers = answers.lock().unwrap();
                answers.scouted.push(Scouted { index, finds: finds.clone() });
                answers.save(job.folder)?;
            }
            start(index, &finds);
            Ok(())
        },
        &mut || {
            done += 1;
            read(done, total);
        },
    )
    .map_err(|error| stopped(job.provider, error, answers.lock().unwrap().scouted.len(), plan.len()))?;

    let mut scouted = answers.lock().unwrap().scouted.clone();
    scouted.sort_by_key(|found| found.index);
    // A few parts left out are bearable; most of the video unread is not a find.
    if (plan.len() - scouted.len()) * 2 > plan.len() {
        return Err(stopped(job.provider, Problem::bad_reply(job.provider.label(), job.provider.id()).into(), scouted.len(), plan.len()));
    }
    // What was claimed to be judged ahead is not proposed again.
    let proposals = shortlist(job, plan, &scouted, &ahead.0.lock().unwrap().0);
    let groups = requests(&proposals);
    tracing::info!(found = scouted.iter().map(|found| found.finds.len()).sum::<usize>(), proposed = proposals.len(), requests = groups.len(), "first pass done");
    let named = |group: &[&Find]| group.iter().map(|find| (find.first, find.last)).collect::<Vec<_>>();
    let todo: Vec<usize> = {
        let answers = answers.lock().unwrap();
        (0..groups.len()).filter(|at| !answers.finals.iter().any(|judged| judged.proposals == named(groups[*at]))).collect()
    };
    let judged = groups.len() - todo.len();
    let mut done = plan.len();
    let total = plan.len() + groups.len().max(1);
    a_few_at_a_time(
        &todo,
        FINALS_AT_ONCE,
        |at| {
            let step = format!("final picks {} of {}", at + 1, groups.len());
            final_pick(job, basis, &excerpts(sentences, whole, groups[at]), groups[at].len(), step, tiers)
        },
        |at, clips| {
            let mut answers = answers.lock().unwrap();
            answers.finals.push(Final { proposals: named(groups[at]), clips });
            answers.save(job.folder)
        },
        &mut || {
            done += 1;
            read(done + judged, total);
        },
    )
    .map_err(|error| stopped(job.provider, error, plan.len(), total))?;
    Ok(groups.iter().map(|group| named(group)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(first: usize, last: usize, score: u8) -> Find {
        Find { first, last, category: Category::Funny, length_kind: Some(LengthKind::Long), score, why: "w".into(), on_topic: None, sponsor_or_intro: false }
    }

    fn talk(count: usize) -> Vec<Sentence> {
        (0..count).map(|at| Sentence { text: format!("Line {}.", at + 1), start: at as f64 * 5.0, end: at as f64 * 5.0 + 5.0, first_word: 0, word_count: 1 }).collect()
    }

    #[test]
    fn excerpts_hold_the_lines_round_each_proposal_once() {
        let finds = [find(10, 18, 7), find(20, 26, 6), find(80, 88, 9)];
        let proposals: Vec<&Find> = finds.iter().collect();
        let excerpts = excerpts(&talk(90), &(1..=90), &proposals);
        let shown: Vec<RangeInclusive<usize>> = excerpts.iter().map(|excerpt| excerpt.numbers.clone()).collect();
        // The first two run into each other; the last stops at the end of the video.
        assert_eq!(shown, [6..=32, 76..=90]);
        assert_eq!(excerpts[0].proposals.len(), 2);
    }

    #[test]
    fn requests_are_even_and_no_bigger_than_they_may_be() {
        let finds: Vec<Find> = (0..40).map(|at| find(at * 10 + 1, at * 10 + 8, 7)).collect();
        let proposals: Vec<&Find> = finds.iter().collect();
        assert_eq!(requests(&proposals).iter().map(|group| group.len()).collect::<Vec<_>>(), [10, 10, 10, 10]);
        assert_eq!(requests(&proposals[..13]).iter().map(|group| group.len()).collect::<Vec<_>>(), [7, 6]);
        assert!(requests(&[]).is_empty());
    }
}
