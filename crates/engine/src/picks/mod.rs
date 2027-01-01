//! Clip picking: the language model reads the transcript, and the code checks what it says.
//!
//! The model reads the whole transcript (a long video in windows, with a final
//! request that ranks everything together), and answers with sentence numbers,
//! never times, so it cannot invent a timestamp. It scores each clip on five
//! things; the code adds them up with weights from a data file, then checks the
//! length, drops advertisements, mends or marks a poor opening, and merges
//! clips that repeat each other. The moment map from phase 3 only marks lines
//! as a hint: it never decides what the model gets to see.

mod chapters;
mod checks;
mod cold_open;
mod curve;
pub mod early;
pub(crate) mod endings;
mod finish;
pub(crate) mod offline;
mod prompts;
mod replay;
mod run;
pub(crate) mod budget;
mod scout;
pub mod compare;
#[cfg(test)]
mod tiered_tests;
#[cfg(test)]
mod stream_tests;
mod settings;
mod tags;
pub mod usage;
mod windows;

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::export::Cancel;
use crate::intake::VideoInfo;
use crate::model::cache::Answers as SavedAnswers;
use crate::model::tiers::Tiers;
use crate::model::{self, AskOptions, ModelProvider};
use crate::moments::{self, Moment};
use crate::music::Mood;
use crate::paths;
use crate::problem::{Code, Problem};
use crate::speech::Transcript;
pub use checks::Dropped;
pub use curve::{label as score_label, look as score_look};
pub use settings::{lead_in, lead_in_to_cut, skip_lead_in};
use chapters::Chapters;
use settings::{Lean, Opening, Weights};
pub use tags::{norm, BestWords, Joke, JokeKind, LineKeywords, Punchline, Story, Tag, TagKind};

pub const PICKS_FILE: &str = "picks.json";
pub use run::ANSWERS_FILE;
const KIND_FILE: &str = "pick-type.json";
/// Raised whenever the way clips are picked changes, so that files made the old way are made again.
const METHOD: u32 = 7;
/// The first method whose answers name the words to highlight and the punchlines. Picks made by an earlier one have neither.
const KEYWORDS_FROM: u32 = 4;
/// The first method that looks for short and long clips as separate finds. Picks made by an earlier one have one length for all.
const LENGTHS_FROM: u32 = 6;

/// A clip that is not looking for short or long (a range the person gave) is 20 to 60 seconds long. A gaming clip is as long as its
/// moment needs, up to 60 seconds; the model may pick one beat as short as 10, which the shaping gives its aftermath (see `gaming::shape`).
const DEFAULT_LENGTH: (f64, f64) = (20.0, 60.0);
const GAMING_LENGTH: (f64, f64) = (crate::gaming::shape::PICKED_SHORTEST, crate::gaming::shape::LONGEST);
/// About one clip for every five minutes of video, and never fewer than five.
const SECONDS_PER_CLIP: f64 = 300.0;
/// "All" asks for a clip for every minute of the video.
const SECONDS_PER_ALL: f64 = 60.0;
const FEWEST_CLIPS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Funny,
    Freakout,
    Fail,
    Discovery,
    FirstReaction,
    HotTake,
}

impl Category {
    pub const ALL: [Category; 6] = [
        Category::Funny,
        Category::Freakout,
        Category::Fail,
        Category::Discovery,
        Category::FirstReaction,
        Category::HotTake,
    ];

    /// The name used in files and in the model's reply: "first_reaction".
    pub fn name(self) -> &'static str {
        match self {
            Category::Funny => "funny",
            Category::Freakout => "freakout",
            Category::Fail => "fail",
            Category::Discovery => "discovery",
            Category::FirstReaction => "first_reaction",
            Category::HotTake => "hot_take",
        }
    }

    /// The name as a person says it: "first reaction".
    pub fn label(self) -> String {
        self.name().replace('_', " ")
    }

    /// A category as a person writes it: "Hot take", "hot-take" and "hot_take" all work.
    pub fn parse(text: &str) -> Result<Self> {
        let wanted = text.trim().to_lowercase().replace([' ', '-'], "_");
        Self::ALL
            .into_iter()
            .find(|category| category.name() == wanted)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|category| category.name()).collect();
                Problem::new(
                    Code::BadInput,
                    format!("There is no category called \"{}\".", text.trim()),
                )
                .fix(format!("Use one of: {}.", names.join(", ")))
                .into()
            })
    }
}

/// What a clip's first sentence is. Openings that quote or ask do best, a story or a bare number slowest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HookType {
    Question,
    Quote,
    Command,
    BoldClaim,
    /// Names something and holds it back: "Simple prediction. Look at this one."
    OpenLoop,
    /// Starts telling what happened.
    Story,
    Number,
    Other,
}

/// One thing the study of hit reels moved a clip's total for, with the points (negative to take) and a plain reason, for the score the card explains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Adjustment {
    pub points: f32,
    pub reason: String,
}

impl HookType {
    pub const ALL: [HookType; 8] = [
        HookType::Question,
        HookType::Quote,
        HookType::Command,
        HookType::BoldClaim,
        HookType::OpenLoop,
        HookType::Story,
        HookType::Number,
        HookType::Other,
    ];

    /// How a person says what a clip opens with: "a bold claim".
    pub fn phrase(self) -> &'static str {
        match self {
            HookType::Question => "a question",
            HookType::Quote => "a quote",
            HookType::Command => "a command",
            HookType::BoldClaim => "a bold claim",
            HookType::OpenLoop => "a teaser",
            HookType::Story => "a story",
            HookType::Number => "a bare number",
            HookType::Other => "a plain first sentence",
        }
    }

    /// The name used in files and in the model's reply: "bold_claim".
    pub fn name(self) -> &'static str {
        match self {
            HookType::Question => "question",
            HookType::Quote => "quote",
            HookType::Command => "command",
            HookType::BoldClaim => "bold_claim",
            HookType::OpenLoop => "open_loop",
            HookType::Story => "story",
            HookType::Number => "number",
            HookType::Other => "other",
        }
    }
}

/// How long a podcast clip is meant to be, which goes with its edit style: a short is a Podcast Punch reel (one hook line and its
/// payoff, the median reel 16 s), a long is a Title-Bar reel (a point that builds, the median 47 s).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthKind {
    Short,
    Long,
}

impl LengthKind {
    pub const ALL: [LengthKind; 2] = [LengthKind::Short, LengthKind::Long];

    /// The name used in files and in the model's reply: "short".
    pub fn name(self) -> &'static str {
        match self {
            LengthKind::Short => "short",
            LengthKind::Long => "long",
        }
    }

    /// A kind as a person writes it: "Short", "long".
    pub fn parse(text: &str) -> Result<Self> {
        let wanted = text.trim().to_lowercase();
        Self::ALL
            .into_iter()
            .find(|kind| kind.name() == wanted)
            .ok_or_else(|| {
                Problem::new(
                    Code::BadInput,
                    format!("There is no clip length called \"{}\".", text.trim()),
                )
                .fix("Use short, long or both.")
                .into()
            })
    }

    /// The seconds the model is told to aim for.
    pub fn target(self) -> (f64, f64) {
        match self {
            LengthKind::Short => (15.0, 25.0),
            LengthKind::Long => (30.0, 60.0),
        }
    }

    /// How many seconds past what the checks accept a clip may run to finish its point instead of stopping in the middle of it.
    pub fn stretch(self) -> f64 {
        match self {
            LengthKind::Short => 5.0,
            LengthKind::Long => 10.0,
        }
    }

    /// The seconds the checks accept: a little wider than the target, since a clip is mended and cleaned up after it is picked.
    pub fn allowed(self) -> (f64, f64) {
        match self {
            LengthKind::Short => (10.0, 30.0),
            LengthKind::Long => (30.0, 60.0),
        }
    }
}

/// The five scores, each a whole number from 0 to 10.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scores {
    pub hook: u8,
    pub moment: u8,
    pub stands_alone: u8,
    pub energy: u8,
    pub share: u8,
}

/// One clip as the model reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Candidate {
    /// Sentence numbers, counted from 1 over the whole transcript.
    pub first: usize,
    pub last: usize,
    pub category: Category,
    pub scores: Scores,
    pub title: String,
    /// The title in two to five words, for a small one-line headline. Not in the answers of an earlier method.
    #[serde(default)]
    pub short_title: String,
    pub reason: String,
    /// What the first sentence is. Not in the answers of an earlier method.
    #[serde(default)]
    pub hook_type: Option<HookType>,
    /// Which kind of clip the model meant it to be. Not in the answers of an earlier method.
    #[serde(default)]
    pub length_kind: Option<LengthKind>,
    /// Who would send it to whom, and why.
    #[serde(default)]
    pub share_reason: String,
    /// How well the clip fits what the person asked for, 0 to 10. Only in the answers to a request that asked for something in particular.
    #[serde(default)]
    pub on_topic: Option<u8>,
    /// What the clip feels like, for choosing its music. Not in the answers of an earlier method.
    #[serde(default)]
    pub mood: Option<Mood>,
    /// Where the laughs and payoffs land, as the model marked them.
    #[serde(default)]
    pub punchlines: Vec<Tag>,
    /// The few words of the clip that a stranger would stop scrolling for, copied from the transcript: shown first when the clip opens with its best moment.
    /// Only asked of a podcast video; not in earlier answers.
    #[serde(default)]
    pub best_moment: Option<String>,
    /// Why the clip is funny: the line that carries it and the reason. Only asked of a gaming video.
    #[serde(default)]
    pub joke: Option<Joke>,
    /// The moment as a small story: its setup, where the payoff lands, its outcome. Only asked of a gaming video.
    #[serde(default)]
    pub story: Option<Story>,
    /// The words it would highlight in each sentence's captions.
    #[serde(default)]
    pub keywords: Vec<LineKeywords>,
    /// A sponsor read, an intro or a sign-off.
    pub sponsor_or_intro: bool,
    pub risky: bool,
}

/// A clip that passed the checks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pick {
    /// Sentence numbers, counted from 1 over the whole transcript.
    pub first: usize,
    pub last: usize,
    /// Seconds from the start of the video, worked out from the sentences.
    pub start: f64,
    pub end: f64,
    pub category: Category,
    /// The five scores, with the hook lowered when the opening is poor.
    pub scores: Scores,
    /// Out of 10, from the scores and the weights in the data file, and the nudge.
    pub total: f32,
    /// The hook title.
    pub title: String,
    /// The title in two to five words, for a small one-line headline; empty when the model gave none that can be used.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub short_title: String,
    pub reason: String,
    /// What the first sentence is. `None` for picks made by an earlier method.
    #[serde(default)]
    pub hook_type: Option<HookType>,
    /// Short or long. `None` for picks made by an earlier method, a gaming video, or a length range the person gave.
    #[serde(default)]
    pub length_kind: Option<LengthKind>,
    /// Who would send it to whom, and why. Empty for picks made by an earlier method.
    #[serde(default)]
    pub share_reason: String,
    /// What the clip feels like, which its music is chosen by. `None` for picks made by an earlier method.
    #[serde(default)]
    pub mood: Option<Mood>,
    /// Points added to or taken from the total for what the model cannot tell: how alive the sound is in the
    /// first seconds, where the clip peaks, its opening and its length. Zero for picks made by an earlier method.
    #[serde(default)]
    pub nudge: f32,
    /// What the nudge is made of: each thing that moved the total, with its points and why. Empty for picks made by an earlier method.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub adjustments: Vec<Adjustment>,
    /// How loud and lively the first seconds are, from the moment map (0 when flat, 2 or more for an exclamation).
    #[serde(default)]
    pub early_energy: Option<f32>,
    /// Where the liveliest second falls in the clip, from 0 (the start) to 1 (the end). `None` when no second stands out.
    #[serde(default)]
    pub peak_at: Option<f32>,
    /// The second of the stream at which the one most striking thing of a gaming clip is on the screen or heard (what the model that looked at its frames named): the
    /// clip opens with it when its style says so. `None` for a podcast clip, and when nothing on the screen is striking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub striking_at: Option<f64>,
    /// The stretches of a gaming clip (seconds of the stream) where the frames show nudity or sexual content, as the model that looked at them said: the
    /// clip keeps them and its render blurs the gameplay there. Empty for a podcast clip and for a clip with none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mature: Vec<crate::clips::Mature>,
    /// Where the laughs and payoffs land (up to three), each with its kind and time, for the sound effects.
    #[serde(default)]
    pub punchlines: Vec<Punchline>,
    /// The words the model named as the clip's best moment, with the time they are said (the words are said in the clip, in a row). `None` for picks made before
    /// it was asked, for a gaming clip, and when the words it named are not in the clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best_moment: Option<BestWords>,
    /// Why a gaming clip is funny (its line, with the time it is said, and the reason). `None` for a podcast clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joke: Option<Joke>,
    /// A gaming clip as the small story the picker told (its setup, its payoff, its outcome, with their times). `None` for a podcast clip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub story: Option<Story>,
    /// The words to highlight in the captions, from the sentences of the clip.
    #[serde(default)]
    pub keywords: Vec<String>,
    /// Kept, but a person should look: a slur or something a platform could take down.
    pub risky: bool,
    /// The chapter (counted from 1) of the video's page that the clip starts in. `None` for a video without chapters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<usize>,
    /// What was wrong with the start or the end and what was done about it.
    pub opening_note: Option<String>,
}

impl Pick {
    pub fn seconds(&self) -> f64 {
        self.end - self.start
    }
}

/// What a person can choose about the picks. Anything left out has a default.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// What to look for, in the person's own words: "only the funny parts".
    pub instruction: Option<String>,
    /// Only these categories. All of them when empty.
    pub categories: Vec<Category>,
    /// The shortest and longest clip, in seconds. Looks for no particular kind of clip, and overrides `lengths`.
    pub length: Option<(f64, f64)>,
    /// Which kinds of podcast clip to look for: both when empty. A gaming video has no kinds.
    pub lengths: Vec<LengthKind>,
    pub count: Option<usize>,
    /// Every clip worth making rather than a number: about one for each minute of the part looked at. Overrides `count`.
    pub all: bool,
    /// The part of the video to look at, in seconds. The whole video when not given.
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// "podcast" or "gaming"; worked out from the video when not given.
    pub content_type: Option<String>,
}

/// The options with every default filled in. Saved with the picks, since a
/// change to any of them means picking again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settled {
    pub instruction: Option<String>,
    pub categories: Vec<Category>,
    /// The kinds of clip looked for; none when a length range was given or the video is not a podcast.
    #[serde(default)]
    pub lengths: Vec<LengthKind>,
    /// The shortest and longest any clip may be: the range, or what the kinds allow between them.
    pub shortest: f64,
    pub longest: f64,
    pub count: usize,
    pub from: f64,
    pub to: f64,
    pub content_type: String,
}

impl Settled {
    /// The shortest and longest a clip of `kind` may be.
    pub fn range(&self, kind: Option<LengthKind>) -> (f64, f64) {
        match kind.filter(|kind| self.lengths.contains(kind)) {
            Some(kind) => kind.allowed(),
            None => (self.shortest, self.longest),
        }
    }

    /// The range for a gaming video whose signals were not made (its sound could not be measured): nothing then gives a bare beat its
    /// aftermath or drops a stub, so the model is not asked for a clip under the least length a gaming clip has.
    fn unshaped(mut self) -> Self {
        self.shortest = self.shortest.max(crate::gaming::limits::shortest());
        self
    }

    /// How many clips of `kind` are the best: when both kinds are looked for the count is split between them, and leans to the long
    /// clips, which are the ones people finish and share: about a third of the best are shorts.
    pub fn quota(&self, kind: LengthKind) -> usize {
        let shorts = (self.count + 1) / 3;
        match (self.lengths.len(), kind) {
            (2, LengthKind::Short) => shorts,
            (2, LengthKind::Long) => self.count - shorts,
            _ => self.count,
        }
    }
}

impl Options {
    /// The length range and the part of the video, once they are known to make sense.
    /// Checked before anything is asked of the model, so a typo does not cost a request.
    fn check(&self, duration: f64) -> Result<((f64, f64), (f64, f64))> {
        let bad = |message: &str, fix: &str| -> anyhow::Error {
            Problem::new(Code::BadInput, message).fix(fix).into()
        };
        let (shortest, longest) = self.length.unwrap_or(DEFAULT_LENGTH);
        if shortest <= 0.0 || longest < shortest {
            return Err(bad(
                "The clip length is not a range that makes sense.",
                "Give the shortest and longest length in seconds, such as 20 to 60.",
            ));
        }
        let (from, to) = (
            self.from.unwrap_or(0.0),
            self.to.unwrap_or(duration).min(duration),
        );
        if from < 0.0 || to <= from {
            return Err(bad("The part of the video to look at must end after it starts, and lie inside the video.", "Give a start before the end."));
        }
        if self.count == Some(0) {
            return Err(bad(
                "The number of clips must be at least 1.",
                "Ask for one clip or more.",
            ));
        }
        Ok(((shortest, longest), (from, to)))
    }

    fn settle(&self, duration: f64, content_type: &str) -> Result<Settled> {
        let ((shortest, longest), (from, to)) = self.check(duration)?;
        let (shortest, longest) = if content_type == "gaming" && self.length.is_none() { GAMING_LENGTH } else { (shortest, longest) };
        let lengths: Vec<LengthKind> = if content_type == "podcast" && self.length.is_none() {
            LengthKind::ALL
                .into_iter()
                .filter(|kind| self.lengths.is_empty() || self.lengths.contains(kind))
                .collect()
        } else {
            Vec::new()
        };
        // The range that covers the kinds looked for.
        let (shortest, longest) = match lengths.as_slice() {
            [] => (shortest, longest),
            kinds => (
                kinds
                    .iter()
                    .map(|kind| kind.allowed().0)
                    .fold(f64::MAX, f64::min),
                kinds
                    .iter()
                    .map(|kind| kind.allowed().1)
                    .fold(0.0, f64::max),
            ),
        };
        // All of them when none were named; always in the same order, and once each.
        let categories: Vec<Category> = Category::ALL
            .into_iter()
            .filter(|category| self.categories.is_empty() || self.categories.contains(category))
            .collect();
        Ok(Settled {
            instruction: self
                .instruction
                .as_ref()
                .map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty()),
            categories,
            lengths,
            shortest,
            longest,
            count: match (self.all, self.count) {
                (true, _) => FEWEST_CLIPS.max(((to - from) / SECONDS_PER_ALL).ceil() as usize),
                (false, Some(count)) => count,
                // A gaming stream has a clip for about every two minutes (the weak ones are dropped later); a podcast one for every five.
                (false, None) if content_type == "gaming" => FEWEST_CLIPS.max(((to - from) / crate::gaming::limits::seconds_per_clip()).ceil() as usize),
                (false, None) => FEWEST_CLIPS.max(((to - from) / SECONDS_PER_CLIP).ceil() as usize),
            }
            // Every clip of a gaming video is looked at by the model with its pictures and cut again: a find gives so many, however long the stream.
            .min(if content_type == "gaming" { crate::gaming::limits::most_clips() } else { usize::MAX }),
            from,
            to,
            content_type: content_type.to_string(),
        })
    }
}

/// Which transcript, and which video, a saved file was made from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Identity {
    transcript_model: String,
    transcript_words: usize,
    transcript_sentences: usize,
    language: String,
    title: String,
    channel: Option<String>,
}

impl Identity {
    /// Whether `transcript` is the one this was made from.
    fn is_of(&self, transcript: &Transcript) -> bool {
        (
            self.transcript_model.as_str(),
            self.transcript_words,
            self.transcript_sentences,
            self.language.as_str(),
        ) == (
            transcript.model.as_str(),
            transcript.words.len(),
            transcript.sentences.len(),
            transcript.language.as_str(),
        )
    }

    fn new(info: &VideoInfo, transcript: &Transcript) -> Self {
        Self {
            transcript_model: transcript.model.clone(),
            transcript_words: transcript.words.len(),
            transcript_sentences: transcript.sentences.len(),
            language: transcript.language.clone(),
            title: info.title.clone(),
            channel: info.channel.clone(),
        }
    }
}

/// Everything the model's answers were made from. When any of it changes the
/// model is asked again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ModelBasis {
    method: u32,
    video: Identity,
    /// Where the moments are: the lines the model is shown marked.
    moments: Vec<(f64, f64)>,
    settled: Settled,
    prompt: String,
    /// The chapters the model was shown (start second and name). Left out of the saved file when there are none, as before chapters were read.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    chapters: Vec<(u64, String)>,
    /// The two models the work was split between (see [`Tiers::id`]); empty when one model did it all, as before there were two.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    recipe: String,
}

/// Everything the picks were made from: the model's answers, and the data
/// files that turn them into a ranked list without asking the model anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Basis {
    model: ModelBasis,
    weights: Weights,
    lean: Lean,
    /// `None` when there are no opening rules for the language, and openings were not tested.
    opening: Option<Opening>,
}

impl Basis {
    /// The instructions as a model gets them.
    fn instructions(&self) -> &str {
        crate::gaming::prompt::without_fingerprint(&self.model.prompt)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Picks {
    made_from: Basis,
    /// How many windows the model read. With more than one, a last request
    /// ranked the clips of all of them together.
    pub windows: usize,
    /// Every candidate that passed the checks, best first. More than the
    /// number asked for: the ones below the best are there for a person who
    /// wants to look further.
    pub picks: Vec<Pick>,
    /// What the checks threw out.
    pub dropped: Dropped,
    /// How many of `picks`, from the first, are the best ones: the count asked for, split between short and long clips when both
    /// were looked for. `None` for picks made by an earlier method, where it is the count.
    #[serde(default)]
    chosen: Option<usize>,
}

impl Picks {
    /// "podcast" or "gaming".
    pub fn content_type(&self) -> &str {
        &self.made_from.model.settled.content_type
    }

    /// The best clips, as many as the options asked for.
    pub fn best(&self) -> &[Pick] {
        let count = self.chosen.unwrap_or(self.made_from.model.settled.count);
        &self.picks[..count.min(self.picks.len())]
    }

    /// Whether these picks were made looking for short and long clips as their own finds. Picks made by an earlier version
    /// have one length for all, and picking again is the only way to get both.
    pub fn lengths_known(&self) -> bool {
        self.made_from.model.method >= LENGTHS_FROM
    }

    /// Whether these picks say which words to highlight and where the punchlines are. Picks made by an
    /// earlier version do not, and picking again (which asks the model again) is the only way to get them.
    pub fn marks_known(&self) -> bool {
        self.made_from.model.method >= KEYWORDS_FROM
    }

    /// Whether the opening of each clip was tested. It is not for a language with no rules.
    pub fn opening_tested(&self) -> bool {
        self.made_from.opening.is_some()
    }
}

/// What a run of [`pick`] came to.
#[derive(Debug)]
pub struct Finished {
    pub file: PathBuf,
    pub picks: Picks,
    /// Requests sent to the model in this run. None when the picks were already saved.
    pub calls: usize,
    /// How long the model took over them, added up.
    pub model_seconds: f64,
    /// How long the run took.
    pub seconds: f64,
}

/// The picks saved for the video in `folder`, once they are known to be of
/// `transcript`: the sentence numbers in them mean nothing against another one.
pub fn saved(folder: &Path, transcript: &Transcript) -> Result<Picks> {
    let picks: Picks = paths::read_json(&folder.join(PICKS_FILE)).ok_or_else(|| {
        Problem::new(Code::NoPicks, "This video has no picks yet.").fix("Pick the clips first.")
    })?;
    if !picks.made_from.model.video.is_of(transcript) {
        return Err(Problem::new(
            Code::NoPicks,
            "The saved picks were made from a different transcript than this video has now.",
        )
        .fix("Pick the clips again.")
        .into());
    }
    Ok(picks)
}

/// The kind of video the picks saved in `folder` were made for ("podcast", "gaming"); `None` when it has none.
pub fn saved_kind(folder: &Path) -> Option<String> {
    paths::read_json::<Picks>(&folder.join(PICKS_FILE)).map(|picks| picks.content_type().to_string())
}

/// The model that most recently answered a request for the video in `folder`, by name.
pub fn last_model(folder: &Path) -> Option<String> {
    usage::last_model(folder)
}

/// How many requests the video in `folder` has cost over all its runs, and how long the model took.
pub fn total_usage(folder: &Path) -> (usize, f64) {
    let log = usage::saved(folder);
    (log.calls.len(), log.seconds())
}

/// Picks the clips of the video in `folder` and saves them there. Picks made
/// from the same transcript, moments, options and prompt are returned as they
/// are. If the model stops part-way (its plan's usage limit, say), what it
/// finished is kept and the next run carries on from there.
pub fn pick(
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    provider: &dyn ModelProvider,
    options: &Options,
) -> Result<Finished> {
    pick_reporting(folder, info, transcript, provider, options, &Cancel::default(), &mut |_| {})
}

/// How picking is going.
pub enum Progress<'a> {
    /// So many parts of the video are read, of so many: told as each one is answered.
    Read(usize, usize),
    /// A step after the reading has begun (a gaming video's clips are looked at and cut again): a line for a person.
    Step(&'a str),
    /// A clip that may be the first of those told (only from [`pick_streaming`], and only before any is): it is still being
    /// checked, so it may be told with other ends, or not at all. Work begun on it is thrown away then.
    Likely(&'a Pick),
    /// A clip that is finished while the picking goes on (only from [`pick_streaming`]). The first one told is first in
    /// [`Picks::best`], the second is second, and so on; its place, ends, title and scores do not change later.
    Clip(&'a Pick),
}

/// Like [`pick`], and `on_progress` is told how it is going. `cancel` stops the steps a gaming video has after the reading (their
/// downloads, and their requests to the model), which comes back as a stop.
pub fn pick_reporting(
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    provider: &dyn ModelProvider,
    options: &Options,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Finished> {
    pick_by(folder, info, transcript, provider, options, Recipe::for_provider(provider), cancel, on_progress)
}

/// Like [`pick_reporting`], and the strongest clips are told as soon as each is finished ([`Progress::Clip`], at most
/// [`early::MOST`]), so that their videos can be made while the rest is picked. It asks the model a little more, and only does
/// so for a podcast picked with two models.
pub fn pick_streaming(
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    provider: &dyn ModelProvider,
    options: &Options,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Finished> {
    let recipe = Recipe { early: true, ..Recipe::for_provider(provider) };
    pick_by(folder, info, transcript, provider, options, recipe, cancel, on_progress)
}

/// How the model is used in a run of picking.
#[derive(Debug, Clone, Default)]
pub struct Recipe {
    /// A cheap model for a first pass and a strong one for the final picks; `None` when one model does it all. Only a
    /// podcast is picked in two passes: a gaming video has steps of its own.
    pub tiers: Option<Tiers>,
    /// Where the answers are kept by what was asked, so that the same question costs nothing.
    pub answers: Option<SavedAnswers>,
    /// Hand on the strongest clips while the picking goes on (see [`early`]).
    pub early: bool,
}

impl Recipe {
    /// The way `provider` is used unless something else is asked for.
    pub fn for_provider(provider: &dyn ModelProvider) -> Self {
        let tiers = Tiers::for_provider(provider);
        let answers = tiers.as_ref().and_then(|_| SavedAnswers::standard());
        Self { tiers, answers, early: false }
    }
}

/// [`pick_reporting`] with the way of using the model given, for setting two ways side by side.
#[allow(clippy::too_many_arguments)]
pub fn pick_by(
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    provider: &dyn ModelProvider,
    options: &Options,
    recipe: Recipe,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<Finished> {
    let started = Instant::now();
    let meter = usage::Meter::for_job(folder, recipe.answers);
    let result = pick_with(
        folder,
        info,
        transcript,
        provider,
        options,
        recipe.tiers,
        recipe.early,
        &meter,
        cancel,
        on_progress,
    );
    // Every request counts, also those of a run that did not finish.
    let logged = meter.save(folder);
    crate::costs::record(folder);
    let (file, picks) = result?;
    logged?;
    let (calls, model_seconds) = meter.this_run();
    Ok(Finished {
        file,
        picks,
        calls,
        model_seconds,
        seconds: started.elapsed().as_secs_f64(),
    })
}

#[allow(clippy::too_many_arguments)]
fn pick_with(
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    provider: &dyn ModelProvider,
    options: &Options,
    tiers: Option<Tiers>,
    early: bool,
    meter: &usage::Meter,
    cancel: &Cancel,
    on_progress: &mut dyn FnMut(Progress),
) -> Result<(PathBuf, Picks)> {
    if transcript.sentences.is_empty() {
        let gaming = options.content_type.as_deref() == Some("gaming");
        return Err(if gaming { crate::gaming::no_speech() } else { Problem::no_speech("There is nothing said in this video to pick from.") }.into());
    }
    options.check(info.duration)?;
    let home = paths::home();
    let content_type = match &options.content_type {
        Some(name) => settings::content_type(name)?,
        // With no model nothing can be asked: it is a podcast (a talking video), which is what the offline picker picks for.
        None if model::heuristic::is_offline(provider) => "podcast",
        None => {
            cancel.check()?;
            kind_of_video(folder, info, transcript, provider, tiers.as_ref(), meter)?
        }
    };
    let settled = options.settle(info.duration, content_type)?;
    let settled = if content_type == "gaming" && options.length.is_none() && crate::gaming::saved(folder).is_none() { settled.unshaped() } else { settled };
    let (_, found) = moments::find(folder, transcript, Some(content_type))?;
    let chapters = Chapters::new(&info.chapters);
    let job = run::Job {
        folder,
        chapters: &chapters,
        home: &home,
        info,
        transcript,
        moments: &found.moments,
        scores: &found.scores,
        settled,
        provider,
        tiers: tiers.filter(|_| content_type == "podcast"),
        early,
        meter,
        cancel,
        gaming: Default::default(),
    };
    make(&job, on_progress)
}

/// The kind of video, asked of the model once and remembered, so that the same
/// video is not asked about again (and its saved picks stay valid).
fn kind_of_video(
    folder: &Path,
    info: &VideoInfo,
    transcript: &Transcript,
    provider: &dyn ModelProvider,
    tiers: Option<&Tiers>,
    meter: &usage::Meter,
) -> Result<&'static str> {
    #[derive(Serialize, Deserialize)]
    struct Guess {
        made_from: Identity,
        content_type: String,
    }
    let made_from = Identity::new(info, transcript);
    if let Some(guess) = paths::read_json::<Guess>(&folder.join(KIND_FILE)) {
        if guess.made_from == made_from {
            if let Ok(content_type) = settings::content_type(&guess.content_type) {
                return Ok(content_type);
            }
        }
    }
    let asked = AskOptions { timeout: run::KIND_TIMEOUT, ..AskOptions::default() };
    let reply = model::ask_json(
        &meter.step(provider, "kind of video"),
        &prompts::kind_prompt(info, transcript),
        &prompts::kind_schema(),
        // A small question: the cheap model's, when there are two.
        &tiers.map_or_else(|| asked.clone(), |tiers| tiers.cheap.options(asked.clone())),
    )?;
    let said = reply
        .get("content_type")
        .and_then(|value| value.as_str())
        .unwrap_or_default();
    let content_type = settings::content_type(said).map_err(|_| {
        Problem::bad_reply(provider.label(), provider.id())
            .detail(format!("it called the video \"{said}\""))
    })?;
    paths::write_atomic(
        &folder.join(KIND_FILE),
        &serde_json::to_string(&Guess {
            made_from,
            content_type: content_type.to_string(),
        })?,
    )?;
    Ok(content_type)
}

fn make(job: &run::Job, on_progress: &mut dyn FnMut(Progress)) -> Result<(PathBuf, Picks)> {
    let basis = Basis {
        model: ModelBasis {
            method: METHOD,
            video: Identity::new(job.info, job.transcript),
            moments: job
                .moments
                .iter()
                .map(|moment: &Moment| (moment.start, moment.end))
                .collect(),
            settled: job.settled.clone(),
            prompt: settings::prompt(job.home, &job.settled.content_type)?
                + &job.gaming().map(|(signals, _)| crate::gaming::prompt::fingerprint(signals)).unwrap_or_default(),
            chapters: job.chapters.basis(),
            recipe: job.tiers.as_ref().map(Tiers::id).unwrap_or_default(),
        },
        weights: settings::weights(job.home, &job.settled.content_type)?,
        lean: settings::lean(job.home, &job.settled.content_type)?,
        opening: settings::opening(job.home, &job.transcript.language)?,
    };
    let file = job.folder.join(PICKS_FILE);
    if let Some(saved) = paths::read_json::<Picks>(&file) {
        if saved.made_from == basis {
            return Ok((file, saved));
        }
    }
    let picks = run::picks(job, basis, on_progress)?;
    paths::write_atomic(&file, &serde_json::to_string(&picks)?)?;
    Ok((file, picks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::Kind;
    use crate::model::ProviderStatus;
    use crate::process::scratch;
    use crate::speech::Sentence;
    use serde_json::{json, Value};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    /// Stands in for the model: a clip of eight sentences just after the first
    /// sentence of each window it is shown, and scores in order for the ranking.
    /// It can be told to hit the plan's usage limit on one of its calls.
    #[derive(Default)]
    struct Fake {
        calls: AtomicUsize,
        fail_on: Option<usize>,
        /// What it was asked, and whether it answered: "window 121", "ranking", "kind".
        asked: Mutex<Vec<(String, bool)>>,
    }

    impl Fake {
        fn failing_on(call: usize) -> Self {
            Self {
                fail_on: Some(call),
                ..Self::default()
            }
        }

        fn answered(&self, what: &str) -> Vec<String> {
            self.asked
                .lock()
                .unwrap()
                .iter()
                .filter(|(asked, ok)| *ok && asked.starts_with(what))
                .map(|(asked, _)| asked.clone())
                .collect()
        }
    }

    impl ModelProvider for Fake {
        fn id(&self) -> &str {
            "fake"
        }
        fn label(&self) -> &str {
            "The fake model"
        }
        fn status(&self) -> ProviderStatus {
            ProviderStatus {
                installed: true,
                signed_in: true,
                ..ProviderStatus::missing(self)
            }
        }
        fn ask_json(&self, prompt: &str, _schema: &Value, _options: &AskOptions) -> Result<Value> {
            let call = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
            let (what, reply) = if prompt.starts_with("What kind of video") {
                ("kind".to_string(), json!({"content_type": "gaming"}))
            } else if prompt.starts_with("Below are") {
                let ids = prompt.matches("\nid ").count();
                let clips: Vec<Value> = (1..=ids)
                    .map(|id| {
                        let mut clip = json!({"id": id, "hook": 5 + id % 5, "moment": 6, "stands_alone": 7, "energy": 8, "share": 6});
                        if prompt.contains("\"on_topic\"") {
                            clip["on_topic"] = json!(2);
                        }
                        clip
                    })
                    .collect();
                ("ranking".to_string(), json!({"clips": clips}))
            } else {
                let lines = prompt.split("Transcript:\n").nth(1).unwrap();
                let first: usize = lines.split_whitespace().next().unwrap().parse().unwrap();
                let clip = json!({
                    "first": first + 1, "last": first + 8, "category": "funny",
                    "scores": {"hook": 5 + first / 120 % 5, "moment": 7, "stands_alone": 7, "energy": 7, "share": 7},
                    "title": format!("Clip after {first}"), "short_title": "Clip after", "reason": "It is funny.", "hook_type": "question", "share_reason": "For a friend who laughs.", "mood": "funny", "punchlines": [{"kind": "punchline", "words": "thing"}], "joke": {"kind": "joke", "line": "thing", "why": "it is a funny thing", "laugh": 6}, "story": {"setup": "What he is trying to do.", "payoff": first + 1, "outcome": "How it ends."}, "keywords": [{"sentence": first + 2, "words": ["thing"]}], "sponsor_or_intro": false, "risky": false
                });
                let mut clip = clip;
                if prompt.contains("\"on_topic\"") {
                    clip["on_topic"] = json!(8);
                }
                (format!("window {first}"), json!({"clips": [clip]}))
            };
            if Some(call) == self.fail_on {
                self.asked.lock().unwrap().push((what, false));
                return Err(Problem::busy("The fake model", "fake")
                    .detail("usage limit reached")
                    .into());
            }
            self.asked.lock().unwrap().push((what, true));
            Ok(reply)
        }
    }

    /// A sentence every five seconds, each as long.
    fn talk(minutes: usize) -> Transcript {
        let sentences = (0..minutes * 12)
            .map(|at| Sentence {
                text: format!("Kai did thing {}.", at + 1),
                start: at as f64 * 5.0,
                end: at as f64 * 5.0 + 5.0,
                first_word: 0,
                word_count: 1,
            })
            .collect();
        Transcript {
            language: "en".into(),
            model: "test".into(),
            words: Vec::new(),
            sentences,
        }
    }

    fn info(minutes: usize) -> VideoInfo {
        VideoInfo {
            key: "test".into(),
            kind: Kind::Link,
            origin: "https://example.com/watch".into(),
            title: "Kai plays".into(),
            channel: Some("Kai".into()),
            duration: minutes as f64 * 60.0,
            width: 1920,
            height: 1080,
            fps: 30.0,
            chapters: Vec::new(),
            has_captions: false,
            description: None,
            language: Some("en".into()),
        }
    }

    /// The tests' stand-in video is told as gaming and has clips of 40 seconds: its range is the general one (20 to 60 seconds), not the
    /// 10 to 60 a gaming video has by default.
    fn old_range(options: &Options) -> Options {
        Options { length: options.length.or(Some(DEFAULT_LENGTH)), ..options.clone() }
    }

    /// Picks for a transcript of `minutes`, in `folder`, with `home` holding any settings files.
    fn picked(
        folder: &Path,
        home: &Path,
        minutes: usize,
        provider: &Fake,
        options: &Options,
    ) -> Result<(Picks, usize)> {
        let meter = usage::Meter::default();
        let (info, transcript) = (info(minutes), talk(minutes));
        let settled = old_range(options).settle(info.duration, "gaming")?;
        let job = run::Job {
            chapters: &Chapters::default(),
            folder,
            home,
            info: &info,
            transcript: &transcript,
            moments: &[],
            scores: &[],
            settled,
            provider,
            tiers: None,
            early: false,
            meter: &meter,
            cancel: &Cancel::default(),
            gaming: Default::default(),
        };
        let (_, picks) = make(&job, &mut |_| {})?;
        Ok((picks, meter.this_run().0))
    }

    #[test]
    fn the_offline_picker_picks_a_long_video_from_its_moments_without_asking_a_model_anything() {
        let (home, folder) = (scratch("picks-home-offline"), scratch("picks-folder-offline"));
        let (info, transcript, meter) = (info(40), talk(40), usage::Meter::default());
        let settled = Options::default().settle(info.duration, "podcast").unwrap();
        let moments: Vec<Moment> = (1..24)
            .map(|at| Moment { start: at as f64 * 100.0, end: at as f64 * 100.0 + 8.0, score: 1.0 + (at % 7) as f32, reasons: vec!["raised voice".into()] })
            .collect();
        let model = crate::model::heuristic::Offline;
        let job = run::Job {
            chapters: &Chapters::default(),
            folder: &folder,
            home: &home,
            info: &info,
            transcript: &transcript,
            moments: &moments,
            scores: &[],
            settled,
            provider: &model,
            tiers: None,
            early: false,
            meter: &meter,
            cancel: &Cancel::default(),
            gaming: Default::default(),
        };
        let (_, picks) = make(&job, &mut |_| {}).unwrap();
        assert_eq!(picks.windows, 4);
        assert!(picks.picks.len() >= 5, "{}", picks.picks.len());
        assert!(picks.picks.iter().all(|pick| (20.0..=60.0).contains(&pick.seconds())));
        assert_eq!(meter.this_run().0, 0);
        // Picked again, the saved answers are used as they are.
        let (_, again) = make(&job, &mut |_| {}).unwrap();
        assert_eq!(again.picks.len(), picks.picks.len());
    }

    #[test]
    fn the_windows_read_so_far_are_reported_and_resumed_ones_count() {
        let (home, folder) = (
            scratch("picks-home-progress"),
            scratch("picks-folder-progress"),
        );
        let (info, transcript, meter) = (info(40), talk(40), usage::Meter::default());
        let options = Options::default();
        let settled = old_range(&options).settle(info.duration, "gaming").unwrap();
        let model = Fake::default();
        let job = run::Job {
            chapters: &Chapters::default(),
            folder: &folder,
            home: &home,
            info: &info,
            transcript: &transcript,
            moments: &[],
            scores: &[],
            settled,
            provider: &model,
            tiers: None,
            early: false,
            meter: &meter,
            cancel: &Cancel::default(),
            gaming: Default::default(),
        };
        let mut seen = Vec::new();
        make(&job, &mut |progress| {
            if let Progress::Read(read, of) = progress {
                seen.push((read, of));
            }
        })
        .unwrap();
        assert_eq!(seen, [(0, 4), (1, 4), (2, 4), (3, 4), (4, 4)]);
    }

    #[test]
    fn a_gaming_video_with_signals_says_its_steps_after_the_reading_and_one_that_is_stopped_ends_as_stopped() {
        let (home, folder) = (scratch("picks-home-gaming-steps"), scratch("picks-folder-gaming-steps"));
        let (info, transcript) = (info(40), talk(40));
        let seconds = info.duration as usize;
        let quiet = crate::gaming::audio::Track {
            level: vec![-30.0; seconds],
            jump: vec![0.0; seconds],
            loud: vec![0.0; seconds],
            scream: vec![0.0; seconds],
            laugh: vec![0.0; seconds],
            burst: vec![0.0; seconds],
        };
        crate::gaming::save(&folder, &crate::gaming::Signals { version: 1, seconds, audio: quiet, chat: None, visual: None, lag: None, looked: None, ..Default::default() }).unwrap();
        /// The fake model, which answers only what it knows (the reading and the ranking): the check of the titles is refused.
        struct Reader(Fake);
        impl ModelProvider for Reader {
            fn id(&self) -> &str {
                self.0.id()
            }
            fn label(&self) -> &str {
                self.0.label()
            }
            fn status(&self) -> ProviderStatus {
                self.0.status()
            }
            fn ask_json(&self, prompt: &str, schema: &Value, options: &AskOptions) -> Result<Value> {
                if prompt.starts_with("Below are") || prompt.contains("Transcript:\n") {
                    return self.0.ask_json(prompt, schema, options);
                }
                Err(Problem::busy("The fake model", "fake").into())
            }
        }
        let run = |cancel: &Cancel, steps: &mut Vec<String>| {
            let (model, meter) = (Reader(Fake::default()), usage::Meter::default());
            let job = run::Job {
                chapters: &Chapters::default(),
                folder: &folder,
                home: &home,
                info: &info,
                transcript: &transcript,
                moments: &[],
                scores: &[],
                settled: old_range(&Options::default()).settle(info.duration, "gaming").unwrap(),
                provider: &model,
                tiers: None,
                early: false,
                meter: &meter,
                cancel,
                gaming: Default::default(),
            };
            make(&job, &mut |progress| {
                if let Progress::Step(step) = progress {
                    steps.push(step.to_string());
                }
            })
            .map(|_| model.0.calls.load(Ordering::SeqCst))
        };
        // The signals are there: the steps after the reading are said in words (the model here sees no pictures, so its titles are checked instead).
        let mut steps = Vec::new();
        assert!(run(&Cancel::default(), &mut steps).unwrap() > 0);
        assert_eq!(steps, ["Looking at the picture of the moments that were picked", "Checking each title against its clip"]);
        // The picking reads the picture of the clips it chose and saves it in the signals (`gaming::see`). A second find of the same video
        // still finds the picks it made: the model is asked nothing.
        let mut signals = crate::gaming::saved(&folder).unwrap();
        let mut track = crate::gaming::visual::Track::new(seconds);
        track.covered[100..400].fill(true);
        track.expr[200] = 0.8;
        signals.visual = Some(track);
        crate::gaming::save(&folder, &signals).unwrap();
        assert_eq!(run(&Cancel::default(), &mut Vec::new()).unwrap(), 0, "a second find of the same gaming video asked the model again");
        // Stopped: the windows that were read are kept, and the find ends as stopped before any of those steps.
        let _ = std::fs::remove_file(folder.join(PICKS_FILE));
        let stop = Cancel::default();
        stop.cancel();
        let mut steps = Vec::new();
        let error = run(&stop, &mut steps).unwrap_err();
        assert!(Problem::is_cancelled(&error) && steps.is_empty(), "{error:#} {steps:?}");
    }

    #[test]
    fn the_kind_of_post_caption_follows_the_kind_the_clips_were_picked_as_and_not_what_was_once_measured() {
        let (home, folder) = (scratch("picks-home-kind"), scratch("picks-folder-kind"));
        let no_clips: [&crate::clips::ClipFile; 0] = [];
        // No picks, no gaming clip: a podcast, also when the video was once measured as a stream (a wrong guess that was run and put right).
        let seconds = 360;
        let quiet = crate::gaming::audio::Track { level: vec![-30.0; seconds], jump: vec![0.0; seconds], loud: vec![0.0; seconds], scream: vec![0.0; seconds], laugh: vec![0.0; seconds], burst: vec![0.0; seconds] };
        let signals = crate::gaming::Signals { version: 1, seconds, audio: quiet, chat: None, visual: None, lag: None, looked: None, ..Default::default() };
        crate::gaming::save(&folder, &signals).unwrap();
        assert_eq!(saved_kind(&folder), None);
        assert!(!crate::post::for_gaming(&folder, &no_clips));
        // With no picks to say, a clip styled as a gaming clip does.
        let mut styled = crate::clips::tests::made();
        styled.captions.style = "gaming".into();
        assert!(crate::post::for_gaming(&folder, &[&styled]));
        // Picked as gaming: the gaming caption. (The fake model reads and ranks only, so the signals are out of the way while it picks.)
        std::fs::remove_file(folder.join(crate::gaming::SIGNALS_FILE)).unwrap();
        picked(&folder, &home, 6, &Fake::default(), &Options::default()).unwrap();
        crate::gaming::save(&folder, &signals).unwrap();
        assert_eq!(saved_kind(&folder).as_deref(), Some("gaming"));
        assert!(crate::post::for_gaming(&folder, &no_clips));
        // Picked again as a podcast: the podcast caption, whatever the clips or the signals in the folder say.
        let file = folder.join(PICKS_FILE);
        let mut saved: Value = paths::read_json(&file).unwrap();
        saved["made_from"]["model"]["settled"]["content_type"] = json!("podcast");
        paths::write_atomic(&file, &saved.to_string()).unwrap();
        assert_eq!(saved_kind(&folder).as_deref(), Some("podcast"));
        assert!(!crate::post::for_gaming(&folder, &[&styled]));
    }

    #[test]
    fn a_short_video_is_read_in_one_request_and_a_long_one_in_windows_then_ranked_together() {
        let (home, folder) = (scratch("picks-home-a"), scratch("picks-folder-a"));
        let model = Fake::default();
        let (short, calls) = picked(&folder, &home, 6, &model, &Options::default()).unwrap();
        assert_eq!((calls, short.windows), (1, 1));
        assert!(model.answered("ranking").is_empty());
        assert_eq!(short.picks.len(), 1);

        let (folder, model) = (scratch("picks-folder-b"), Fake::default());
        let (long, calls) = picked(&folder, &home, 40, &model, &Options::default()).unwrap();
        // Four windows, and one request to rank what they found.
        assert_eq!((calls, long.windows), (5, 4));
        assert_eq!(model.answered("window").len(), 4);
        assert_eq!(model.answered("ranking").len(), 1);
        assert_eq!(long.picks.len(), 4);
        assert_eq!(long.best().len(), 4);
        // The times come from the sentence numbers: a clip of sentences 122-129 runs 605 to 645 seconds.
        let pick = long.picks.iter().find(|pick| pick.first == 122).unwrap();
        assert_eq!((pick.last, pick.start, pick.end), (129, 605.0, 645.0));
        // What the model marked comes through the checks with the pick, and only what is really said in it.
        assert_eq!(pick.keywords, ["thing"]);
        assert_eq!(
            pick.punchlines.len(),
            0,
            "the test transcript has no words, so no punchline can be found in them"
        );
        assert!(long
            .picks
            .windows(2)
            .all(|pair| pair[0].total >= pair[1].total));
        // The ranking's scores, not the windows', are the ones that count.
        assert!(long.picks.iter().all(|pick| pick.scores.energy == 8));
        // What the model said about the opening and the sharing is kept. The test has no moment map, so the
        // sound leans on nothing; the gaming kind leans on nothing at all.
        assert!(long.picks.iter().all(|pick| {
            pick.hook_type == Some(HookType::Question)
                && pick.share_reason == "For a friend who laughs."
                && pick.nudge == 0.0
                && pick.early_energy.is_none()
        }));
    }

    #[test]
    fn the_count_decides_how_many_are_the_best_and_the_rest_stay_as_candidates() {
        let (home, folder) = (scratch("picks-home-count"), scratch("picks-folder-count"));
        let (picks, _) = picked(
            &folder,
            &home,
            40,
            &Fake::default(),
            &Options {
                count: Some(2),
                ..Options::default()
            },
        )
        .unwrap();
        assert_eq!((picks.picks.len(), picks.best().len()), (4, 2));
        assert_eq!(picks.best(), &picks.picks[..2]);
    }

    #[test]
    fn a_usage_limit_in_the_middle_keeps_the_finished_windows_and_the_next_run_resumes() {
        let home = scratch("picks-home-resume");
        let folder = scratch("picks-folder-resume");
        let model = Fake::failing_on(3);
        let problem =
            Problem::of(&picked(&folder, &home, 40, &model, &Options::default()).unwrap_err());
        assert_eq!(
            (problem.code, problem.subject.as_deref()),
            (Code::Busy, Some("fake"))
        );
        assert!(
            problem.message.contains("of 4 parts"),
            "{}",
            problem.message
        );
        assert!(problem.fix.unwrap().contains("will not be read again"));
        let finished = model.answered("window");
        assert!(!finished.is_empty() && finished.len() < 4, "{finished:?}");
        assert!(!folder.join(PICKS_FILE).exists());

        // The same run again, with the limit gone: only the windows that are missing are asked.
        let again = Fake::default();
        let (resumed, calls) = picked(&folder, &home, 40, &again, &Options::default()).unwrap();
        let redone = again.answered("window");
        assert!(
            redone.iter().all(|window| !finished.contains(window)),
            "asked again: {redone:?} after {finished:?}"
        );
        assert_eq!(finished.len() + redone.len(), 4);
        assert_eq!(calls, redone.len() + 1);

        // And the result is what a run that was never stopped gives.
        let (whole, _) = picked(
            &scratch("picks-folder-whole"),
            &home,
            40,
            &Fake::default(),
            &Options::default(),
        )
        .unwrap();
        assert_eq!(resumed.picks, whole.picks);
    }

    #[test]
    fn a_limit_hit_while_ranking_keeps_all_the_windows() {
        let (home, folder) = (scratch("picks-home-rank"), scratch("picks-folder-rank"));
        let model = Fake::failing_on(5);
        let problem =
            Problem::of(&picked(&folder, &home, 40, &model, &Options::default()).unwrap_err());
        assert_eq!(problem.code, Code::Busy);
        assert_eq!(model.answered("window").len(), 4);
        let again = Fake::default();
        picked(&folder, &home, 40, &again, &Options::default()).unwrap();
        assert_eq!(
            (
                again.answered("window").len(),
                again.answered("ranking").len()
            ),
            (0, 1)
        );
    }

    #[test]
    fn saved_picks_are_reused_and_only_a_changed_input_asks_the_model_again() {
        let (home, folder) = (scratch("picks-home-cache"), scratch("picks-folder-cache"));
        let model = Fake::default();
        let (first, _) = picked(&folder, &home, 6, &model, &Options::default()).unwrap();
        let (second, calls) = picked(&folder, &home, 6, &model, &Options::default()).unwrap();
        assert_eq!((calls, &second), (0, &first));

        // New weights change the order and the totals without a new request.
        std::fs::write(
            home.join("pick-weights.json"),
            r#"{"gaming": {"hook": 1, "moment": 0, "stands_alone": 0, "energy": 0, "share": 0}}"#,
        )
        .unwrap();
        let (reweighed, calls) = picked(&folder, &home, 6, &model, &Options::default()).unwrap();
        assert_eq!(
            (calls, reweighed.picks[0].total),
            (0, f32::from(first.picks[0].scores.hook))
        );
        std::fs::remove_file(home.join("pick-weights.json")).unwrap();

        // A new prompt file, or other options, do.
        std::fs::write(home.join("pick-prompt-gaming.md"), "Pick the funniest.").unwrap();
        assert_eq!(
            picked(&folder, &home, 6, &model, &Options::default())
                .unwrap()
                .1,
            1
        );
        let options = Options {
            instruction: Some("only the funny parts".into()),
            ..Options::default()
        };
        assert_eq!(picked(&folder, &home, 6, &model, &options).unwrap().1, 1);
        assert_eq!(picked(&folder, &home, 6, &model, &options).unwrap().1, 0);
    }

    #[test]
    fn saved_picks_are_only_handed_out_for_the_transcript_they_were_made_from() {
        let (home, folder) = (scratch("picks-home-saved"), scratch("picks-folder-saved"));
        assert_eq!(
            Problem::of(&saved(&folder, &talk(6)).unwrap_err()).code,
            Code::NoPicks
        );
        let (picks, _) = picked(&folder, &home, 6, &Fake::default(), &Options::default()).unwrap();
        assert_eq!(saved(&folder, &talk(6)).unwrap(), picks);
        let problem = Problem::of(&saved(&folder, &talk(7)).unwrap_err());
        assert_eq!(problem.code, Code::NoPicks);
        assert!(
            problem.message.contains("different transcript"),
            "{}",
            problem.message
        );
    }

    #[test]
    fn the_options_are_filled_in_and_checked() {
        let settled = Options::default().settle(7545.0, "gaming").unwrap();
        // One clip for every five minutes would be 26: a gaming find gives 18 at most (each is looked at with its pictures and cut again), from
        // 10 to 60 seconds (one beat that the shaping gives its aftermath, to a moment that needs a minute), over the whole video.
        assert_eq!(
            (
                settled.count,
                settled.shortest,
                settled.longest,
                settled.from,
                settled.to
            ),
            (18, 10.0, 60.0, 0.0, 7545.0)
        );
        // A gaming video that could not be measured is not shaped, so no clip under the least length is asked for.
        assert_eq!(settled.clone().unshaped().shortest, crate::gaming::limits::shortest());
        assert_eq!(settled.clone().unshaped().longest, 60.0);
        // A six-hour stream, and all of its clips asked for, give no more; a number under it is the number; a podcast is not held to it.
        assert_eq!(Options::default().settle(21_600.0, "gaming").unwrap().count, 18);
        assert_eq!(Options { all: true, ..Options::default() }.settle(21_600.0, "gaming").unwrap().count, 18);
        assert_eq!(Options { count: Some(5), ..Options::default() }.settle(21_600.0, "gaming").unwrap().count, 5);
        assert_eq!(Options::default().settle(7545.0, "podcast").unwrap().count, 26);
        // A gaming stream is wanted a clip for every two minutes: the 26-minute Kai stream 14, a short stream the fewest, a long one the most; a podcast is still
        // a clip for every five minutes.
        let kai = |content: &str| Options::default().settle(1563.0, content).unwrap().count;
        assert_eq!((kai("gaming"), kai("podcast")), (14, 6));
        assert_eq!(Options::default().settle(600.0, "gaming").unwrap().count, 5);
        assert_eq!(Options::default().settle(2160.0, "gaming").unwrap().count, 18);
        assert_eq!(Options { count: Some(3), ..Options::default() }.settle(1563.0, "gaming").unwrap().count, 3);
        assert_eq!(settled.categories.len(), 6);
        assert_eq!(
            Options::default().settle(360.0, "podcast").unwrap().count,
            5
        );
        let part = Options {
            from: Some(600.0),
            to: Some(1200.0),
            categories: vec![Category::Fail, Category::Funny, Category::Fail],
            ..Options::default()
        };
        let settled = part.settle(7545.0, "gaming").unwrap();
        assert_eq!(
            (settled.count, settled.categories),
            (5, vec![Category::Funny, Category::Fail])
        );
        for bad in [
            Options {
                length: Some((60.0, 20.0)),
                ..Options::default()
            },
            Options {
                count: Some(0),
                ..Options::default()
            },
            Options {
                from: Some(500.0),
                to: Some(100.0),
                ..Options::default()
            },
        ] {
            assert_eq!(
                Problem::of(&bad.settle(1000.0, "gaming").unwrap_err()).code,
                Code::BadInput
            );
        }
        assert_eq!(Category::parse("Hot take").unwrap(), Category::HotTake);
        assert_eq!(
            Problem::of(&Category::parse("sad").unwrap_err()).code,
            Code::BadInput
        );
    }

    #[test]
    fn a_bad_option_is_found_before_the_model_is_asked_anything() {
        let (folder, model) = (scratch("picks-bad-option"), Fake::default());
        let options = Options {
            count: Some(0),
            ..Options::default()
        };
        let problem =
            Problem::of(&pick(&folder, &info(6), &talk(6), &model, &options).unwrap_err());
        assert_eq!(problem.code, Code::BadInput);
        assert_eq!(model.calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn the_kind_of_video_is_asked_once_and_remembered() {
        let folder = scratch("picks-kind");
        let (info, transcript, model, meter) =
            (info(6), talk(6), Fake::default(), usage::Meter::default());
        assert_eq!(
            kind_of_video(&folder, &info, &transcript, &model, None, &meter).unwrap(),
            "gaming"
        );
        assert_eq!(
            kind_of_video(&folder, &info, &transcript, &model, None, &meter).unwrap(),
            "gaming"
        );
        assert_eq!(meter.this_run().0, 1);
        // Another video in the same folder (a new transcript) is asked about again.
        let longer = talk(7);
        kind_of_video(&folder, &info, &longer, &model, None, &meter).unwrap();
        assert_eq!(meter.this_run().0, 2);
    }

    #[test]
    fn every_request_is_logged_for_the_video_even_those_that_failed() {
        let (home, folder) = (scratch("picks-home-log"), scratch("picks-folder-log"));
        let model = Fake::failing_on(2);
        let meter = usage::Meter::default();
        let (info, transcript) = (info(40), talk(40));
        let settled = old_range(&Options::default()).settle(info.duration, "gaming").unwrap();
        let job = run::Job {
            chapters: &Chapters::default(),
            folder: &folder,
            home: &home,
            info: &info,
            transcript: &transcript,
            moments: &[],
            scores: &[],
            settled,
            provider: &model,
            tiers: None,
            early: false,
            meter: &meter,
            cancel: &Cancel::default(),
            gaming: Default::default(),
        };
        assert!(make(&job, &mut |_| {}).is_err());
        meter.save(&folder).unwrap();
        let (calls, seconds) = total_usage(&folder);
        assert!(calls >= 2 && seconds >= 0.0);
        assert_eq!(
            usage::saved(&folder)
                .calls
                .iter()
                .filter(|call| !call.answered)
                .count(),
            1
        );
        // A later run adds to the log.
        let again = usage::Meter::default();
        again
            .step(&Fake::default(), "ranking")
            .ask_json("What kind of video", &json!({}), &AskOptions::default())
            .unwrap();
        again.save(&folder).unwrap();
        assert_eq!(total_usage(&folder).0, calls + 1);
    }
    #[test]
    fn picks_and_answers_saved_before_the_opening_was_recorded_still_read() {
        // A pick as an earlier method saved it: no hook type, share reason or nudge.
        let old = json!({
            "first": 3, "last": 9, "start": 10.0, "end": 40.0, "category": "funny",
            "scores": {"hook": 7, "moment": 7, "stands_alone": 7, "energy": 7, "share": 7},
            "total": 7.0, "title": "T", "reason": "R", "punchlines": [], "keywords": [],
            "risky": false, "opening_note": null
        });
        let pick: Pick = serde_json::from_value(old).unwrap();
        assert_eq!(
            (pick.hook_type, pick.share_reason.as_str(), pick.nudge),
            (None, "", 0.0)
        );
        assert_eq!((pick.early_energy, pick.peak_at), (None, None));
        // The same for what the model said about one window.
        let candidate: Candidate = serde_json::from_value(json!({
            "first": 1, "last": 3, "category": "fail",
            "scores": {"hook": 1, "moment": 2, "stands_alone": 3, "energy": 4, "share": 5},
            "title": "T", "reason": "R", "sponsor_or_intro": false, "risky": false
        }))
        .unwrap();
        assert_eq!(
            (candidate.hook_type, candidate.share_reason.as_str()),
            (None, "")
        );
        // And one made now keeps its names as written in the files.
        let now = serde_json::to_value(Pick {
            hook_type: Some(HookType::BoldClaim),
            ..pick
        })
        .unwrap();
        assert_eq!(now["hook_type"], "bold_claim");
        assert_eq!(
            serde_json::from_value::<Pick>(now).unwrap().hook_type,
            Some(HookType::BoldClaim)
        );
    }

    #[test]
    fn every_hook_type_the_model_may_name_has_a_name_that_reads_back() {
        for hook in HookType::ALL {
            let said: HookType = serde_json::from_value(json!(hook.name())).unwrap();
            assert_eq!(said, hook);
        }
        assert!(serde_json::from_value::<HookType>(json!("greeting")).is_err());
    }

    #[test]
    fn a_podcast_looks_for_both_lengths_unless_told_and_a_range_or_a_game_looks_for_none() {
        let both = Options::default().settle(3600.0, "podcast").unwrap();
        assert_eq!(both.lengths, LengthKind::ALL);
        assert_eq!((both.shortest, both.longest), (10.0, 60.0));
        // Twelve clips: four shorts and eight longs.
        assert_eq!(
            (
                both.count,
                both.quota(LengthKind::Short),
                both.quota(LengthKind::Long)
            ),
            (12, 4, 8)
        );
        let odd = Settled {
            count: 5,
            ..both.clone()
        };
        assert_eq!(
            (odd.quota(LengthKind::Short), odd.quota(LengthKind::Long)),
            (2, 3)
        );
        // One clip is a long one; two are one of each; the shorts are about a third.
        let quotas = |count: usize| {
            let settled = Settled { count, ..both.clone() };
            (settled.quota(LengthKind::Short), settled.quota(LengthKind::Long))
        };
        assert_eq!((quotas(1), quotas(2), quotas(3), quotas(9)), ((0, 1), (1, 1), (1, 2), (3, 6)));

        let short = Options {
            lengths: vec![LengthKind::Short],
            ..Options::default()
        }
        .settle(3600.0, "podcast")
        .unwrap();
        assert_eq!(
            (
                short.lengths.clone(),
                short.shortest,
                short.longest,
                short.quota(LengthKind::Short)
            ),
            (vec![LengthKind::Short], 10.0, 30.0, 12)
        );
        assert_eq!(short.range(Some(LengthKind::Short)), (10.0, 30.0));

        let range = Options {
            length: Some((20.0, 40.0)),
            ..Options::default()
        }
        .settle(3600.0, "podcast")
        .unwrap();
        assert_eq!(
            (range.lengths.is_empty(), range.shortest, range.longest),
            (true, 20.0, 40.0)
        );
        let game = Options::default().settle(3600.0, "gaming").unwrap();
        assert_eq!(
            (game.lengths.is_empty(), game.shortest, game.longest),
            (true, 10.0, 60.0)
        );
        assert_eq!(LengthKind::parse("Short").unwrap(), LengthKind::Short);
        assert_eq!(
            Problem::of(&LengthKind::parse("medium").unwrap_err()).code,
            Code::BadInput
        );
    }

    #[test]
    fn picks_saved_before_the_lengths_were_looked_for_separately_say_so() {
        let (home, folder) = (
            scratch("picks-home-lengths"),
            scratch("picks-folder-lengths"),
        );
        let (picks, _) = picked(&folder, &home, 6, &Fake::default(), &Options::default()).unwrap();
        assert!(picks.lengths_known());
        let mut old = serde_json::to_value(&picks).unwrap();
        old["made_from"]["model"]["method"] = json!(5);
        old["made_from"]["model"]["settled"]
            .as_object_mut()
            .unwrap()
            .remove("lengths");
        old.as_object_mut().unwrap().remove("chosen");
        let old: Picks = serde_json::from_value(old).unwrap();
        assert!(!old.lengths_known());
        assert_eq!(old.best().len(), picks.best().len());
    }

    #[test]
    fn what_a_video_without_chapters_saves_is_what_it_saved_before_chapters_were_read() {
        let basis = ModelBasis {
            method: 1,
            video: Identity::new(&info(10), &talk(10)),
            moments: Vec::new(),
            settled: Options::default().settle(600.0, "podcast").unwrap(),
            prompt: String::new(),
            chapters: Vec::new(),
            recipe: String::new(),
        };
        assert!(!serde_json::to_string(&basis).unwrap().contains("chapters"));
        let older: ModelBasis = serde_json::from_str(&serde_json::to_string(&basis).unwrap()).unwrap();
        assert_eq!(older, basis);
        // With chapters the model was asked something else, so what it said before is not reused.
        let chaptered = ModelBasis { chapters: vec![(0, "Intro".into())], ..basis.clone() };
        assert_ne!(chaptered, basis);
    }
}
