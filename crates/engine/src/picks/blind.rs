//! The blind viewer test: the measuring stick for whether a clip stands on its own. It is a tool of the replay and eval path, not something
//! a run for a person does.
//!
//! A model is given ONLY a clip's own words (who says each line, nothing before or after, and not the title) and asked, as a person
//! scrolling Instagram who has never seen the podcast: what is this about; is anything in the first lines unclear because it points at
//! something that is not in the clip; does the clip reach a conclusion, an answer or a punchline, or stop while a thought is open; and,
//! shown the title afterwards, does the clip deliver what the title promises. Every answer comes with the exact words that are the
//! problem. The answers of one video are asked in one request, and kept in a file by what was asked, so that a clip that was tested is
//! not tested again.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::chat::chips::short;
use crate::model::{self, AskOptions, ModelProvider};
use crate::paths;
use crate::speech::Sentence;

/// Changes when what the model is asked changes, so that answers saved for the old question are not used for the new one.
pub const METHOD: u32 = 2;
/// The most clips asked about in one request.
const MOST_AT_ONCE: usize = 40;
const SENTENCE_CHARS: usize = 420;

/// A clip as the blind viewer gets it.
#[derive(Debug, Clone, PartialEq)]
pub struct Clip {
    pub first: usize,
    pub last: usize,
    pub title: String,
    /// Who says each line (a letter, `?` when not known) and what is said.
    pub lines: Vec<(char, String)>,
}

impl Clip {
    /// The clip made of sentences `first..=last` (numbered from 1), with who says them.
    pub fn of(sentences: &[Sentence], talkers: &[Option<u32>], first: usize, last: usize, title: &str) -> Self {
        let lines = (first..=last)
            .map(|number| {
                let voice = talkers.get(number - 1).copied().flatten().map_or('?', |id| (b'A' + (id % 26) as u8) as char);
                (voice, sentences[number - 1].text.trim().to_string())
            })
            .collect();
        Self { first, last, title: title.trim().to_string(), lines }
    }

    /// What identifies what the model was asked about this clip.
    fn key(&self) -> String {
        let mut hash = Sha256::new();
        for (voice, text) in &self.lines {
            hash.update(format!("{voice}{text}\n"));
        }
        hash.update(self.title.as_bytes());
        hash.finalize().iter().take(8).map(|byte| format!("{byte:02x}")).collect()
    }
}

/// What the blind viewer said about one clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub about: String,
    /// Something in the first lines points at what is not in the clip.
    pub unclear_start: bool,
    pub start_words: String,
    /// The clip stops while a thought is still open.
    pub open_ending: bool,
    pub end_words: String,
    /// The clip does what its title promises.
    pub title_delivered: bool,
    pub title_gap: String,
}

/// The verdicts kept for a video, by what was asked.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    method: u32,
    verdicts: BTreeMap<String, Verdict>,
}

/// The request for `clips`: their words without the title, then the title for each.
pub fn prompt(clips: &[&Clip]) -> String {
    let mut text = format!(
        "You are a person scrolling Instagram who has never seen this podcast and knows nothing about it: not the show, the host, the guest or the topic. \
         Below are {} clips, each a short video cut out of a long conversation. For each one you get ONLY the words of the clip, with a letter for who says each line (? when not known). \
         Nothing before the clip and nothing after it is available to you, so judge only from the words on the page and never fill a gap with what you guess the conversation was about.\n\n\
         For every clip answer, in this order, thinking about the words of the clip only:\n\
         1. \"about\": what is this clip about, in one short line, as the viewer would describe it.\n\
         2. \"unclear_start\": true when anything in the first lines is unclear because it refers to something that is not in the clip: a pronoun or a word like woh, yeh, ye, isne, usne, that, this, it, they with nothing in the clip to point to; \
         a name or topic that was never introduced, or a subject the clip never names (you can follow the words but cannot tell what is being talked about, who is talking or what they are talking from); an answer whose question is missing; a \"second point\" with no first; a \"then\" or \"so\" that continues something unseen. \
         \"start_words\": the exact words of the clip that are the problem, copied from it, or \"\" when the start is clear. A viewer who can follow the start without outside knowledge means false.\n\
         3. \"open_ending\": true when the clip stops while a thought is still open: a question left without its answer, a story without its ending, a list that is clearly going on, a \"because\" or \"the reason is\" with the reason missing, a build-up with no payoff. \
         false when it reaches a conclusion, an answer or a punchline (a speaker's own rhetorical question that closes the point counts as a punchline). \"end_words\": the exact last words that show it, copied from the clip, or \"\".\n\
         4. After the clip you get its title. \"title_delivered\": true when the clip delivers what the title promises, false when the title promises something the clip does not say. \"title_gap\": what is promised but not delivered, or \"\".\n\
         Be a strict viewer: say what you really could not follow. Do not mark a start unclear for a lead-in word alone (\"so\", \"okay\") when the sentence itself makes sense.\n",
        clips.len()
    );
    if clips.iter().any(|clip| clip.lines.iter().any(|(_, line)| line.split_whitespace().any(is_hindi_word))) {
        text.push_str("Some of the speech is Hindi or Hinglish written in Roman letters; read it as a Hindi speaker would.\n");
    }
    for (index, clip) in clips.iter().enumerate() {
        text.push_str(&format!("\n--- clip {}\n", index + 1));
        for (voice, line) in &clip.lines {
            text.push_str(&format!("[{voice}] {}\n", short(line, SENTENCE_CHARS)));
        }
        text.push_str(&format!("(Title shown after you read it: \"{}\")\n", clip.title));
    }
    text
}

fn is_hindi_word(word: &str) -> bool {
    matches!(word.trim_matches(|letter: char| !letter.is_alphanumeric()).to_lowercase().as_str(), "hai" | "hain" | "toh" | "ki" | "nahi" | "kya" | "aur")
}

/// The reply's shape: one verdict for each clip, by id.
pub fn schema(clips: usize) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clips"],
        "properties": {"clips": {"type": "array", "maxItems": clips, "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "about", "unclear_start", "start_words", "open_ending", "end_words", "title_delivered", "title_gap"],
            "properties": {
                "id": {"type": "integer", "minimum": 1, "maximum": clips},
                "about": {"type": "string", "maxLength": 200},
                "unclear_start": {"type": "boolean"},
                "start_words": {"type": "string", "maxLength": 200},
                "open_ending": {"type": "boolean"},
                "end_words": {"type": "string", "maxLength": 200},
                "title_delivered": {"type": "boolean"},
                "title_gap": {"type": "string", "maxLength": 200}
            }
        }}}
    })
}

/// The verdict for each of `clips` clips from a reply that matches [`schema`]: `None` for one the reply leaves out.
pub fn verdicts(reply: &Value, clips: usize) -> Vec<Option<Verdict>> {
    #[derive(Deserialize)]
    struct Answer {
        id: usize,
        #[serde(flatten)]
        verdict: Verdict,
    }
    let mut found: Vec<Option<Verdict>> = vec![None; clips];
    let answers: Vec<Answer> = serde_json::from_value(reply.get("clips").cloned().unwrap_or(Value::Null)).unwrap_or_default();
    for answer in answers {
        if let Some(slot) = answer.id.checked_sub(1).and_then(|index| found.get_mut(index)) {
            *slot = Some(answer.verdict);
        }
    }
    found
}

/// The verdict of each clip, in order. Those already kept in `cache` are not asked again; the others go to the model, `MOST_AT_ONCE` in a
/// request, and are kept as soon as they are answered. `None` for a clip the model left out.
pub fn test(provider: &dyn ModelProvider, cache: &Path, clips: &[Clip]) -> Result<Vec<Option<Verdict>>> {
    let mut saved = paths::read_json::<Saved>(cache).filter(|saved| saved.method == METHOD).unwrap_or(Saved { method: METHOD, ..Saved::default() });
    let missing: Vec<&Clip> = clips.iter().filter(|clip| !saved.verdicts.contains_key(&clip.key())).collect();
    for batch in missing.chunks(MOST_AT_ONCE) {
        let reply = model::ask_json(provider, &prompt(batch), &schema(batch.len()), &AskOptions::default())?;
        for (clip, verdict) in batch.iter().zip(verdicts(&reply, batch.len())) {
            if let Some(verdict) = verdict {
                saved.verdicts.insert(clip.key(), verdict);
            }
        }
        paths::write_atomic(cache, &serde_json::to_string_pretty(&saved)?)?;
    }
    Ok(clips.iter().map(|clip| saved.verdicts.get(&clip.key()).cloned()).collect())
}

/// How many clips of each kind of fault there were, for a video or a language.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct Counts {
    pub clips: usize,
    pub tested: usize,
    pub unclear_start: usize,
    pub open_ending: usize,
    pub title_not_delivered: usize,
    /// A clip with at least one of the three.
    pub any_fault: usize,
}

impl Counts {
    pub fn add(&mut self, verdict: Option<&Verdict>) {
        self.clips += 1;
        let Some(verdict) = verdict else { return };
        self.tested += 1;
        self.unclear_start += usize::from(verdict.unclear_start);
        self.open_ending += usize::from(verdict.open_ending);
        self.title_not_delivered += usize::from(!verdict.title_delivered);
        self.any_fault += usize::from(verdict.unclear_start || verdict.open_ending || !verdict.title_delivered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::scratch;

    fn sentences() -> Vec<Sentence> {
        ["Why did it fail?", "Because it never had a plan.", "That was the whole story.", "Next topic is money."]
            .iter()
            .enumerate()
            .map(|(at, text)| Sentence { text: text.to_string(), start: at as f64 * 6.0, end: at as f64 * 6.0 + 5.0, first_word: 0, word_count: 1 })
            .collect()
    }

    #[test]
    fn the_viewer_gets_only_the_words_of_the_clip_and_the_title_after_them() {
        let talkers = [Some(1), Some(0), Some(0), Some(0)];
        let clip = Clip::of(&sentences(), &talkers, 2, 3, "How it failed");
        let text = prompt(&[&clip]);
        assert!(text.contains("[A] Because it never had a plan.\n[A] That was the whole story."), "{text}");
        assert!(!text.contains("Why did it fail") && !text.contains("Next topic"), "{text}");
        let (words, title) = (text.find("never had a plan").unwrap(), text.find("How it failed").unwrap());
        assert!(words < title);
        // The host is another letter than the guest.
        assert_eq!(Clip::of(&sentences(), &talkers, 1, 2, "x").lines.iter().map(|(who, _)| *who).collect::<String>(), "BA");
    }

    #[test]
    fn what_the_viewer_said_is_read_by_clip_and_a_reply_that_makes_no_sense_is_ignored() {
        let said = |id: u64| json!({"id": id, "about": "a", "unclear_start": true, "start_words": "Because", "open_ending": false, "end_words": "", "title_delivered": false, "title_gap": "the money"});
        let reply = json!({"clips": [said(2), said(9)]});
        let found = verdicts(&reply, 2);
        assert!(found[0].is_none() && found[1].as_ref().is_some_and(|verdict| verdict.unclear_start));
        assert_eq!(verdicts(&json!({"clips": 3}), 2), [None, None]);
        assert!(model::schema::check(&schema(2), &json!({"clips": [said(1)]})).is_ok());
        assert!(model::schema::check(&schema(2), &json!({"clips": [said(3)]})).is_err());
        let mut counts = Counts::default();
        counts.add(found[1].as_ref());
        counts.add(None);
        assert_eq!((counts.clips, counts.tested, counts.unclear_start, counts.title_not_delivered, counts.any_fault), (2, 1, 1, 1, 1));
    }

    #[test]
    fn a_clip_that_was_tested_is_not_tested_again() {
        #[derive(Default)]
        struct Blind(std::sync::atomic::AtomicUsize);
        impl ModelProvider for Blind {
            fn id(&self) -> &str {
                "blind"
            }
            fn label(&self) -> &str {
                "Blind"
            }
            fn status(&self) -> crate::model::ProviderStatus {
                unreachable!()
            }
            fn ask_json(&self, prompt: &str, _schema: &Value, _options: &AskOptions) -> Result<Value> {
                self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let count = prompt.matches("--- clip").count();
                let clips: Vec<Value> = (1..=count)
                    .map(|id| json!({"id": id, "about": "x", "unclear_start": false, "start_words": "", "open_ending": true, "end_words": "plan", "title_delivered": true, "title_gap": ""}))
                    .collect();
                Ok(json!({"clips": clips}))
            }
        }
        let folder = scratch("blind");
        let cache = folder.join("blind.json");
        let sentences = sentences();
        let one = Clip::of(&sentences, &[], 1, 2, "One");
        let two = Clip::of(&sentences, &[], 2, 3, "Two");
        let model = Blind::default();
        let first = test(&model, &cache, &[one.clone()]).unwrap();
        assert!(first[0].as_ref().is_some_and(|verdict| verdict.open_ending));
        // Asking for both asks only about the new one; asking again asks nothing.
        test(&model, &cache, &[one.clone(), two.clone()]).unwrap();
        assert_eq!(model.0.load(std::sync::atomic::Ordering::SeqCst), 2);
        test(&model, &cache, &[two, one]).unwrap();
        assert_eq!(model.0.load(std::sync::atomic::Ordering::SeqCst), 2);
    }
}
