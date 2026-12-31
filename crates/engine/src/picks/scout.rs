//! Picking with two models (see [`crate::model::tiers`]).
//!
//! A cheap, fast model reads the whole video, several windows at once, and only says where a clip could be. The best of those
//! proposals, with the lines round them and nothing else of the video, go to the strong model, which makes the final picks with
//! titles, scores and the words to highlight. Its answers then go through the same checks as ever: openings, endings, lengths,
//! overlaps, the ending check and the ranking on one scale.
//!
//! The lines of a window are sent to the cheap model once; only the lines near a proposal are sent again, to the strong one.

use std::ops::RangeInclusive;
use std::sync::Mutex;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::checks::{self, Draft, Dropped};
use super::prompts;
use super::run::{a_few_at_a_time, reply_clips, stopped, Answers, Job};
use super::windows::Window;
use super::{Basis, Candidate, Category, LengthKind, Progress};
use crate::model::tiers::{Tier, Tiers};
use crate::model::{self, untrusted, AskOptions};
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

/// What the strong model picked from the proposals named (first and last sentence of each).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Final {
    proposals: Vec<(usize, usize)>,
    clips: Vec<Candidate>,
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
        let options = tier.options(AskOptions { system: Some(basis.model.prompt.clone()), ..AskOptions::default() });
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

/// The proposals the strong model judges: of everything the first pass found, the best of each kind without repeats, and each
/// window's best, in the order they come in the video.
fn shortlist<'a>(job: &Job, plan: &[Window], scouted: &'a [Scouted]) -> Vec<&'a Find> {
    let settled = &job.settled;
    let sentences = &job.transcript.sentences;
    let usable = |index: usize, find: &Find| {
        let numbers = &plan[index].numbers;
        if !numbers.contains(&find.first) || !numbers.contains(&find.last) || find.first > find.last || find.sponsor_or_intro || !settled.categories.contains(&find.category) {
            return false;
        }
        // Far outside its length it cannot be made into a clip; near it, the strong model moves its ends.
        let (shortest, longest) = settled.range(find.length_kind);
        let seconds = sentences[find.last - 1].end - sentences[find.first - 1].start;
        seconds >= 0.5 * shortest && seconds <= 1.5 * longest
    };
    let mut every: Vec<(usize, &Find)> = scouted
        .iter()
        .flat_map(|found| found.finds.iter().map(move |find| (found.index, find)))
        .filter(|(index, find)| usable(*index, find))
        .collect();
    every.sort_by(|a, b| b.1.worth().cmp(&a.1.worth()).then(a.1.first.cmp(&b.1.first)));
    let repeats = |kept: &[&Find], find: &Find| kept.iter().any(|other| other.length_kind == find.length_kind && overlap(other, find) > 0.5);
    let room = |kind: Option<LengthKind>| {
        let wanted = kind.map_or(settled.count, |kind| settled.quota(kind));
        FEWEST_PROPOSED.max((POOL * wanted as f64).ceil() as usize)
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
    let options = tiers.strong.options(AskOptions { system: Some(basis.model.prompt.clone()), ..AskOptions::default() });
    let reply = model::ask_json(&job.meter.step(job.provider, step), &final_prompt(job, excerpts, most), &prompts::window_schema(&job.settled), &options)?;
    Ok(reply_clips(job.provider, &reply)?)
}

/// The clips of the video as drafts that passed the checks, and how many requests to the strong model they came from (with
/// more than one, their scores are not on one scale yet).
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
    on_progress(Progress::Read(done, total));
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
            let mut answers = answers.lock().unwrap();
            answers.scouted.push(Scouted { index, finds });
            answers.save(job.folder)
        },
        &mut || {
            done += 1;
            on_progress(Progress::Read(done, total));
        },
    )
    .map_err(|error| stopped(job.provider, error, answers.lock().unwrap().scouted.len(), plan.len()))?;

    let mut scouted = answers.lock().unwrap().scouted.clone();
    scouted.sort_by_key(|found| found.index);
    // A few parts left out are bearable; most of the video unread is not a find.
    if (plan.len() - scouted.len()) * 2 > plan.len() {
        return Err(stopped(job.provider, Problem::bad_reply(job.provider.label(), job.provider.id()).into(), scouted.len(), plan.len()));
    }
    let proposals = shortlist(job, plan, &scouted);
    let groups = requests(&proposals);
    tracing::info!(found = scouted.iter().map(|found| found.finds.len()).sum::<usize>(), proposed = proposals.len(), requests = groups.len(), "first pass done");
    let named = |group: &[&Find]| group.iter().map(|find| (find.first, find.last)).collect::<Vec<_>>();
    let whole = *plan[0].numbers.start()..=*plan[plan.len() - 1].numbers.end();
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
            final_pick(job, basis, &excerpts(sentences, &whole, groups[at]), groups[at].len(), step, tiers)
        },
        |at, clips| {
            let mut answers = answers.lock().unwrap();
            answers.finals.push(Final { proposals: named(groups[at]), clips });
            answers.save(job.folder)
        },
        &mut || {
            done += 1;
            on_progress(Progress::Read(done + judged, total));
        },
    )
    .map_err(|error| stopped(job.provider, error, plan.len(), total))?;

    let answers = answers.lock().unwrap();
    let mut drafts = Vec::new();
    for group in &groups {
        let Some(judged) = answers.finals.iter().find(|judged| judged.proposals == named(group)) else { continue };
        let shown = excerpts(sentences, &whole, group);
        // A clip has to lie in lines the model was shown.
        let (clips, unseen): (Vec<&Candidate>, Vec<&Candidate>) =
            judged.clips.iter().partition(|clip| shown.iter().any(|excerpt| excerpt.numbers.contains(&clip.first) && excerpt.numbers.contains(&clip.last)));
        dropped.invalid += unseen.len();
        let clips: Vec<Candidate> = clips.into_iter().cloned().collect();
        drafts.extend(checks::refine_with(&clips, whole.clone(), sentences, &job.transcript.words, talkers, &job.settled, basis.opening.as_ref(), job.chapters, dropped));
    }
    Ok((drafts, groups.len()))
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
