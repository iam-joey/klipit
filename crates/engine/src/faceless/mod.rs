//! A video from a typed idea (`docs/phase3-faceless.md`): a script ([`script`]), a voice that reads it ([`voice`]), a picture for each line
//! ([`pictures`]) and the video made of them ([`render`]). Every text is judged ([`safety`]) before it is used, and nothing is asked of a paid
//! service that could take the job past the money it may spend ([`Purse`]).

pub mod pictures;
pub mod render;
pub mod safety;
pub mod script;
pub mod voice;

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::{self, openrouter, untrusted, AskOptions, ModelProvider};
use crate::picks::budget;
use crate::picks::usage::{self, Meter};
use crate::problem::{Code, Problem};

/// The script of a job, in its folder (`docs/phase3-faceless.md`).
pub const SCRIPT_FILE: &str = "script.json";
/// The largest script there is.
pub const MOST_SCRIPT_BYTES: usize = 64 * 1024;
/// The fewest lines of a script.
pub const LEAST_LINES: usize = 3;
/// The most lines of any script: a picture and a spoken file are made for each.
pub const MOST_LINES: usize = 15;
/// The most pictures drawn for any script, retries included.
pub const MOST_PICTURES: usize = 20;
pub const MOST_TITLE: usize = 100;
pub const MOST_TEXT: usize = 200;
pub const MOST_SAY: usize = 300;
pub const MOST_PICTURE: usize = 400;

/// The model that judges and fills in, unless the operator names another.
const SMALL_MODEL: &str = "anthropic/claude-haiku-5.5";
/// A price to set aside for a model whose price is not known.
const UNPRICED_USD: f64 = 0.02;

/// What the API allows a video of one length (`start_job`'s `faceless`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Spec {
    /// "en", "hi" or "hinglish".
    pub language: String,
    pub seconds: u32,
    pub max_lines: usize,
    pub max_words: usize,
    pub max_chars: usize,
    /// A script job: what the video is about, in the person's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idea: Option<String>,
    /// A video job: where its approved script is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub script_key: Option<String>,
}

impl Spec {
    /// Pictures that may be drawn for this length, retries included.
    pub fn most_pictures(&self) -> usize {
        let most = match self.seconds {
            0..=30 => 11,
            31..=45 => 16,
            _ => MOST_PICTURES,
        };
        most.min(self.max_lines + 5)
    }

    /// Whether the limits are ones a job can have.
    pub fn sound(&self) -> bool {
        matches!(self.language.as_str(), "en" | "hi" | "hinglish")
            && (1..=90).contains(&self.seconds)
            && (LEAST_LINES..=MOST_LINES).contains(&self.max_lines)
            && (1..=400).contains(&self.max_words)
            && (1..=3000).contains(&self.max_chars)
            && self.idea.as_ref().is_none_or(|idea| (3..=300).contains(&idea.chars().count()))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Line {
    /// What the caption shows, in Roman letters.
    pub text: String,
    /// What the voice reads, in the language's own letters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub say: Option<String>,
    /// What is drawn, in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Script {
    pub title: String,
    pub lines: Vec<Line>,
}

/// A text as it is kept: one line, with nothing in it that cannot be seen.
pub fn tidy(text: &str) -> String {
    let seen: String = untrusted::visible(text).chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    seen.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether there is something to see or say in it.
fn says_something(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

impl Script {
    /// Every text of it as it is kept ([`tidy`]); an empty `say` or `picture` is none.
    pub fn tidied(mut self) -> Script {
        self.title = tidy(&self.title);
        for line in &mut self.lines {
            line.text = tidy(&line.text);
            for other in [&mut line.say, &mut line.picture] {
                *other = other.as_deref().map(tidy).filter(|text| says_something(text));
            }
        }
        self
    }

    /// Words and characters in all, counting the longer of `text` and `say` of each line.
    pub fn size(&self) -> (usize, usize) {
        self.lines.iter().fold((0, 0), |(words, chars), line| {
            let say = line.say.as_deref().unwrap_or("");
            let count = |text: &str| (text.split_whitespace().count(), text.chars().count());
            let ((text_words, text_chars), (say_words, say_chars)) = (count(&line.text), count(say));
            (words + text_words.max(say_words), chars + text_chars.max(say_chars))
        })
    }

    /// What is wrong with it for `spec`, if anything.
    pub fn wrong(&self, spec: &Spec) -> Option<String> {
        if !says_something(&self.title) || self.title.chars().count() > MOST_TITLE {
            return Some(format!("the title must be 1 to {MOST_TITLE} characters"));
        }
        if !(LEAST_LINES..=spec.max_lines).contains(&self.lines.len()) {
            return Some(format!("there must be {LEAST_LINES} to {} lines, not {}", spec.max_lines, self.lines.len()));
        }
        let long = |text: &Option<String>, most: usize| text.as_ref().is_some_and(|text| text.chars().count() > most);
        if self.lines.iter().any(|line| !says_something(&line.text) || line.text.chars().count() > MOST_TEXT || long(&line.say, MOST_SAY) || long(&line.picture, MOST_PICTURE)) {
            return Some(format!("each line has a text of 1 to {MOST_TEXT} characters, a say of at most {MOST_SAY} and a picture of at most {MOST_PICTURE}"));
        }
        let mut seen = HashSet::new();
        if !self.lines.iter().all(|line| seen.insert(line.text.to_lowercase())) {
            return Some("two lines say the same".into());
        }
        let (words, chars) = self.size();
        (words > spec.max_words || chars > spec.max_chars)
            .then(|| format!("it has {words} words and {chars} characters, and may have {} and {}", spec.max_words, spec.max_chars))
    }

    /// The script in `bytes`, as the API or the script step wrote it; one that does not fit `spec` is refused.
    pub fn read(bytes: &[u8], spec: &Spec) -> Result<Script> {
        let broken = |why: String| Problem::new(Code::BadInput, "The script of this video cannot be used.").fix("Write a new script.").detail(why);
        if bytes.len() > MOST_SCRIPT_BYTES {
            return Err(broken("it is too large".into()).into());
        }
        let script: Script = serde_json::from_slice(bytes).map_err(|error| broken(error.to_string()))?;
        let script = script.tidied();
        match script.wrong(spec) {
            Some(why) => Err(broken(why).into()),
            None => Ok(script),
        }
    }
}

/// What the job may still spend, in dollars. Nothing is started whose worst price is more than what is left.
#[derive(Debug, Clone, Copy)]
pub struct Purse {
    left: f64,
}

impl Purse {
    pub fn new(usd: f64) -> Purse {
        Purse { left: if usd.is_finite() { usd.max(0.0) } else { 0.0 } }
    }

    pub fn left(&self) -> f64 {
        self.left
    }

    /// Fails when `usd` is more than is left.
    pub fn afford(&self, usd: f64) -> Result<()> {
        // (A hair of room for adding up fractions of cents.)
        if usd <= self.left + 1e-9 {
            return Ok(());
        }
        Err(Problem::new(Code::SpendLimit, "This video reached the most that may be spent on it.").detail(format!("it needs ${usd:.4} and ${:.4} is left", self.left)).into())
    }

    pub fn spend(&mut self, usd: f64) {
        if usd.is_finite() && usd > 0.0 {
            self.left = (self.left - usd).max(0.0);
        }
    }
}

/// What the requests saved in `folder` have cost.
fn spent_in(folder: &Path) -> f64 {
    usage::saved(folder).calls.iter().filter_map(|call| call.usage.as_ref()?.cost_usd).filter(|usd| usd.is_finite() && *usd > 0.0).sum()
}

/// The model setting of a job: who is asked, and where what is used is counted.
pub struct Asker<'a> {
    folder: &'a Path,
    provider: Box<dyn ModelProvider>,
    meter: Meter,
}

/// One question.
pub(crate) struct Question<'a> {
    pub step: &'a str,
    /// The model on OpenRouter, and the variable the operator may name another in.
    pub model: (&'a str, &'a str),
    pub system: &'a str,
    pub text: String,
    pub schema: &'a Value,
    pub most_tokens: u32,
}

impl<'a> Asker<'a> {
    /// `provider` is what is asked; what it uses is counted in `folder`, as for every job.
    pub fn new(folder: &'a Path, provider: impl FnOnce() -> Result<Box<dyn ModelProvider>>) -> Result<Asker<'a>> {
        let provider = provider()?;
        if model::heuristic::is_offline(provider.as_ref()) {
            return Err(Problem::new(Code::NotInstalled, "Making a video from an idea needs an AI model, and none is set up.").into());
        }
        std::fs::create_dir_all(folder)?;
        Ok(Asker { folder, provider, meter: Meter::for_job(folder, None) })
    }

    /// Asks once, if the worst it can cost is in `purse`, and takes what it did cost out of it.
    pub(crate) fn ask(&self, question: Question, purse: &mut Purse) -> Result<Value> {
        let named = |variable: &str| std::env::var(variable).ok().filter(|named| !named.trim().is_empty());
        let model = (self.provider.id() == openrouter::ID).then(|| named(question.model.1).unwrap_or_else(|| question.model.0.into()));
        let options = AskOptions { system: Some(question.system.to_string()), model, effort: Some("low".into()), timeout: Duration::from_secs(90), most_tokens: Some(question.most_tokens), ..AskOptions::default() };
        if usage::paid(self.provider.id()) {
            let input = budget::input_tokens(&question.text, question.schema, &options);
            purse.afford(budget::worst(options.model.as_deref(), input, options.most_tokens).cost_usd.unwrap_or(UNPRICED_USD))?;
        }
        let before = spent_in(self.folder);
        let reply = self.meter.step(self.provider.as_ref(), question.step).ask_json(&question.text, question.schema, &options);
        purse.spend(spent_in(self.folder) - before);
        reply
    }

    /// Keeps what was used with the job. Also after a failure.
    pub fn save(&self) -> Result<()> {
        self.meter.save(self.folder)?;
        crate::costs::record(self.folder);
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn spec() -> Spec {
        Spec { language: "en".into(), seconds: 30, max_lines: 8, max_words: 85, max_chars: 600, idea: Some("why the sky is blue".into()), script_key: None }
    }

    pub(crate) fn script() -> Script {
        let line = |text: &str, picture: &str| Line { text: text.into(), say: None, picture: Some(picture.into()) };
        Script {
            title: "Why the sky is blue".into(),
            lines: vec![
                line("Have you ever asked why the sky is blue?", "a child looking up at a wide blue sky"),
                line("Sunlight holds every colour at once.", "a ray of light splitting into colours"),
                line("The air scatters the blue light the most.", "tiny air specks bouncing blue light around"),
                line("So blue reaches your eyes from everywhere.", "blue light falling on a green hill from all sides"),
            ],
        }
    }

    #[test]
    fn a_script_is_held_to_its_length() {
        let spec = spec();
        assert_eq!(script().wrong(&spec), None);
        let bytes = serde_json::to_vec(&script()).unwrap();
        assert_eq!(Script::read(&bytes, &spec).unwrap(), script());
        let broken = |change: fn(&mut Script)| {
            let mut script = script();
            change(&mut script);
            assert!(Script::read(&serde_json::to_vec(&script).unwrap(), &self::spec()).is_err(), "{script:?}");
        };
        broken(|script| script.lines.truncate(2));
        broken(|script| script.lines = (0..9).map(|n| Line { text: format!("line {n}"), say: None, picture: None }).collect());
        broken(|script| script.lines[0].text = "\u{200D}\u{200D}".into());
        broken(|script| script.lines[0].text = "x".repeat(201));
        broken(|script| script.lines[0].say = Some("y".repeat(301)));
        broken(|script| script.lines[0].picture = Some("z".repeat(401)));
        broken(|script| script.title = String::new());
        broken(|script| script.lines[1] = script.lines[0].clone());
        // The longer of the two counts: a short caption cannot hide a long speech.
        broken(|script| script.lines[0].say = Some("word ".repeat(70)));
        assert!(Script::read(&vec![b' '; MOST_SCRIPT_BYTES + 1], &spec).is_err());
    }

    #[test]
    fn nothing_past_the_purse() {
        let mut purse = Purse::new(0.1);
        purse.afford(0.1).unwrap();
        purse.spend(0.08);
        purse.spend(f64::NAN);
        assert!(purse.afford(0.01).is_ok());
        assert_eq!(Problem::of(&purse.afford(0.03).unwrap_err()).code, Code::SpendLimit);
        assert_eq!(Purse::new(f64::NAN).left(), 0.0);
        assert_eq!((spec().most_pictures(), Spec { seconds: 45, max_lines: 12, ..spec() }.most_pictures(), Spec { seconds: 60, max_lines: 15, ..spec() }.most_pictures()), (11, 16, 20));
    }
}
