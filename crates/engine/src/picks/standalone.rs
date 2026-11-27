//! Whether a clip stands on its own. A viewer sees only the clip: nothing said before it, nothing after it, and they have never seen the
//! show. Word rules cannot know whether its first line points at something that was left out ("yeh", "woh", "isne" with nothing to point
//! to, an answer whose question is missing), whether the thought it opens is closed where it stops, or whether it delivers what its
//! title promises. One request asks the model about every clip at once. For each clip it reads the clip with about 40 seconds before it
//! and 40 seconds after it, and a menu: the sentences the clip may start on instead (earlier ones) and end on instead (earlier or later),
//! built by the rules of [`super::checks`] (a sentence that opens well, a real end at a pause, the clip's own
//! chapter and voice, a length the clip may have). The model picks from the menu, so it cannot name a start or an end that is not allowed.
//!
//! It answers with its reasons first and its choices after: the start that makes the clip understandable (the smallest move back: the
//! host's short question that is being answered, else the sentence that introduces the subject), an end at which the thought is closed
//! and the promise kept, and a new title when the clip says less than the old one promised. A clip that cannot be made to stand alone
//! within the longest a clip may go to is thrown out, and the next best takes its place. A clip normally is 60 seconds at most; it goes up
//! to 90 only when that is the one way to make it understandable, and never to fill the time (both limits are data of the opening rules).
//!
//! A reply that is missing or makes no sense leaves the clip as the checks left it.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::chapters::Chapters;
use super::checks::{end_fault, move_start, plural, punctuated, same_voice, start_fault, thought_ends_after, Draft, Dropped, NEAR};
use super::settings::Opening;
use super::{LengthKind, Settled};
use crate::chat::chips::short;
use crate::clips::around_sentences;
use crate::speech::{Sentence, Word};

/// Changes when what the model is asked changes, so that answers saved for the old question are not used for the new one.
pub const METHOD: u32 = 7;
/// How many sentences of the end of the clip may be chosen as an end, and how many seconds before and after the clip the model reads.
const TAIL: usize = 6;
const SHOWN_SECONDS: f64 = 40.0;
const MOST_SHOWN: usize = 16;
/// The most clips asked about in one request: the best of them when there are more.
pub const MOST_CHECKED: usize = 100;
/// The most characters of a sentence that the model reads, and of a title it writes.
const SENTENCE_CHARS: usize = 420;
const TITLE_CHARS: usize = 70;
/// A pause this long, in seconds, is shown to the model.
const SHOWN_PAUSE: f64 = 1.0;

/// What the model said about one clip: its reasons, then its choices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    /// What a stranger makes of the clip's first lines as they are, and what they are left asking. Said first, so that the lines before the
    /// clip (which the model also reads) do not fill the gaps for it.
    #[serde(default)]
    pub stranger: String,
    /// What in the opening lines points outside the clip, and which start answers it.
    pub opening: String,
    /// Whether the thought the clip opens is closed where it ends, and which end closes it.
    pub closing: String,
    /// Whether the clip delivers what the title promises.
    pub promise: String,
    /// The sentence (counted from 1 over the whole transcript) the clip should start on; 0 keeps its start.
    pub start: usize,
    /// The sentence the clip should end on; 0 keeps its end.
    pub end: usize,
    /// The title to put instead when the clip does not deliver the old one; empty keeps it.
    pub title: String,
    /// With those choices: a stranger understands the first lines (who, what and which are all answered inside the clip).
    #[serde(default)]
    pub start_clear: bool,
    /// With those choices: the thought the clip opens is closed where it ends.
    #[serde(default)]
    pub end_closed: bool,
    /// With those choices and the new title when there is one: the clip delivers what its title promises.
    #[serde(default)]
    pub delivers: bool,
}

/// What the model said about the clips it was asked about, kept with the clips (as first and last sentence) so that a run that asks again
/// about the same clips reuses it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub method: u32,
    pub clips: Vec<(usize, usize)>,
    pub verdicts: Vec<Option<Verdict>>,
}

/// What the check works on.
pub struct Check<'a> {
    pub sentences: &'a [Sentence],
    pub words: &'a [Word],
    pub talkers: &'a [Option<u32>],
    pub rules: &'a Opening,
    pub chapters: &'a Chapters,
    pub settled: &'a Settled,
    pub language: &'a str,
    /// The last sentence of the show's own cold open (0 when there is none): a clip does not start in it.
    pub cold_open: usize,
}

/// The lengths a clip may have, in seconds.
struct Limits {
    floor: f64,
    /// The usual longest.
    normal: f64,
    /// The longest, to make a clip understandable.
    most: f64,
}

/// What the model reads about one clip, and the starts and ends it may name.
struct Window {
    /// The sentences shown.
    from: usize,
    to: usize,
    starts: Vec<usize>,
    ends: Vec<usize>,
}

impl Check<'_> {
    /// The clips to ask about: all of them, or the best `MOST_CHECKED` by `total`. In the order of the drafts.
    pub fn asked(&self, drafts: &[Draft], total: impl Fn(&Draft) -> f32) -> Vec<usize> {
        let mut order: Vec<usize> = (0..drafts.len()).collect();
        if order.len() > MOST_CHECKED {
            order.sort_by(|a, b| total(&drafts[*b]).total_cmp(&total(&drafts[*a])));
            order.truncate(MOST_CHECKED);
            order.sort_unstable();
        }
        order
    }

    /// The lengths `draft` may have. Both kinds of clip looked for: the long kind's usual longest, and the longest it may go to for context.
    /// A range of the person's own, or shorts only, is kept to as it is. A clip that already runs past its length (an end that finished a
    /// point was allowed to) may not get longer than that.
    fn limits(&self, draft: &Draft) -> Limits {
        let (floor, longest) = self.settled.range(draft.length_kind);
        let (normal, most) = if self.settled.lengths.contains(&LengthKind::Long) {
            (self.rules.normal_longest, self.rules.context_longest.max(self.rules.normal_longest))
        } else {
            (longest, longest)
        };
        let length = self.sentences[draft.last - 1].end - self.sentences[draft.first - 1].start;
        Limits { floor, normal: normal.max(length), most: most.max(length) }
    }

    fn window(&self, draft: &Draft) -> Window {
        let sentences = self.sentences;
        let start = sentences[draft.first - 1].start;
        let end = sentences[draft.last - 1].end;
        let limits = self.limits(draft);
        let fence_first = self.chapters.fence(sentences, draft.first).map_or(1, |(first, _)| first);
        let fence_last = self.chapters.fence(sentences, draft.last).map_or(sentences.len(), |(_, last)| last);
        let punctuated = punctuated(sentences);
        // The sentences before the clip it may start on: as far back as is read, as its chapter, the show's cold open and a break of more than a
        // few seconds allow, and as long as the clip may be. The earliest is the smallest move that is not needed, so all are offered.
        let mut starts = Vec::new();
        let mut from = draft.first;
        let mut reached = start;
        for number in (fence_first.max(self.cold_open + 1)..draft.first).rev().take(MOST_SHOWN) {
            let before = &sentences[number - 1];
            if start - before.start > SHOWN_SECONDS || reached - before.end > NEAR {
                break;
            }
            from = number;
            reached = before.start;
            if end - before.start <= limits.most && start_fault(self.rules, sentences, number).is_none() {
                starts.push(number);
            }
        }
        starts.reverse();
        let allowed = |number: usize| {
            let length = sentences[number - 1].end - start;
            length >= limits.floor
                && length <= limits.most
                && number <= fence_last
                && same_voice(sentences, self.talkers, draft.first, number)
                && end_fault(self.rules, sentences, (self.talkers, draft.first), number, punctuated).is_none()
                && thought_ends_after(sentences, self.talkers, number, fence_last)
        };
        let from_end = draft.last.saturating_sub(TAIL - 1).max(draft.first);
        let mut ends: Vec<usize> = (from_end..draft.last).filter(|number| allowed(*number)).collect();
        // What follows, as far as the model reads; a silence of more than a few seconds is a break the clip is not stretched over.
        let following = around_sentences(sentences, (draft.first, draft.last), (start, end), 0, MOST_SHOWN);
        let mut to = draft.last;
        let mut reachable = true;
        let mut before = end;
        for near in following.after.iter().take_while(|near| near.by <= SHOWN_SECONDS) {
            reachable = reachable && near.start - before <= NEAR;
            before = near.end;
            to = near.number;
            if reachable && allowed(near.number) {
                ends.push(near.number);
            }
        }
        Window { from, to, starts, ends }
    }

    /// Who says sentence `number`: a letter, `?` when not known.
    fn voice(&self, number: usize) -> String {
        self.talkers.get(number - 1).copied().flatten().map_or(String::from("?"), |id| ((b'A' + (id % 26) as u8) as char).to_string())
    }

    /// The request: for each clip its title, the lines before it, the clip, the lines after it, and where it may start and end instead.
    pub fn prompt(&self, drafts: &[&Draft]) -> String {
        let sentences = self.sentences;
        let mut text = format!(
            "Here are {} clips. Each is a short vertical video cut out of a long conversation, to be posted on Instagram. A viewer sees ONLY the clip: nothing said before it, nothing said after it, \
             and they have never seen the show, the host or the guest. For each clip you get its title (what it promises the viewer), then PART 1: the clip's own lines and nothing else, exactly as the viewer gets them, and then PART 2: the transcript from about 40 seconds before the clip to about 40 seconds after it. \
             Lines are numbered; [A], [B] are who is talking (? when not known); a pause of a second or more is shown; chapter headings mark a change of topic. \
             The clip starts at the line marked \">> CLIP STARTS\" and ends at the line marked \"<< CLIP ENDS\". A line marked S (with the clip's length in seconds if it started there) is a line the clip may start on instead; \
             a line marked E (with its length) is a line it may end on instead. You can only choose among the marked lines.\n\n\
             Your job is to make every clip STAND ALONE, with the least change. Think each of these through in words first, then choose:\n\
             1. THE START. Judge it from PART 1 alone, line by line from the first line, as the viewer does, as if PART 2 did not exist: what a stranger can work out is only what the clip's own lines say (PART 2 is there only so that you can pick a better start). \
             Does anything in the first lines point at something that is not in the clip: \"woh\", \"yeh\", \"isne\", \"usne\", \"that\", \"this\", \"it\", \"they\" with nothing to point to; a name or topic that was never introduced, or a subject the clip never names; \
             an answer whose question is missing; a \"second point\" with no first; a \"then\" or \"so\" that continues something unseen? If so, choose the earliest-needed start: the smallest move back that makes the clip understandable. \
             The host's question that the guest is answering is usually the right start when it is short; otherwise the sentence that introduces the subject. Do not move back for chit-chat, and not further than needed. \
             After you choose, read the clip again from the chosen line: if its first line still leaves a stranger asking \"which?\", \"who?\" or \"what?\", go earlier still, and when no marked start fixes it say works false. \
             If the first line carries its own meaning (a strong claim, a question, a command that the viewer follows without anything before it), keep the start: a clip that opens on a strong line is better than one that opens on set-up the viewer can do without.\n\
             2. THE END, held to a strict standard, judged on PART 1. The thought the clip opened must be CLOSED inside the clip, and it must stop on the point, the answer or the punchline, not while the speaker is still building to it. \
             Not closed: a question or claim whose answer comes after the cut; a story before its ending; a list that is clearly going on; \"the reason is\", \"because\", \"toh\" with the reason missing; \
             the first item of several; the other person's remark (\"wow\", \"right?\", a short question) instead of the speaker's own point. Choose the first marked end at which it is closed. \
             Keep the end when it already closes the thought; do not move it for the sake of moving.\n\
             3. THE TITLE. Whatever the title promises (a number of things, an explanation, an answer, a name, a story) must be delivered by the clip with the start and end you choose. \
             When it is not, first see whether another marked start or end delivers it; otherwise write a new title from what the clip actually says (hooky, short, honest, never promising more than the clip says). \
             Keep the language of the title; a Hindi or Hinglish title is written in Roman letters, never in Devanagari.\n\
             If the clip cannot be made to stand alone with the marked starts and ends (or needs more than the longest length shown for a clip), say false for start_clear, end_closed or delivers, whichever it fails: the clip is then thrown away and a better one takes its place. \
             A clip is normally at most {:.0} seconds; a start or an end that makes it longer than that is allowed only when no shorter choice makes the clip understandable (it is then at most {:.0} seconds). \
             Never make a clip longer to fill the time: the shortest clip that stands alone is the best.\n\n\
             Reply for every clip, by its id, with these fields in this order: \"stranger\": what a stranger who has seen only the clip's first three lines, exactly as they are now, understands, and what they would be left asking (\"which five years?\", \"who is she?\", \"what question is this the answer to?\"); \"opening\": what in the opening lines points outside the clip (quote the words), and which marked start you choose and why, or that the start is clear; \
             \"closing\": whether the thought is closed where the clip ends, and which marked end closes it; \"promise\": what the title promises and whether the clip delivers it; \
             then \"start\": the number of the S line the clip should start on, or 0 to keep its start; \"end\": the number of the E line it should end on, or 0 to keep its end; \
             \"title\": the new title, or \"\" to keep the old one; then, judging the clip with those choices as a viewer who sees only the clip: \"start_clear\": true only when its first lines are understood from inside the clip (who, what and which are answered; not \"the subject is not named but the next line answers it\" unless the first line is itself a hook that makes sense); \"end_closed\": true only when the thought is closed where it ends; \"delivers\": true only when the clip gives what the title promises (with your new title, if you wrote one).\n",
            drafts.len(),
            self.rules.normal_longest,
            self.rules.context_longest,
        );
        if self.language == crate::speech::hindi::HINDI {
            text.push_str(
                "The speech is Hindi or Hinglish written in Roman letters. A Hindi sentence ends on its verb, and speakers tell a point in long run-on sentences, giving the answer or the conclusion in the sentence after (\"toh\", \"isliye\", \"matlab\", \"yaani\"): a clip that stops before it is not closed. \
                 \"Yeh\", \"woh\", \"isne\", \"usne\", \"iska\", \"uska\" at the start need something to point to in the clip.\n",
            );
        }
        for (index, draft) in drafts.iter().enumerate() {
            let window = self.window(draft);
            let (start, end) = (sentences[draft.first - 1].start, sentences[draft.last - 1].end);
            text.push_str(&format!("\n--- id {}: title \"{}\" ({:.0} seconds)\nPART 1, the clip alone (all a viewer gets):\n", index + 1, draft.title, end - start));
            for number in draft.first..=draft.last {
                text.push_str(&format!("[{}] {}\n", self.voice(number), short(sentences[number - 1].text.trim(), SENTENCE_CHARS)));
            }
            text.push_str("PART 2, the same clip in its surroundings (numbered, with the lines it may start and end on instead):\n");
            let mut in_chapter = None;
            for number in window.from..=window.to {
                let sentence = &sentences[number - 1];
                let now = self.chapters.of_sentence(sentence);
                if now != in_chapter {
                    text.extend(self.chapters.heading(now));
                    in_chapter = now;
                }
                if number > window.from && sentence.start - sentences[number - 2].end >= SHOWN_PAUSE {
                    text.push_str(&format!("   (pause of {:.1} seconds)\n", sentence.start - sentences[number - 2].end));
                }
                let mark = if window.starts.contains(&number) {
                    format!("S({:.0}s)", end - sentence.start)
                } else if window.ends.contains(&number) {
                    format!("E({:.0}s)", sentence.end - start)
                } else {
                    String::new()
                };
                let voice = self.voice(number);
                let cut = match number {
                    n if n == draft.first => "   >> CLIP STARTS",
                    n if n == draft.last => "   << CLIP ENDS",
                    _ => "",
                };
                text.push_str(&format!("{mark:<7} {number} [{voice}] {}{cut}\n", short(sentence.text.trim(), SENTENCE_CHARS)));
            }
            if window.ends.is_empty() && window.starts.is_empty() {
                text.push_str("(no line is marked for this clip)\n");
            }
        }
        text
    }

    /// The clips that go on: the model's verdicts (one for each clip in `asked`, a position of `drafts`) applied to `drafts`. A clip the model
    /// said nothing useful about stays as it is. One that cannot be made to stand alone, or whose chosen start and end together are longer than a
    /// clip may be, is thrown out. Otherwise it starts and ends where the model chose among the lines that were offered, and has the new title.
    pub fn apply(&self, drafts: Vec<Draft>, asked: &[usize], verdicts: &[Option<Verdict>], dropped: &mut Dropped) -> Vec<Draft> {
        drafts
            .into_iter()
            .enumerate()
            .filter_map(|(at, mut draft)| {
                let Some(verdict) = asked.iter().position(|asked| *asked == at).and_then(|slot| verdicts.get(slot)).and_then(Option::as_ref) else {
                    return Some(draft);
                };
                let title = new_title(&verdict.title, &draft.title);
                if !(verdict.start_clear && verdict.end_closed && (verdict.delivers || title.is_some())) {
                    dropped.not_standalone += 1;
                    return None;
                }
                let window = self.window(&draft);
                let limits = self.limits(&draft);
                // A start or an end that is not one of those the model was offered (or is the clip's own) is no answer: the clip keeps its own.
                let first = Some(verdict.start).filter(|start| window.starts.contains(start)).unwrap_or(draft.first);
                let last = Some(verdict.end).filter(|end| window.ends.contains(end)).unwrap_or(draft.last);
                let length = self.sentences[last - 1].end - self.sentences[first - 1].start;
                if length > limits.most {
                    dropped.not_standalone += 1;
                    return None;
                }
                let mut notes = Vec::new();
                if first != draft.first {
                    let moved = draft.first - first;
                    notes.push(format!("the start was moved back {moved} sentence{} so that the clip stands alone: {}", plural(moved), verdict.opening.trim()));
                    move_start(&mut draft, first, self.rules, self.sentences, self.words, self.chapters);
                }
                if last != draft.last {
                    let (later, moved) = (last > draft.last, last.abs_diff(draft.last));
                    notes.push(format!(
                        "the end was moved {moved} sentence{} {} because the thought was not closed there: {}",
                        plural(moved),
                        if later { "later" } else { "earlier" },
                        verdict.closing.trim()
                    ));
                    draft.last = last;
                    draft.dangling_end = false;
                    draft.ends_on_reply = false;
                }
                if length > limits.normal {
                    notes.push(format!("the clip runs {length:.0} seconds, past the usual {:.0}, because it cannot be understood without that", self.rules.normal_longest));
                }
                if length > self.settled.range(draft.length_kind).1 && self.settled.lengths.contains(&LengthKind::Long) {
                    draft.length_kind = Some(LengthKind::Long);
                }
                if let Some(title) = title {
                    notes.push(format!("the title \"{}\" was rewritten because the clip did not deliver it: {}", draft.title, verdict.promise.trim()));
                    draft.title = title;
                }
                if !notes.is_empty() {
                    let note = notes.join("; ");
                    draft.note = Some(draft.note.map_or(note.clone(), |said| format!("{said}; {note}")));
                }
                Some(draft)
            })
            .collect()
    }
}

/// The title the model wrote, when it is one to use: not empty, not the old one, not too long, and in Roman letters (never Devanagari).
fn new_title(said: &str, old: &str) -> Option<String> {
    let title = said.trim().trim_matches(['"', '\u{201c}', '\u{201d}']).trim();
    let devanagari = title.chars().any(|letter| ('\u{0900}'..='\u{097F}').contains(&letter));
    (!title.is_empty() && title.chars().count() <= TITLE_CHARS && !devanagari && !title.eq_ignore_ascii_case(old.trim())).then(|| title.to_string())
}

/// The reply's shape: one verdict for each clip, by id. The reasons come first, so that they are thought out before the choices are made.
pub fn schema(clips: usize) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clips"],
        "properties": {"clips": {"type": "array", "maxItems": clips, "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "stranger", "opening", "closing", "promise", "start", "end", "title", "start_clear", "end_closed", "delivers"],
            "properties": {
                "id": {"type": "integer", "minimum": 1, "maximum": clips},
                "stranger": {"type": "string", "minLength": 1, "maxLength": 300},
                "opening": {"type": "string", "minLength": 1, "maxLength": 300},
                "closing": {"type": "string", "minLength": 1, "maxLength": 300},
                "promise": {"type": "string", "minLength": 1, "maxLength": 300},
                "start": {"type": "integer", "minimum": 0},
                "end": {"type": "integer", "minimum": 0},
                "title": {"type": "string", "maxLength": 120},
                "start_clear": {"type": "boolean"},
                "end_closed": {"type": "boolean"},
                "delivers": {"type": "boolean"}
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

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::picks::{Category, Scores};

    /// An opening rule set with the usual dangling words and reply words.
    pub(in crate::picks) fn rules() -> Opening {
        Opening {
            never_start_with: Vec::new(),
            needs_a_name: ["it", "that", "yeh"].map(String::from).to_vec(),
            fewest_words: 2,
            look_ahead: 4,
            hook_penalty: 3,
            lead_in: Vec::new(),
            needs_setup: Vec::new(),
            dangling_end: ["and", "because", "the"].map(String::from).to_vec(),
            dangling_fragment: Vec::new(),
            ends_on_own_question: false,
            quote_markers: Vec::new(),
            command_starts: Vec::new(),
            empty_questions: Vec::new(),
            reply_words: ["yeah", "right", "exactly"].map(String::from).to_vec(),
            normal_longest: 60.0,
            context_longest: 90.0,
        }
    }

    /// Sentences of five seconds with a pause of a second after each, so that every end is at a pause. Sentence `n` starts at 6(n-1).
    pub(in crate::picks) fn talk(texts: &[String]) -> Vec<Sentence> {
        texts
            .iter()
            .enumerate()
            .map(|(at, text)| Sentence { text: text.clone(), start: at as f64 * 6.0, end: at as f64 * 6.0 + 5.0, first_word: 0, word_count: 1 })
            .collect()
    }

    pub(in crate::picks) fn lines(count: usize) -> Vec<String> {
        (1..=count).map(|number| format!("Point number {number} is made here.")).collect()
    }

    pub(in crate::picks) fn draft(first: usize, last: usize) -> Draft {
        Draft {
            first,
            last,
            category: Category::Funny,
            scores: Scores { hook: 5, moment: 5, stands_alone: 5, energy: 5, share: 5 },
            title: "A clip".into(),
            reason: "It is good.".into(),
            hook_type: None,
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            punchlines: Vec::new(),
            keywords: Vec::new(),
            risky: false,
            chapter: None,
            dangling_end: false,
            opens_on_filler: false,
            ends_on_reply: false,
            on_topic: None,
            nudge: 0.0,
            adjustments: Vec::new(),
            early_energy: None,
            peak_at: None,
            penalty: 0,
            note: None,
        }
    }

    pub(in crate::picks) fn settled() -> Settled {
        Settled {
            instruction: None,
            categories: Category::ALL.to_vec(),
            lengths: Vec::new(),
            shortest: 10.0,
            longest: 60.0,
            count: 5,
            from: 0.0,
            to: 1000.0,
            content_type: "podcast".into(),
        }
    }

    /// Both kinds of clip looked for: a clip normally is up to 60 seconds, and goes to 90 to stand alone.
    fn both() -> Settled {
        Settled { lengths: LengthKind::ALL.to_vec(), ..settled() }
    }

    /// A verdict that moves the start to `start` and the end to `end` (0 keeps), and says the clip stands alone.
    pub(in crate::picks) fn says(start: usize, end: usize) -> Option<Verdict> {
        Some(Verdict { stranger: "asks which".into(), opening: "yeh points at nothing".into(), closing: "the answer comes after".into(), promise: "the title says more".into(), start, end, title: String::new(), start_clear: true, end_closed: true, delivers: true })
    }

    fn broken() -> Option<Verdict> {
        Some(Verdict { start_clear: false, ..says(0, 0).unwrap() })
    }

    pub(in crate::picks) fn check<'a>(sentences: &'a [Sentence], talkers: &'a [Option<u32>], rules: &'a Opening, chapters: &'a Chapters, settled: &'a Settled) -> Check<'a> {
        Check { sentences, words: &[], talkers, rules, chapters, settled, language: "en", cold_open: 0 }
    }

    fn applied(settled: &Settled, sentences: &[Sentence], chapters: &Chapters, drafts: Vec<Draft>, verdicts: &[Option<Verdict>]) -> (Vec<Draft>, Dropped) {
        let rules = rules();
        let asked: Vec<usize> = (0..drafts.len()).collect();
        let mut dropped = Dropped::default();
        let kept = check(sentences, &[], &rules, chapters, settled).apply(drafts, &asked, verdicts, &mut dropped);
        (kept, dropped)
    }

    fn window_of(settled: &Settled, sentences: &[Sentence], chapters: &Chapters, talkers: &[Option<u32>], draft: &Draft) -> (Vec<usize>, Vec<usize>) {
        let rules = rules();
        let window = check(sentences, talkers, &rules, chapters, settled).window(draft);
        (window.starts, window.ends)
    }

    #[test]
    fn the_start_menu_has_the_sentences_before_the_clip_that_may_start_it_within_the_length_a_clip_may_have() {
        let mut texts = lines(30);
        texts[12] = "It was a long time ago.".into();
        texts[14] = "Is that so?".into();
        texts[16] = "Yeah.".into();
        let sentences = talk(&texts);
        let (settled, none) = (both(), Chapters::default());
        // The clip 18-24 is 41 seconds long. 40 seconds before it are the sentences 12-17 (sentence 12 starts at 66 s, the clip at 102 s).
        let (starts, _) = window_of(&settled, &sentences, &none, &[], &draft(18, 24));
        // 13 would start "It" before a name; 17 is a reply; the others start a thought after a pause.
        assert_eq!(starts, [12, 14, 15, 16]);
        // A clip of 53 seconds may be 90 at most: 37 seconds more is six sentences back, and the menu stops where the 40 seconds read stop.
        let (starts, _) = window_of(&settled, &sentences, &none, &[], &draft(18, 26));
        assert_eq!(starts.first(), Some(&12));
        // Shorts only: a clip does not go past 30 seconds, so there is no start that makes it longer.
        let shorts = Settled { lengths: vec![LengthKind::Short], longest: 30.0, ..settled.clone() };
        assert_eq!(window_of(&shorts, &sentences, &none, &[], &draft(18, 20)).0, [16]);
    }

    #[test]
    fn a_sentence_that_follows_the_one_before_with_no_pause_is_still_a_start() {
        // Sentences of five seconds that run into each other: the cut falls at the first word of a sentence, so each may open the clip.
        let sentences: Vec<Sentence> = lines(30).into_iter().enumerate().map(|(at, text)| Sentence { text, start: at as f64 * 5.0, end: at as f64 * 5.0 + 5.0, first_word: 0, word_count: 1 }).collect();
        let (starts, _) = window_of(&both(), &sentences, &Chapters::default(), &[], &draft(18, 24));
        assert_eq!(starts, [10, 11, 12, 13, 14, 15, 16, 17]);
    }

    #[test]
    fn a_start_is_not_offered_across_a_change_of_chapter_a_cold_open_or_a_long_silence() {
        let sentences = talk(&lines(30));
        let settled = both();
        // The chapter of the clip begins at 90 s (sentence 16 starts at 90).
        let chapters = Chapters::new(&[crate::intake::Chapter { start: 0.0, end: 90.0, title: "One".into() }, crate::intake::Chapter { start: 90.0, end: 400.0, title: "Two".into() }]);
        let (starts, _) = window_of(&settled, &sentences, &chapters, &[], &draft(18, 22));
        assert_eq!(starts, [16, 17]);
        // The show's teaser ends at sentence 16: the clip may not start in it.
        let rules = rules();
        let none = Chapters::default();
        let mut check = check(&sentences, &[], &rules, &none, &settled);
        check.cold_open = 16;
        assert_eq!(check.window(&draft(18, 22)).starts, [17]);
        // A break of 10 seconds between 15 and 16 is not bridged.
        let mut gap = talk(&lines(30));
        for sentence in gap.iter_mut().skip(15) {
            sentence.start += 10.0;
            sentence.end += 10.0;
        }
        let (starts, _) = window_of(&settled, &gap, &none, &[], &draft(18, 22));
        assert_eq!(starts, [16, 17]);
    }

    #[test]
    fn a_clip_whose_start_points_outside_it_starts_where_the_model_chose_among_the_offered_lines() {
        let sentences = talk(&lines(30));
        let (settled, none) = (both(), Chapters::default());
        // 18-23 is 35 seconds; the menu has 14-17 (it starts 40 s before at the earliest). 15 is chosen: 35 + 18 = 53 seconds.
        let (kept, dropped) = applied(&settled, &sentences, &none, vec![draft(18, 23), draft(18, 23), draft(18, 23)], &[says(15, 0), says(3, 0), says(18, 0)]);
        assert_eq!(kept.iter().map(|draft| (draft.first, draft.last)).collect::<Vec<_>>(), [(15, 23), (18, 23), (18, 23)]);
        assert_eq!(dropped.total(), 0);
        let note = kept[0].note.as_deref().unwrap();
        assert!(note.contains("moved back 3 sentences") && note.contains("yeh points at nothing"), "{note}");
        // A start that was not offered, or is the clip's own, changes nothing.
        assert!(kept[1].note.is_none() && kept[2].note.is_none());
    }

    #[test]
    fn a_clip_may_go_past_sixty_seconds_only_to_stand_alone_and_never_past_ninety() {
        let sentences = talk(&lines(40));
        let (settled, none) = (both(), Chapters::default());
        // 20-29 is 59 seconds. Starting at 17 makes it 77 s and at 15 it makes it 89 s: allowed; with an end 2 sentences later it is 101 s: thrown out.
        let (kept, dropped) = applied(&settled, &sentences, &none, vec![draft(20, 29), draft(20, 29), draft(20, 29)], &[says(17, 0), says(15, 0), says(15, 31)]);
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert_eq!(dropped.not_standalone, 1);
        let seconds: Vec<f64> = kept.iter().map(|draft| talk(&lines(40))[draft.last - 1].end - talk(&lines(40))[draft.first - 1].start).collect();
        assert_eq!(seconds, [77.0, 89.0]);
        assert!(kept[0].note.as_deref().unwrap().contains("runs 77 seconds, past the usual 60"));
        assert_eq!(kept[0].length_kind, Some(LengthKind::Long));
        // A range the person chose is kept to: no clip goes past it.
        let range = Settled { shortest: 20.0, longest: 60.0, ..self::settled() };
        let (starts, _) = window_of(&range, &sentences, &none, &[], &draft(20, 29));
        assert!(starts.is_empty(), "{starts:?}");
        // The limits are data: with 75 as the longest a clip may go to, 77 s is out.
        let rules = Opening { context_longest: 75.0, ..rules() };
        let check = Check { rules: &rules, ..check(&sentences, &[], &rules, &none, &settled) };
        assert_eq!(check.window(&draft(20, 29)).starts.iter().filter(|start| **start < 18).count(), 0);
    }

    #[test]
    fn a_clip_that_cannot_stand_alone_is_thrown_out_and_the_others_stay() {
        let sentences = talk(&lines(30));
        let (settled, none) = (both(), Chapters::default());
        let (kept, dropped) = applied(&settled, &sentences, &none, vec![draft(5, 11), draft(15, 21), draft(22, 28)], &[broken(), says(0, 0), None]);
        assert_eq!(kept.iter().map(|draft| draft.first).collect::<Vec<_>>(), [15, 22]);
        assert_eq!((dropped.not_standalone, dropped.total()), (1, 1));
        // Any one of the three that fails throws the clip out: a thought left open, a title that is not delivered and has no better one.
        let open = Some(Verdict { end_closed: false, ..says(0, 0).unwrap() });
        let untrue = Some(Verdict { delivers: false, ..says(0, 0).unwrap() });
        let rewritten = Some(Verdict { delivers: false, title: "What the clip says".into(), ..says(0, 0).unwrap() });
        let devanagari = Some(Verdict { delivers: false, title: "\u{0905}\u{0917}\u{0932}\u{0947}".into(), ..says(0, 0).unwrap() });
        let (kept, dropped) = applied(&settled, &sentences, &none, vec![draft(5, 11), draft(5, 11), draft(5, 11), draft(5, 11)], &[open, untrue, rewritten, devanagari]);
        assert_eq!(kept.iter().map(|draft| draft.title.as_str()).collect::<Vec<_>>(), ["What the clip says"]);
        assert_eq!(dropped.not_standalone, 3);
    }

    #[test]
    fn the_end_is_held_to_the_same_menu_and_a_later_end_is_taken_only_when_it_is_offered() {
        let mut texts = lines(30);
        texts[9] = "Why is that?".into();
        texts[10] = "Yeah.".into();
        let sentences = talk(&texts);
        let (settled, none) = (both(), Chapters::default());
        // 1-8 is 47 seconds: 9 is 53 s; 10 asks a question and 11 is a reply; 12 (71 s) and 13 (77 s) are past 60 but within 90.
        let (_, ends) = window_of(&settled, &sentences, &none, &[], &draft(1, 8));
        assert_eq!(ends, [3, 4, 5, 6, 7, 9, 12, 13, 14]);
        // A model that names the question changes nothing; one that names 9 ends there.
        let (kept, _) = applied(&settled, &sentences, &none, vec![draft(1, 8), draft(1, 8), draft(1, 8)], &[says(0, 10), says(0, 9), says(0, 7)]);
        assert_eq!(kept.iter().map(|draft| draft.last).collect::<Vec<_>>(), [8, 9, 7]);
        assert!(kept[1].note.as_deref().unwrap().contains("moved 1 sentence later") && kept[1].note.as_deref().unwrap().contains("the answer comes after"));
        // The stricter end: a thought that needs the next sentence is followed past 60 s to its close.
        let (kept, _) = applied(&settled, &sentences, &none, vec![draft(1, 8)], &[says(0, 13)]);
        assert_eq!(kept[0].last, 13);
        assert!(kept[0].note.as_deref().unwrap().contains("runs 77 seconds"));
    }

    #[test]
    fn an_end_is_never_offered_across_a_chapter_or_on_the_hosts_line_or_past_the_longest() {
        let sentences = talk(&lines(40));
        let settled = Settled { lengths: Vec::new(), ..settled() };
        let none = Chapters::default();
        // The guest (0) talks; the host (1) says sentence 9.
        let talkers: Vec<Option<u32>> = (1..=40).map(|number| Some(u32::from(number == 9))).collect();
        let (_, ends) = window_of(&settled, &sentences, &none, &talkers, &draft(1, 8));
        assert!(!ends.contains(&9) && ends.contains(&7), "{ends:?}");
        // With a range of the person's own (60 s) nothing is longer than that.
        let (_, ends) = window_of(&settled, &sentences, &none, &[], &draft(1, 9));
        assert_eq!(ends.last(), Some(&10));
        let chapters = Chapters::new(&[crate::intake::Chapter { start: 0.0, end: 50.0, title: "One".into() }, crate::intake::Chapter { start: 50.0, end: 400.0, title: "Two".into() }]);
        let (_, ends) = window_of(&both(), &sentences, &chapters, &[], &draft(1, 8));
        assert_eq!(ends.last(), Some(&9));
    }

    #[test]
    fn a_title_the_clip_does_not_deliver_is_rewritten_and_never_in_devanagari() {
        let sentences = talk(&lines(30));
        let (settled, none) = (both(), Chapters::default());
        let titled = |title: &str| Some(Verdict { title: title.into(), ..says(0, 0).unwrap() });
        let (kept, _) = applied(
            &settled,
            &sentences,
            &none,
            vec![draft(5, 11), draft(5, 11), draft(5, 11), draft(5, 11), draft(5, 11)],
            &[titled("Agle paanch saal: bimari ka ilaaj aur space"), titled("\u{0905}\u{0917}\u{0932}\u{0947} \u{092a}\u{093e}\u{0901}\u{091a} \u{0938}\u{093e}\u{0932}"), titled("a clip"), titled(""), titled(&"x".repeat(90))],
        );
        let titles: Vec<&str> = kept.iter().map(|draft| draft.title.as_str()).collect();
        assert_eq!(titles, ["Agle paanch saal: bimari ka ilaaj aur space", "A clip", "A clip", "A clip", "A clip"]);
        let note = kept[0].note.as_deref().unwrap();
        assert!(note.contains("was rewritten") && note.contains("the title says more"), "{note}");
        assert!(kept[1].note.is_none());
    }

    #[test]
    fn an_answer_that_is_missing_or_makes_no_sense_leaves_the_clips_as_they_were() {
        assert_eq!(verdicts(&json!({"clips": "nothing"}), 2), [None, None]);
        assert_eq!(verdicts(&json!({}), 1), [None]);
        let said = |id: u64| json!({"id": id, "stranger": "w", "opening": "x", "closing": "y", "promise": "z", "start": 0, "end": 9, "title": "", "start_clear": true, "end_closed": true, "delivers": true});
        let found = verdicts(&json!({"clips": [said(2), said(7), said(0)]}), 2);
        assert_eq!(found[0], None);
        assert_eq!(found[1].as_ref().map(|verdict| verdict.end), Some(9));
        let sentences = talk(&lines(30));
        let (kept, dropped) = applied(&both(), &sentences, &Chapters::default(), vec![draft(1, 8), draft(1, 8)], &found);
        assert_eq!(kept.iter().map(|draft| draft.last).collect::<Vec<_>>(), [8, 9]);
        assert_eq!(dropped.total(), 0);
        // What the reply must look like: the reasons come before the choices.
        assert!(crate::model::schema::check(&schema(2), &json!({"clips": [said(1)]})).is_ok());
        assert!(crate::model::schema::check(&schema(2), &json!({"clips": [said(3)]})).is_err());
        let required = schema(1)["properties"]["clips"]["items"]["required"].clone();
        assert_eq!(required, json!(["id", "stranger", "opening", "closing", "promise", "start", "end", "title", "start_clear", "end_closed", "delivers"]));
    }

    #[test]
    fn the_model_reads_what_comes_before_and_after_who_talks_and_where_it_may_start_and_end() {
        let sentences = talk(&lines(40));
        // The guest (A) talks, and the host (B) says sentence 16.
        let talkers: Vec<Option<u32>> = (1..=40).map(|number| Some(u32::from(number == 16))).collect();
        let (rules, settled, none) = (rules(), both(), Chapters::default());
        let check = Check { language: "hi", ..check(&sentences, &talkers, &rules, &none, &settled) };
        let text = check.prompt(&[&draft(18, 24)]);
        // 40 seconds before the clip (sentence 12 starts at 66 s, the clip at 102 s), the clip, and 40 seconds after it (sentence 24 ends 143 s).
        assert!(text.contains(" 12 [A] Point number 12") && !text.contains(" 11 [A]"), "{text}");
        assert!(text.contains("18 [A] Point number 18 is made here.   >> CLIP STARTS") && text.contains("24 [A] Point number 24 is made here.   << CLIP ENDS"), "{text}");
        assert!(text.contains("30 [A]") && !text.contains(" 31 [A]"), "{text}");
        // The marks carry the length the clip would have; the host's line is no start of the answer's voice? It is: a host's question is the usual start.
        assert!(text.contains("S(") && text.contains("E("), "{text}");
        assert!(text.contains("16 [B]") && text.contains("Hindi") && text.contains("title \"A clip\""), "{text}");
        assert!(text.contains("at most 60 seconds") || text.contains("at most 60"), "{text}");
        // The clip is also given alone, first, with no numbers and nothing around it, as the viewer gets it.
        let alone = text.split("PART 1, the clip alone").nth(1).unwrap().split("PART 2").next().unwrap();
        assert!(alone.contains("[A] Point number 18 is made here.\n[A] Point number 19") && !alone.contains("17") && !alone.contains("25 ["), "{alone}");
    }
}
