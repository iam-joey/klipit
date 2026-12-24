//! Whether the thought is finished where a clip ends. Word rules cannot know: "...and that's how they won." ends a story, and so does
//! "...that's why it works." where the sentence after it gives the answer. One request asks the model about every clip at once, shown its
//! last sentences and what is said right after the cut, and the answer is applied only to ends that the checks of [`super::checks`]
//! accept: a real sentence end at a pause, in the clip's own chapter, in the clip's own voice, not a question, a reply or a host's line, and
//! within the clip's length. The model picks from those ends (they are marked in what it reads), so it cannot name one that is not allowed.
//!
//! A clip that is not finished and has no such end is thrown out. A reply that is missing or makes no sense leaves the clip as the checks
//! left it.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::chapters::Chapters;
use super::checks::{
    end_fault, plural, punctuated, same_voice, thought_ends_after, Draft, Dropped, NEAR,
};
use super::settings::Opening;
use super::Settled;
use crate::chat::chips::short;
use crate::clips::around_sentences;
use crate::speech::Sentence;

/// Changes when what the model is asked changes, so that answers saved for the old question are not used for the new one.
pub const METHOD: u32 = 2;
/// How many sentences of the end of the clip the model reads, and how many seconds of what follows.
const TAIL: usize = 6;
const FOLLOWING_SECONDS: f64 = 40.0;
const MOST_FOLLOWING: usize = 16;
/// The most clips asked about in one request: the best of them when there are more.
pub const MOST_CHECKED: usize = 100;
/// The most characters of a sentence that the model reads.
const SENTENCE_CHARS: usize = 420;
/// A pause this long, in seconds, is shown to the model.
const SHOWN_PAUSE: f64 = 1.0;

/// What the model said about one clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verdict {
    pub reason: String,
    pub finished: bool,
    /// When it is not finished: the sentence (counted from 1 over the whole transcript) the clip should end on; 0 when there is none.
    pub end: usize,
    /// Whether the thought really is complete at that sentence (the model may only be able to name the least bad one).
    pub there: bool,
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
    pub talkers: &'a [Option<u32>],
    pub rules: &'a Opening,
    pub chapters: &'a Chapters,
    pub settled: &'a Settled,
    pub language: &'a str,
}

/// What the model reads about one clip, and the ends it may name.
struct Window {
    /// The sentences shown: the end of the clip, and what follows it.
    from: usize,
    to: usize,
    /// The sentences the clip may end on instead.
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

    fn window(&self, draft: &Draft) -> Window {
        let sentences = self.sentences;
        let start = sentences[draft.first - 1].start;
        let end = sentences[draft.last - 1].end;
        let (floor, longest) = self.settled.range(draft.length_kind);
        // A clip that already runs past its length (an end that finished a point was allowed to) may not get longer.
        let cap = longest.max(end - start);
        let fence = self
            .chapters
            .fence(sentences, draft.last)
            .map_or(sentences.len(), |(_, last)| last);
        let punctuated = punctuated(sentences);
        let allowed = |number: usize| {
            let length = sentences[number - 1].end - start;
            length >= floor
                && length <= cap
                && number <= fence
                && same_voice(sentences, self.talkers, draft.first, number)
                && end_fault(
                    self.rules,
                    sentences,
                    (self.talkers, draft.first),
                    number,
                    punctuated,
                )
                .is_none()
                && thought_ends_after(sentences, self.talkers, number, fence)
        };
        let from = draft.last.saturating_sub(TAIL - 1).max(draft.first);
        let mut ends: Vec<usize> = (from..draft.last)
            .filter(|number| allowed(*number))
            .collect();
        // What follows, as far as the model reads; a silence of more than a few seconds is a break the clip is not stretched over.
        let following = around_sentences(
            sentences,
            (draft.first, draft.last),
            (start, end),
            0,
            MOST_FOLLOWING,
        );
        let mut to = draft.last;
        let mut reachable = true;
        let mut before = end;
        for near in following
            .after
            .iter()
            .take_while(|near| near.by <= FOLLOWING_SECONDS)
        {
            reachable = reachable && near.start - before <= NEAR;
            before = near.end;
            to = near.number;
            if reachable && allowed(near.number) {
                ends.push(near.number);
            }
        }
        Window { from, to, ends }
    }

    /// The request: for each clip its last sentences, what follows, and the sentences it may end on instead.
    pub fn prompt(&self, drafts: &[&Draft]) -> String {
        let sentences = self.sentences;
        let mut text = format!(
            "Here are {} clips. Each is a short video cut out of a long conversation. People watch the clip and it stops: whatever is said after the cut is never heard. \
             For each clip you get what it is about and how it opens, its last sentences with the line where it ends marked \"<< CLIP ENDS HERE\", and then what the conversation says next, so that you can see what the clip left out. \
             Lines are numbered; [A], [B] are who is talking (? when not known); a pause of a second or more is shown.\n\n\
             For each clip, decide whether the THOUGHT IS FINISHED at the cut: the clip has made the point it set out to make, answered the question it raised, or reached the conclusion or punchline of its story, \
             so that a viewer who sees only the clip does not wonder \"and then?\" or \"so what is the answer?\".\n\
             - NOT finished: the clip raised a question, a claim or a story and the answer, the conclusion, the reason or the punchline comes in the lines after the cut; or it stops on a build-up (\"the reason is\", a story before its ending, a list with more items to come, a question the speaker is about to answer).\n\
             - Finished: the point has landed, even if the speaker goes on to give more proof, examples or a related thought after it; the clip does not need all of that. A clip that ends on the speaker's own rhetorical question, left hanging as the closing punch, is finished. When in doubt, it is finished: say \"not finished\" only when a viewer would clearly miss something the clip promised.\n\
             - Also NOT finished: the clip ends on the other person's remark (the host's \"that's so good\", \"wow\", \"right?\", a short question or a reply) instead of on the speaker's own point; it should end before that remark.\n\
             - Judge the cut, not whether the clip is good or interesting.\n\n\
             Reply for every clip, by its id, with these fields in this order: \"reason\": one short line saying what the clip sets out to say and whether the cut leaves any of it unsaid (think it through here first); \
             \"finished\" (true or false); \"end\": when it is not finished, the number of the line it should end on instead, which must be one of the lines marked \u{2713} for that clip \
             (a later one when the answer, conclusion or punchline comes after the cut; an earlier one when the clip ran on past a clean finish or ends on the other person's remark). Take the first marked line at which the thought is complete, not the last. \
             Use 0 when finished is true, or when no marked line gives the thought a finish; \"end_finishes\": true only when the thought really is complete at the line you named in end, false when end is 0 or when even that line still leaves something promised unsaid (the clip is then thrown away).\n",
            drafts.len()
        );
        if self.language == crate::speech::hindi::HINDI {
            text.push_str(
                "The speech is Hindi or Hinglish written in Roman letters. A Hindi sentence ends on its verb, and speakers tell a point in long run-on sentences, giving the answer or the conclusion in the sentence after (\"toh\", \"isliye\", \"matlab\", \"yaani\"): a clip that stops before it is not finished.\n",
            );
        }
        for (index, draft) in drafts.iter().enumerate() {
            let window = self.window(draft);
            let seconds = sentences[draft.last - 1].end - sentences[draft.first - 1].start;
            text.push_str(&format!(
                "\n--- id {}: \"{}\" ({:.0} seconds). About: {}\n",
                index + 1,
                draft.title,
                seconds,
                short(draft.reason.trim(), SENTENCE_CHARS)
            ));
            let opens: Vec<&str> = (draft.first..=draft.last.min(draft.first + 1))
                .map(|number| sentences[number - 1].text.trim())
                .collect();
            text.push_str(&format!(
                "It opens: \"{}\"\n",
                short(&opens.join(" "), SENTENCE_CHARS)
            ));
            let mut in_chapter = None;
            for number in window.from..=window.to {
                let sentence = &sentences[number - 1];
                let now = self.chapters.of_sentence(sentence);
                if now != in_chapter {
                    // The chapter the end is in, and where the next one begins (a change of topic).
                    text.extend(self.chapters.heading(now));
                    in_chapter = now;
                }
                if number > window.from && sentence.start - sentences[number - 2].end >= SHOWN_PAUSE
                {
                    text.push_str(&format!(
                        "   (pause of {:.1} seconds)\n",
                        sentence.start - sentences[number - 2].end
                    ));
                }
                let mark = if window.ends.contains(&number) {
                    "\u{2713}"
                } else {
                    " "
                };
                let voice = self
                    .talkers
                    .get(number - 1)
                    .copied()
                    .flatten()
                    .map_or(String::from("?"), |id| {
                        ((b'A' + (id % 26) as u8) as char).to_string()
                    });
                let cut = if number == draft.last {
                    "   << CLIP ENDS HERE"
                } else {
                    ""
                };
                text.push_str(&format!(
                    "{mark} {number} [{voice}] {}{cut}\n",
                    short(sentence.text.trim(), SENTENCE_CHARS)
                ));
            }
            if window.ends.is_empty() {
                text.push_str("(no line is marked \u{2713} for this clip)\n");
            }
        }
        text
    }

    /// The clips that go on: the model's verdicts (one for each clip in `asked`, a position of `drafts`) applied to `drafts`. A clip that is
    /// finished, or that the model said nothing useful about, stays; one that is not finished moves to the end the model named, and is
    /// thrown out when none was named.
    pub fn apply(
        &self,
        drafts: Vec<Draft>,
        asked: &[usize],
        verdicts: &[Option<Verdict>],
        dropped: &mut Dropped,
    ) -> Vec<Draft> {
        drafts
            .into_iter()
            .enumerate()
            .filter_map(|(at, mut draft)| {
                let Some(verdict) = asked.iter().position(|asked| *asked == at).and_then(|slot| verdicts.get(slot)).and_then(Option::as_ref) else {
                    return Some(draft);
                };
                if verdict.finished {
                    return Some(draft);
                }
                if verdict.end == 0 || !verdict.there {
                    dropped.unfinished_end += 1;
                    return None;
                }
                // An end that is not one of those the model was offered (or is the clip's own) is no answer: the clip stays as it was.
                if verdict.end == draft.last || !self.window(&draft).ends.contains(&verdict.end) {
                    return Some(draft);
                }
                let (later, moved) = (verdict.end > draft.last, verdict.end.abs_diff(draft.last));
                let note = format!(
                    "the end was moved {moved} sentence{} {} because the thought was not finished there: {}",
                    plural(moved),
                    if later { "later" } else { "earlier" },
                    verdict.reason.trim()
                );
                draft.note = Some(draft.note.map_or(note.clone(), |said| format!("{said}; {note}")));
                draft.last = verdict.end;
                draft.dangling_end = false;
                draft.ends_on_reply = false;
                Some(draft)
            })
            .collect()
    }
}

/// The reply's shape: one verdict for each clip, by id. The reason comes first, so that it is thought out before the verdict is given.
pub fn schema(clips: usize) -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clips"],
        "properties": {"clips": {"type": "array", "maxItems": clips, "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "reason", "finished", "end", "end_finishes"],
            "properties": {
                "id": {"type": "integer", "minimum": 1, "maximum": clips},
                "reason": {"type": "string", "minLength": 1, "maxLength": 240},
                "finished": {"type": "boolean"},
                "end": {"type": "integer", "minimum": 0},
                "end_finishes": {"type": "boolean"}
            }
        }}}
    })
}

/// The verdict for each of `clips` clips from a reply that matches [`schema`]: `None` for one the reply leaves out.
pub fn verdicts(reply: &Value, clips: usize) -> Vec<Option<Verdict>> {
    #[derive(Deserialize)]
    struct Answer {
        id: usize,
        reason: String,
        finished: bool,
        end: usize,
        end_finishes: bool,
    }
    let mut found: Vec<Option<Verdict>> = vec![None; clips];
    let answers: Vec<Answer> =
        serde_json::from_value(reply.get("clips").cloned().unwrap_or(Value::Null))
            .unwrap_or_default();
    for answer in answers {
        if let Some(slot) = answer
            .id
            .checked_sub(1)
            .and_then(|index| found.get_mut(index))
        {
            *slot = Some(Verdict {
                reason: answer.reason,
                finished: answer.finished,
                end: answer.end,
                there: answer.end_finishes,
            });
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
            needs_a_name: Vec::new(),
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
        }
    }

    /// Sentences of five seconds with a pause of a second after each, so that every end is at a pause. Sentence `n` starts at 6(n-1).
    pub(in crate::picks) fn talk(texts: &[String]) -> Vec<Sentence> {
        texts
            .iter()
            .enumerate()
            .map(|(at, text)| Sentence {
                text: text.clone(),
                start: at as f64 * 6.0,
                end: at as f64 * 6.0 + 5.0,
                first_word: 0,
                word_count: 1,
            })
            .collect()
    }

    pub(in crate::picks) fn lines(count: usize) -> Vec<String> {
        (1..=count)
            .map(|number| format!("Point number {number} is made here."))
            .collect()
    }

    pub(in crate::picks) fn draft(first: usize, last: usize) -> Draft {
        Draft {
            first,
            last,
            category: Category::Funny,
            scores: Scores {
                hook: 5,
                moment: 5,
                stands_alone: 5,
                energy: 5,
                share: 5,
            },
            title: "A clip".into(),
            short_title: String::new(),
            reason: "It is good.".into(),
            hook_type: None,
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            punchlines: Vec::new(),
            best_moment: None,
            joke: None,
            story: None,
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

    fn unfinished(end: usize) -> Option<Verdict> {
        Some(Verdict {
            reason: "the answer comes after".into(),
            finished: false,
            end,
            there: end != 0,
        })
    }

    fn applied(
        sentences: &[Sentence],
        chapters: &Chapters,
        talkers: &[Option<u32>],
        drafts: Vec<Draft>,
        verdicts: &[Option<Verdict>],
    ) -> (Vec<Draft>, Dropped) {
        let (rules, settled) = (rules(), settled());
        let check = Check {
            sentences,
            talkers,
            rules: &rules,
            chapters,
            settled: &settled,
            language: "en",
        };
        let asked: Vec<usize> = (0..drafts.len()).collect();
        let mut dropped = Dropped::default();
        let kept = check.apply(drafts, &asked, verdicts, &mut dropped);
        (kept, dropped)
    }

    fn ends_of(
        sentences: &[Sentence],
        chapters: &Chapters,
        talkers: &[Option<u32>],
        draft: &Draft,
    ) -> Vec<usize> {
        let (rules, settled) = (rules(), settled());
        Check {
            sentences,
            talkers,
            rules: &rules,
            chapters,
            settled: &settled,
            language: "en",
        }
        .window(draft)
        .ends
    }

    #[test]
    fn a_clip_that_is_finished_stays_and_one_that_is_not_ends_where_the_model_said() {
        let sentences = talk(&lines(20));
        let none = Chapters::default();
        // Eight sentences are 47 seconds; the answer is in the next one, 53 seconds in.
        let done = Some(Verdict {
            reason: "done".into(),
            finished: true,
            end: 0,
            there: false,
        });
        let (kept, dropped) = applied(
            &sentences,
            &none,
            &[],
            vec![draft(1, 8), draft(1, 8), draft(1, 8)],
            &[done, unfinished(9), unfinished(7)],
        );
        assert_eq!(
            kept.iter().map(|draft| draft.last).collect::<Vec<_>>(),
            [8, 9, 7]
        );
        assert_eq!(dropped.total(), 0);
        assert!(kept[0].note.is_none());
        let note = kept[1].note.as_deref().unwrap();
        assert!(
            note.contains("moved 1 sentence later") && note.contains("the answer comes after"),
            "{note}"
        );
        assert!(kept[2]
            .note
            .as_deref()
            .unwrap()
            .contains("moved 1 sentence earlier"));
    }

    #[test]
    fn an_end_that_is_not_allowed_is_not_offered_and_is_not_taken() {
        let mut texts = lines(20);
        texts[9] = "Why is that?".into();
        texts[10] = "Yeah.".into();
        texts[11] = "That happens because".into();
        let sentences = talk(&texts);
        let none = Chapters::default();
        // From 1-8 (47 s) the clip may run to 60 s: sentence 9 (53 s) is allowed, 10 is a question, and 11 is 65 s in.
        assert_eq!(
            ends_of(&sentences, &none, &[], &draft(1, 8)),
            [3, 4, 5, 6, 7, 9]
        );
        // A model that names the question anyway changes nothing.
        let (kept, dropped) = applied(&sentences, &none, &[], vec![draft(1, 8)], &[unfinished(10)]);
        assert_eq!((kept[0].last, dropped.total()), (8, 0));
    }

    #[test]
    fn a_clip_is_never_moved_across_a_change_of_chapter() {
        let sentences = talk(&lines(20));
        // The first chapter runs to 50 s: sentence 9 starts at 48 s, sentence 10 at 54 s.
        let chapters = Chapters::new(&[
            crate::intake::Chapter {
                start: 0.0,
                end: 50.0,
                title: "One".into(),
            },
            crate::intake::Chapter {
                start: 50.0,
                end: 200.0,
                title: "Two".into(),
            },
        ]);
        assert_eq!(
            ends_of(&sentences, &chapters, &[], &draft(1, 8)).last(),
            Some(&9)
        );
        let (kept, _) = applied(
            &sentences,
            &chapters,
            &[],
            vec![draft(1, 8)],
            &[unfinished(10)],
        );
        assert_eq!(kept[0].last, 8);
        // The model reads the change of topic where it falls.
        let (rules, settled) = (rules(), settled());
        let check = Check {
            sentences: &sentences,
            talkers: &[],
            rules: &rules,
            chapters: &chapters,
            settled: &settled,
            language: "en",
        };
        let asked = check.prompt(&[&draft(1, 8)]);
        assert!(
            asked.contains("== Chapter 1: One ==") && asked.contains("== Chapter 2: Two =="),
            "{asked}"
        );
    }

    #[test]
    fn a_clip_may_not_end_on_a_line_of_another_voice_or_get_longer_than_it_may_be() {
        let sentences = talk(&lines(20));
        // The guest (0) talks; the host (1) says sentence 9.
        let talkers: Vec<Option<u32>> = (1..=20)
            .map(|number| Some(u32::from(number == 9)))
            .collect();
        let ends = ends_of(&sentences, &Chapters::default(), &talkers, &draft(1, 8));
        assert!(!ends.contains(&9) && ends.contains(&7), "{ends:?}");
        // A clip of 53 seconds that is 7 seconds from its longest: sentence 10 (59 s) is the last it may reach.
        let ends = ends_of(&sentences, &Chapters::default(), &[], &draft(1, 9));
        assert_eq!(ends.last(), Some(&10));
    }

    #[test]
    fn a_short_clip_that_was_grown_is_ended_within_the_long_clips_lengths() {
        let sentences = talk(&lines(20));
        let (rules, settled) = (
            rules(),
            Settled {
                lengths: crate::picks::LengthKind::ALL.to_vec(),
                ..settled()
            },
        );
        let grown = Draft {
            length_kind: Some(crate::picks::LengthKind::Long),
            ..draft(1, 7)
        };
        let none = Chapters::default();
        let check = Check {
            sentences: &sentences,
            talkers: &[],
            rules: &rules,
            chapters: &none,
            settled: &settled,
            language: "en",
        };
        // 41 seconds long: a long clip does not get shorter than 30 seconds (sentence 6 ends at 35 s, sentence 5 at 29 s) or longer than 60 (sentence 10, 59 s).
        assert_eq!(check.window(&grown).ends, [6, 8, 9, 10]);
        let mut dropped = Dropped::default();
        let kept = check.apply(
            vec![grown.clone(), grown],
            &[0, 1],
            &[unfinished(5), unfinished(10)],
            &mut dropped,
        );
        assert_eq!(
            kept.iter().map(|draft| draft.last).collect::<Vec<_>>(),
            [7, 10]
        );
    }

    #[test]
    fn a_clip_whose_best_end_still_leaves_the_thought_unfinished_is_thrown_out_too() {
        let sentences = talk(&lines(20));
        let least_bad = Some(Verdict {
            reason: "only the quote would finish it".into(),
            finished: false,
            end: 9,
            there: false,
        });
        let (kept, dropped) = applied(
            &sentences,
            &Chapters::default(),
            &[],
            vec![draft(1, 8)],
            &[least_bad],
        );
        assert!(kept.is_empty());
        assert_eq!(dropped.unfinished_end, 1);
    }

    #[test]
    fn a_clip_that_is_not_finished_and_has_no_end_to_go_to_is_thrown_out() {
        let sentences = talk(&lines(20));
        let (kept, dropped) = applied(
            &sentences,
            &Chapters::default(),
            &[],
            vec![draft(1, 8), draft(10, 18)],
            &[unfinished(0), None],
        );
        assert_eq!(
            kept.iter().map(|draft| draft.first).collect::<Vec<_>>(),
            [10]
        );
        assert_eq!((dropped.unfinished_end, dropped.total()), (1, 1));
    }

    #[test]
    fn an_answer_that_is_missing_or_makes_no_sense_leaves_the_clips_as_they_were() {
        assert_eq!(verdicts(&json!({"clips": "nothing"}), 2), [None, None]);
        assert_eq!(verdicts(&json!({}), 1), [None]);
        let found = verdicts(
            &json!({"clips": [{"id": 2, "reason": "x", "finished": false, "end": 9, "end_finishes": true}, {"id": 7, "reason": "y", "finished": true, "end": 0, "end_finishes": false}, {"id": 0, "reason": "z", "finished": true, "end": 0, "end_finishes": false}]}),
            2,
        );
        assert_eq!(
            found,
            [
                None,
                Some(Verdict {
                    reason: "x".into(),
                    finished: false,
                    end: 9,
                    there: true
                })
            ]
        );
        let sentences = talk(&lines(20));
        let (kept, dropped) = applied(
            &sentences,
            &Chapters::default(),
            &[],
            vec![draft(1, 8), draft(1, 8)],
            &found,
        );
        assert_eq!(
            kept.iter().map(|draft| draft.last).collect::<Vec<_>>(),
            [8, 9]
        );
        assert_eq!(dropped.total(), 0);
        // What the reply must look like.
        let reply = |id: u64| json!({"clips": [{"id": id, "reason": "ok", "finished": true, "end": 0, "end_finishes": false}]});
        assert!(crate::model::schema::check(&schema(2), &reply(1)).is_ok());
        assert!(crate::model::schema::check(&schema(2), &reply(3)).is_err());
    }

    #[test]
    fn the_model_reads_the_end_of_the_clip_what_follows_and_who_talks() {
        let sentences = talk(&lines(30));
        // The guest (A) talks, and the host (B) says sentence 13.
        let talkers: Vec<Option<u32>> = (1..=30)
            .map(|number| Some(u32::from(number == 13)))
            .collect();
        let (rules, settled, none) = (rules(), settled(), Chapters::default());
        let check = Check {
            sentences: &sentences,
            talkers: &talkers,
            rules: &rules,
            chapters: &none,
            settled: &settled,
            language: "hi",
        };
        let text = check.prompt(&[&draft(1, 12)]);
        // Six sentences of the clip, the cut, and what follows for 40 seconds (the clip ends at 71 s: sentence 18 ends 36 s later).
        assert!(
            text.contains(" 7 [A] Point number 7")
                && !text.contains(" 6 [")
                && text.contains("12 [A] Point number 12 is made here.   << CLIP ENDS HERE"),
            "{text}"
        );
        assert!(
            text.contains("13 [B]") && text.contains("18 [A]") && !text.contains("19 [A]"),
            "{text}"
        );
        assert!(
            text.contains("Hindi")
                && text.contains("It opens: \"Point number 1 is made here. Point number 2"),
            "{text}"
        );
        // The sentences before the cut that it may end on are marked; the cut itself and the host's line are not (and the clip is as long as it may be).
        assert!(
            text.contains("\u{2713} 11 [A]")
                && !text.contains("\u{2713} 12")
                && !text.contains("\u{2713} 13"),
            "{text}"
        );
    }
}
