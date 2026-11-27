//! Asking the model: the windows a few at a time, then the ranking of
//! everything together. Every window that is answered is saved at once, so a
//! run that stops (the plan's usage limit, a lost connection) loses nothing,
//! and the next run asks only for the windows that are still missing.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

use anyhow::Result;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::checks::{self, Draft, Dropped};
use super::cold_open;
use super::usage::Meter;
use super::windows::{self, Window};
use super::{prompts, Basis, Candidate, LengthKind, ModelBasis, Picks, Scores, Settled};
use crate::intake::VideoInfo;
use crate::model::{self, AskOptions, ModelProvider};
use crate::moments::Moment;
use crate::paths;
use crate::problem::{Code, Problem};
use crate::speech::Transcript;

const ANSWERS_FILE: &str = "pick-answers.json";
/// How many windows are read at the same time. A few at once is much faster
/// than one at a time, and not so many that a plan's usage limit is hit sooner.
const AT_ONCE: usize = 3;
/// Working out the kind of video is a small request.
pub const KIND_TIMEOUT: Duration = Duration::from_secs(120);

/// What a run works on.
pub struct Job<'a> {
    pub folder: &'a Path,
    pub home: &'a Path,
    pub info: &'a VideoInfo,
    pub transcript: &'a Transcript,
    pub moments: &'a [Moment],
    /// The moment map's score of every second of the video.
    pub scores: &'a [f32],
    pub settled: Settled,
    pub provider: &'a dyn ModelProvider,
    pub meter: &'a Meter,
}

/// What the model said about one window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Answered {
    /// Which window of the plan it is.
    index: usize,
    clips: Vec<Candidate>,
}

/// The scores the model gave a clip when it scored all of them together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Rescored {
    scores: Scores,
    /// How well it fits what the person asked for, when they asked for something in particular.
    on_topic: Option<u8>,
}

/// What the model said when it scored the clips of all the windows together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Ranking {
    /// The clips it was shown, in the order of its ids.
    clips: Vec<(usize, usize)>,
    /// The new scores of each; `None` for a clip it left out.
    scores: Vec<Option<Rescored>>,
}

/// Everything the model has said about this video so far, saved as it arrives.
#[derive(Debug, Serialize, Deserialize)]
struct Answers {
    made_from: ModelBasis,
    windows: Vec<Answered>,
    ranking: Option<Ranking>,
}

impl Answers {
    /// The answers saved in `folder`, if they were made from the same things; otherwise none yet.
    fn load(folder: &Path, made_from: &ModelBasis) -> Self {
        match paths::read_json::<Self>(&folder.join(ANSWERS_FILE)) {
            Some(saved) if saved.made_from == *made_from => saved,
            _ => Self {
                made_from: made_from.clone(),
                windows: Vec::new(),
                ranking: None,
            },
        }
    }

    fn save(&self, folder: &Path) -> Result<()> {
        paths::write_atomic(&folder.join(ANSWERS_FILE), &serde_json::to_string(self)?)
    }
}

/// Reads the video, one window at a time, then ranks the clips of all of them together. `on_progress` is told how many
/// windows are read of how many, on this thread, as each is answered.
pub fn picks(job: &Job, basis: Basis, on_progress: &mut dyn FnMut(usize, usize)) -> Result<Picks> {
    let sentences = &job.transcript.sentences;
    let plan = windows::plan(sentences, job.settled.from, job.settled.to);
    if plan.is_empty() {
        return Err(Problem::new(
            Code::BadInput,
            "There is nothing said in the part of the video that was chosen.",
        )
        .fix("Choose a different part of the video.")
        .into());
    }
    let answers = Mutex::new(Answers::load(job.folder, &basis.model));
    read_windows(job, &basis, &plan, &answers, on_progress)?;
    let mut answers = answers.into_inner().unwrap();

    answers.windows.sort_by_key(|answered| answered.index);
    let mut dropped = Dropped::default();
    let mut drafts = Vec::new();
    // Who says each sentence, when the speech service told the voices apart.
    let talkers = crate::speech::speakers::of_sentences(&crate::speech::speakers::read(job.folder), sentences);
    for answered in &answers.windows {
        drafts.extend(checks::refine_with(
            &answered.clips,
            plan[answered.index].numbers.clone(),
            sentences,
            &job.transcript.words,
            &talkers,
            &job.settled,
            basis.opening.as_ref(),
            &mut dropped,
        ));
    }
    // The show's own teaser at the start has captions and music of its own, and the moment is later in the video.
    if let Some(teaser) = cold_open::last_sentence(sentences) {
        let before = drafts.len();
        drafts.retain(|draft| draft.first > teaser);
        dropped.cold_open = before - drafts.len();
    }
    let mut drafts = checks::merge_overlaps(drafts, sentences, &basis.weights, &mut dropped);
    // Scores from different windows cannot be compared, so one more request scores them together.
    if plan.len() > 1 && !drafts.is_empty() {
        rank_together(job, &basis, &mut answers, &mut drafts)?;
    }
    checks::lean(&mut drafts, job.scores, sentences, &basis.lean);
    let (mut picks, mut chosen) = checks::best_first(
        checks::rank(drafts, sentences, &basis.weights),
        &job.settled,
    );
    // A gaming clip's payoff, tail and length are set from the signals once it is picked.
    if let Some((signals, _)) = crate::gaming::context(job.folder, &job.settled.content_type) {
        crate::gaming::shape::apply(&mut picks, job.transcript, &signals, job.info.duration);
        // The same reaction picked twice (its two ends differ by a sentence) is one clip.
        crate::gaming::shape::without_repeats(&mut picks);
        chosen = job.settled.count.min(picks.len());
    }
    Ok(Picks {
        windows: plan.len(),
        picks,
        dropped,
        chosen: Some(chosen),
        made_from: basis,
    })
}

/// Asks about every window that has no saved answer, `AT_ONCE` at a time.
/// When one fails, no new window is started, the ones already running are
/// finished and saved, and the failure is returned.
fn read_windows(
    job: &Job,
    basis: &Basis,
    plan: &[Window],
    answers: &Mutex<Answers>,
    on_progress: &mut dyn FnMut(usize, usize),
) -> Result<()> {
    let todo: Vec<usize> = {
        let answers = answers.lock().unwrap();
        (0..plan.len())
            .filter(|index| {
                !answers
                    .windows
                    .iter()
                    .any(|answered| answered.index == *index)
            })
            .collect()
    };
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let failure: Mutex<Option<anyhow::Error>> = Mutex::new(None);
    let span = plan[plan.len() - 1].until - plan[0].from;
    let already = plan.len() - todo.len();
    on_progress(already, plan.len());

    std::thread::scope(|scope| {
        let (answered_tx, answered_rx) = mpsc::channel::<()>();
        for _ in 0..AT_ONCE.min(todo.len()) {
            let answered_tx = answered_tx.clone();
            let (todo, next, stop, failure) = (&todo, &next, &stop, &failure);
            scope.spawn(move || {
                while !stop.load(Ordering::SeqCst) {
                    let Some(&index) = todo.get(next.fetch_add(1, Ordering::SeqCst)) else {
                        break;
                    };
                    let window = &plan[index];
                    let step = format!("window {} of {}", index + 1, plan.len());
                    let wanted = prompts::asked_for(&job.settled, window.until - window.from, span);
                    let done = ask_window(job, &basis.model.prompt, window, &step, &wanted)
                        .and_then(|clips| {
                            let mut answers = answers.lock().unwrap();
                            answers.windows.push(Answered { index, clips });
                            answers.save(job.folder)
                        });
                    match done {
                        Ok(()) => {
                            let _ = answered_tx.send(());
                        }
                        Err(error) => {
                            stop.store(true, Ordering::SeqCst);
                            failure.lock().unwrap().get_or_insert(error);
                        }
                    }
                }
            });
        }
        // The window that asked is told here, as each answer arrives; the loop ends when every worker has finished.
        drop(answered_tx);
        for read in (already + 1..).take_while(|_| answered_rx.recv().is_ok()) {
            on_progress(read, plan.len());
        }
    });

    match failure.into_inner().unwrap() {
        Some(error) => Err(stopped(
            job.provider,
            error,
            answers.lock().unwrap().windows.len(),
            plan.len(),
        )),
        None => Ok(()),
    }
}

/// The failure to show when a run stops part-way. A usage limit says what is kept.
fn stopped(
    provider: &dyn ModelProvider,
    error: anyhow::Error,
    read: usize,
    total: usize,
) -> anyhow::Error {
    let problem = Problem::of(&error);
    if problem.code != Code::Busy {
        return error;
    }
    Problem::new(
        Code::Busy,
        format!(
            "{} stopped taking requests after {read} of {total} parts of the video were read.",
            provider.label()
        ),
    )
    .fix("Try again later. The parts already read are saved and will not be read again.")
    .about(provider.id())
    .detail(problem.detail.unwrap_or(problem.message))
    .into()
}

fn ask_window(
    job: &Job,
    system: &str,
    window: &Window,
    step: &str,
    wanted: &[(Option<LengthKind>, usize)],
) -> Result<Vec<Candidate>> {
    let prompt = prompts::window_prompt(
        job.info,
        job.transcript,
        job.moments,
        &job.settled,
        window,
        wanted,
    );
    // A gaming stream's prompt is shown what the sound, the chat and the picture found, beside the words.
    let prompt = match crate::gaming::context(job.folder, &job.settled.content_type) {
        Some((signals, windows)) => crate::gaming::prompt::decorate(&prompt, &signals, job.transcript, &windows),
        None => prompt,
    };
    let options = AskOptions {
        system: Some(system.to_string()),
        ..AskOptions::default()
    };
    let reply = model::ask_json(
        &job.meter.step(job.provider, step),
        &prompt,
        &prompts::window_schema(&job.settled),
        &options,
    )?;
    Ok(reply_clips(job.provider, &reply)?)
}

/// The clips in a reply that already matches the schema.
fn reply_clips<T: DeserializeOwned>(
    provider: &dyn ModelProvider,
    reply: &Value,
) -> Result<Vec<T>, Problem> {
    let clips = reply.get("clips").cloned().unwrap_or(Value::Null);
    serde_json::from_value(clips).map_err(|error| {
        Problem::bad_reply(provider.label(), provider.id()).detail(error.to_string())
    })
}

/// Replaces the scores of every draft with scores given to all of them in one request.
/// A draft the model left out keeps its own window's scores.
fn rank_together(
    job: &Job,
    basis: &Basis,
    answers: &mut Answers,
    drafts: &mut [Draft],
) -> Result<()> {
    let clips: Vec<(usize, usize)> = drafts
        .iter()
        .map(|draft| (draft.first, draft.last))
        .collect();
    let scores = match &answers.ranking {
        Some(saved) if saved.clips == clips => saved.scores.clone(),
        _ => {
            let scores = ask_ranking(job, &basis.model.prompt, drafts)?;
            answers.ranking = Some(Ranking {
                clips,
                scores: scores.clone(),
            });
            answers.save(job.folder)?;
            scores
        }
    };
    for (draft, rescored) in drafts.iter_mut().zip(scores) {
        if let Some(rescored) = rescored {
            draft.scores = rescored.scores;
            draft.on_topic = rescored.on_topic.or(draft.on_topic);
        }
    }
    Ok(())
}

fn ask_ranking(job: &Job, system: &str, drafts: &[Draft]) -> Result<Vec<Option<Rescored>>> {
    #[derive(Deserialize)]
    struct Answer {
        id: usize,
        #[serde(flatten)]
        scores: Scores,
        #[serde(default)]
        on_topic: Option<u8>,
    }
    let options = AskOptions {
        system: Some(system.to_string()),
        ..AskOptions::default()
    };
    let mut prompt = prompts::ranking_prompt(job.transcript, drafts, job.settled.instruction.as_deref());
    if let Some((signals, _)) = crate::gaming::context(job.folder, &job.settled.content_type) {
        let spans: Vec<(usize, usize)> = drafts.iter().map(|draft| (draft.first, draft.last)).collect();
        prompt.push_str(&crate::gaming::prompt::ranking_note(&signals, job.transcript, &spans));
    }
    let reply = model::ask_json(
        &job.meter.step(job.provider, "ranking"),
        &prompt,
        &prompts::ranking_schema(job.settled.instruction.is_some()),
        &options,
    )?;
    let answers: Vec<Answer> = reply_clips(job.provider, &reply)?;
    let mut scores = vec![None; drafts.len()];
    // An id the model made up is ignored.
    for clip in answers {
        if let Some(slot) = clip
            .id
            .checked_sub(1)
            .and_then(|index| scores.get_mut(index))
        {
            *slot = Some(Rescored {
                scores: clip.scores,
                on_topic: clip.on_topic,
            });
        }
    }
    Ok(scores)
}
