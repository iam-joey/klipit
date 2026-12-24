//! What the model is asked, and the shape its answers must have.
//!
//! The judgement itself (what makes a good clip, how to score) lives in the
//! prompt files, one per kind of video. What is here is the part that does not
//! change from one kind to the next: the task, the options the person chose,
//! the transcript, and the reply format.

use serde_json::{json, Value};

use super::chapters::Chapters;
use super::checks::Draft;
use super::settings;
use super::windows::Window;
use super::{Category, HookType, JokeKind, LengthKind, Settled, TagKind};
use crate::intake::VideoInfo;
use crate::moments::{self, Moment};
use crate::music::Mood;
use crate::speech::Transcript;

/// A window is asked for this many times the clips its share of the video
/// needs. Good moments bunch up (one stretch of a stream can hold a third of
/// the best clips), and the checks and the ranking cut the pool back afterwards.
const EXTRA: f64 = 3.0;
const FEWEST_ASKED: usize = 3;

/// How many clips to ask for from a window that is `window_seconds` long, in a part of the video that is `span` seconds long:
/// that many of each kind looked for, or all together (the kind `None`) when no kinds are.
pub fn asked_for(
    settled: &Settled,
    window_seconds: f64,
    span: f64,
) -> Vec<(Option<LengthKind>, usize)> {
    // A gaming video is asked for fewer extras: its count is bigger, and every clip asked for is looked at by the model with its pictures.
    let extra = if settled.content_type == "gaming" {
        crate::gaming::limits::asked_per_wanted()
    } else {
        EXTRA
    };
    let of = |count: usize| {
        let share = count as f64 * window_seconds / span;
        FEWEST_ASKED.max((extra * share).ceil() as usize)
    };
    if settled.lengths.is_empty() {
        return vec![(None, of(settled.count))];
    }
    settled
        .lengths
        .iter()
        .map(|kind| (Some(*kind), of(settled.quota(*kind))))
        .collect()
}

/// The most clips a reply may hold for one part of the video, and for the ranking of all of them: a reply made by a transcript that
/// talks the model into answering with thousands is refused (and asked for again), not worked through.
const MOST_CLIPS: u64 = 200;
const MOST_RANKED: u64 = 5000;

/// The fields of one clip in the model's reply.
fn clip_schema(settled: &Settled) -> Value {
    let score = json!({"type": "integer", "minimum": 0, "maximum": 10});
    let names: Vec<&str> = settled
        .categories
        .iter()
        .map(|category| category.name())
        .collect();
    let lengths: Vec<&str> = settled.lengths.iter().map(|kind| kind.name()).collect();
    let kinds: Vec<&str> = TagKind::ALL.iter().map(|kind| kind.name()).collect();
    let hooks: Vec<&str> = HookType::ALL.iter().map(|hook| hook.name()).collect();
    let moods: Vec<&str> = Mood::ALL.iter().map(|mood| mood.name()).collect();
    let mut required = vec![
        "first",
        "last",
        "category",
        "scores",
        "title",
        "reason",
        "hook_type",
        "share_reason",
        "mood",
        "punchlines",
        "keywords",
        "sponsor_or_intro",
        "risky",
    ];
    let topic = settled.instruction.is_some();
    let mut properties = json!({
            "first": {"type": "integer", "minimum": 1},
            "last": {"type": "integer", "minimum": 1},
            "category": {"enum": names},
            "scores": {
                "type": "object",
                "additionalProperties": false,
                "required": ["hook", "moment", "stands_alone", "energy", "share"],
                "properties": {"hook": score, "moment": score, "stands_alone": score, "energy": score, "share": score}
            },
            "title": {"type": "string", "minLength": 1, "maxLength": 90},
            // Not required, and loose: a reply without one, or with one too long, is still a reply (the check drops what cannot be a short line).
            "short_title": {"type": "string", "maxLength": 2 * super::checks::SHORT_TITLE_LETTERS},
            "reason": {"type": "string", "minLength": 1, "maxLength": 300},
            "hook_type": {"enum": hooks},
            "share_reason": {"type": "string", "minLength": 1, "maxLength": 160},
            "mood": {"enum": moods},
            "punchlines": {"type": "array", "maxItems": 3, "items": {
                "type": "object",
                "additionalProperties": false,
                "required": ["kind", "words"],
                "properties": {"kind": {"enum": kinds}, "words": {"type": "string", "minLength": 1, "maxLength": 200}}
            }},
            "keywords": {"type": "array", "maxItems": 20, "items": {
                "type": "object",
                "additionalProperties": false,
                "required": ["sentence", "words"],
                "properties": {"sentence": {"type": "integer", "minimum": 1}, "words": {"type": "array", "minItems": 1, "maxItems": 2, "items": {"type": "string", "minLength": 1, "maxLength": 40}}}
            }},
            "sponsor_or_intro": {"type": "boolean"},
            "risky": {"type": "boolean"}
    });
    // A gaming clip is picked for being funny: the model has to say what the joke is, in the words that carry it, and why it is funny.
    if settled.content_type == "gaming" {
        required.push("joke");
        let jokes: Vec<&str> = JokeKind::ALL.iter().map(|kind| kind.name()).collect();
        properties["joke"] = json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["kind", "line", "why", "laugh"],
            "properties": {
                "kind": {"enum": jokes},
                "line": {"type": "string", "minLength": 1, "maxLength": 240},
                "why": {"type": "string", "minLength": 1, "maxLength": 240},
                "laugh": score
            }
        });
        // And where the moment's small story starts, lands and ends: the clip is cut to it, so the model has to say it.
        required.push("story");
        properties["story"] = json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["setup", "payoff", "outcome"],
            "properties": {
                "setup": {"type": "string", "minLength": 1, "maxLength": 240},
                "payoff": {"type": "integer", "minimum": 1},
                "outcome": {"type": "string", "minLength": 1, "maxLength": 240}
            }
        });
    }
    // A podcast clip is opened with its best two or three seconds when its style says so: the model names the words. Not asked for by force (a reply
    // without them is still a reply, and the rules choose the moment), and not asked of a gaming video, whose moment is the payoff its story names.
    if settled.content_type != "gaming" {
        properties["best_moment"] = json!({"type": "string", "maxLength": 300});
    }
    // How well it fits what the person asked for, when they asked for something.
    if topic {
        required.push("on_topic");
        properties["on_topic"] = score.clone();
    }
    // Which kind of clip it is, when kinds are looked for.
    if !lengths.is_empty() {
        required.push("length_kind");
        properties["length_kind"] = json!({"enum": lengths});
    }
    json!({"type": "object", "additionalProperties": false, "required": required, "properties": properties})
}

pub fn window_schema(settled: &Settled) -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["clips"], "properties": {"clips": {"type": "array", "maxItems": MOST_CLIPS, "items": clip_schema(settled)}}})
}

/// What the model is told when the speech is Hindi or Hinglish, whose rules the English prompt does not spell out: the
/// transcript has been written in Roman letters (see `speech::roman`), and titles are written the way the captions are.
/// Empty for any other language.
pub fn language_note(language: &str) -> &'static str {
    if language != crate::speech::hindi::HINDI {
        return "";
    }
    "The speech is Hindi or Hinglish (Hindi with English words in it), written in Roman letters the way people type it: \"yeh bahut important hai\". \
     Choose clips by what is said and what it means, not by English cues, and apply the same rules to Hindi:\n\
     - A hook is a question (kya, kyun, kaise, kaun, kitna: but \"samjhe?\" and \"hai na?\" ask nothing), a saying (\"log kehte hain ki...\", \"ek kahawat hai...\"), or a short command (\"mat...\", \"kabhi ... mat\", \"suno...\", \"socho...\", \"yaad rakho...\").\n\
     - A clip never starts on a word that only continues the thought (\"aur\", \"lekin\", \"toh\", \"phir\", \"isliye\", \"kyunki\", \"matlab\") or on a greeting, and never ends on a reply or a reaction (\"haan\", \"achha\", \"bilkul\", \"sahi\", \"hmm\", \"ji\", \"arre waah\") or a laugh. A Hindi sentence ends on its verb (\"hai\", \"tha\", \"karo\"): one that stops on \"ki\", \"ke\", \"ka\", \"ko\", \"mein\", \"se\" or \"aur\" is cut short.\n\
     - Hindi speakers tell a point in long run-on sentences with few full stops, and give the answer or the conclusion in the sentence after (\"toh...\", \"isliye...\", \"matlab...\", \"yaani...\"). Read on past the build-up: \"last\" is the sentence that gives it, and a clip that stops before it is unfinished. A rhetorical question the speaker asks and leaves hanging is a good place to end.\n\
     - Write every title, reason, share_reason and mood in English or in Roman Hinglish (\"Paisa kamana easy hai, bachana mushkil\"), never in Devanagari. A title is at most 70 characters and says the surprising thing in the words the speaker would use; a short_title is two to five such words, in Roman letters too. Copy keywords and punchline words exactly as the transcript spells them.\n\n"
}

/// The request for one window.
pub fn window_prompt(
    info: &VideoInfo,
    transcript: &Transcript,
    marked: &[Moment],
    settled: &Settled,
    window: &Window,
    wanted: &[(Option<LengthKind>, usize)],
    chapters: &Chapters,
) -> String {
    let who = info
        .channel
        .as_ref()
        .map(|channel| format!(" by {channel}"))
        .unwrap_or_default();
    let wish = match &settled.instruction {
        Some(instruction) => format!("The person who asked for these clips wants this: \"{instruction}\". Look for clips that are about it, and for each of them say in \"on_topic\" how well it fits, from 0 (nothing to do with it) to 10 (exactly it). Clips on that topic come first: return every good one in this part, even when a clip on another subject is a little stronger, and leave a clip off the topic out unless this part has too few good ones on it. Among clips on the topic, the usual rules for a good clip still decide."),
        None => "Pick the best moments of any kind.".to_string(),
    };
    let only = if settled.categories.len() < Category::ALL.len() {
        format!(
            "Use only these categories: {}.\n",
            settled
                .categories
                .iter()
                .map(|category| category.name())
                .collect::<Vec<_>>()
                .join(", ")
        )
    } else {
        String::new()
    };
    let (lines, chapter_note) = if chapters.is_empty() {
        (
            moments::lines_for_model(transcript, marked, window.numbers.clone()),
            String::new(),
        )
    } else {
        (
            lines_with_chapters(transcript, marked, window, chapters),
            chapter_note(chapters, window),
        )
    };
    let (choose, length) = match wanted {
        [(None, count)] => (
            format!("Choose up to {count} clips from this part, best first."),
            format!(
                "must be between {:.0} and {:.0} seconds long",
                settled.shortest, settled.longest
            ),
        ),
        kinds => {
            let list: Vec<String> = kinds
                .iter()
                .filter_map(|(kind, count)| {
                    let kind = (*kind)?;
                    let (low, high) = kind.target();
                    Some(format!(
                        "up to {count} {} clips of {low:.0} to {high:.0} seconds (never over {:.0})",
                        kind.name(),
                        kind.allowed().1
                    ))
                })
                .collect();
            (
                format!("Choose clips from this part, best first within each kind: {}. Say which kind each clip is in \"length_kind\". Look for each kind on its own: a short clip is a moment of its own, not a long clip cut down, and the two kinds may use the same part of the video.", list.join(" and ")),
                "must be the length of its kind".to_string(),
            )
        }
    };
    // The Hindi note gives a podcast title's length; a gaming title has its own, which the gaming instructions give.
    let note = match language_note(&transcript.language) {
        note if !note.is_empty() && settled.content_type == "gaming" => format!("{}\n- This is a gaming video: its titles keep the length the instructions give (5 to 8 words, at most 48 characters), not 70 characters.\n\n", note.trim_end()),
        note => note.to_string(),
    };
    format!(
        "Video: \"{title}\"{who}.\n\
         You are reading the part of it from {from} to {until}.\n\n\
         {chapter_note}{choose} {wish} \
         A later step ranks the clips of the whole video against each other, so include every stretch that could be a clip, not only the sure things. Choose fewer, or none, only when this part really has nothing worth watching.\n\
         {only}\
         Each clip runs from the start of its first sentence to the end of its last sentence and {length}. \
         The time on a line is when its sentence starts, so the time on the line after the last one is about where the clip ends. Check the length against the times before you answer: clips outside the range are thrown away.\n\
         Name each clip by sentence numbers (the number at the start of every line): \"first\" is its first sentence and \"last\" its last. Never write a time. \
         Start on a sentence that makes sense without the one before it, and end on the sentence that completes the thought. Clips must not overlap.\n\n\
         Lines marked >> fall in a stretch that a program found loud or lively, so someone is often reacting there even when the words are few (game noise, shouting, laughter). Look closely at those stretches. They are only a hint, though: read all of the transcript, because a good quiet moment is as welcome as a loud one, and a loud moment with nothing behind it is not a clip.\n\n{note}\
         Transcript:\n{lines}",
        title = info.title,
        note = note,
        from = moments::clock(window.from),
        until = moments::clock(window.until),
    )
}

/// The lines of a window with a heading where each chapter begins (and where the window itself opens in the middle of one).
fn lines_with_chapters(
    transcript: &Transcript,
    marked: &[Moment],
    window: &Window,
    chapters: &Chapters,
) -> String {
    let mut text = String::new();
    let mut in_chapter = None;
    for number in window.numbers.clone() {
        let now = chapters.of_sentence(&transcript.sentences[number - 1]);
        if now != in_chapter {
            text.extend(chapters.heading(now));
            in_chapter = now;
        }
        text.push_str(&moments::line_for_model(transcript, marked, number));
    }
    text
}

/// What the model is told about the chapters of the video: where they are, what they are for, and that a change of chapter is a change of topic.
fn chapter_note(chapters: &Chapters, window: &Window) -> String {
    format!(
        "The video's page lists these chapters (a start time and a topic name) for this part:\n{}\
         A line \"== Chapter N: ... ==\" in the transcript marks where one begins. Use the chapter names only as a hint of what a stretch is about: to find its strong moments and to write the hook title in your own words. \
         Never copy a chapter name as a clip's title. A new chapter is a change of topic, so a clip starts and ends inside one chapter, unless one thought clearly runs across the change. \
         When two clips are about equally good, take them from different chapters, so that the clips cover the video's topics instead of bunching up in one.\n\n",
        chapters.listing(window.from, window.until)
    )
}

/// The request that scores every candidate again, together, on one scale.
pub fn ranking_prompt(
    transcript: &Transcript,
    drafts: &[Draft],
    instruction: Option<&str>,
    chapters: &Chapters,
) -> String {
    let mut text = format!(
        "Below are {} candidate clips from different parts of one long video. Each was scored by someone who read only its own part, so their scores cannot be compared with each other. \
         Read them all, then score every clip again, all five scores, on one common scale. The same quality must get the same score wherever the clip came from. \
         Use the whole range: only a few clips deserve an 8 or more on any score. Return every clip, by its id.\n",
        drafts.len()
    );
    if drafts.iter().any(|draft| draft.length_kind.is_some()) {
        text.push_str("A short clip is judged as a short one: its hook is its first line, and it needs no build-up, only a line that lands. Judge its hook by its first sentence alone: a question, a quote or saying, or a short command is a hook (7 to 10); a short bold or contrarian statement is a 4 to 6; a plain statement, a story that starts \"I was\", a bare number or a warm-up is 3 or less. Score its stands_alone down when it ends on a reply (\"yeah\", \"right\", \"exactly\") or a reaction instead of the payoff.\n");
    }
    if drafts.iter().any(|draft| draft.joke.is_some()) {
        text.push_str("These are gaming clips, picked to be funny. Score \"moment\" by how funny the named joke really is (a viewer laughing or replaying it), not by how loud it is: a clip whose joke is weak, forced or only an explanation of the game is a 4 or less, and only a joke that would make a stranger laugh out loud is an 8 or more. Judge Hindi and Hinglish humour in the language it is said in. \"share\" is whether a viewer sends it to a friend.\n");
    }
    text.push_str(language_note(&transcript.language));
    if let Some(instruction) = instruction {
        text.push_str(&format!("The person who asked for these clips wants this: \"{instruction}\". For each clip also give \"on_topic\", from 0 (nothing to do with it) to 10 (exactly it), on one scale for all of them.\n"));
    }
    for (index, draft) in drafts.iter().enumerate() {
        let spoken: Vec<&str> = (draft.first..=draft.last)
            .map(|number| transcript.sentences[number - 1].text.as_str())
            .collect();
        let chapter = draft
            .chapter
            .and_then(|number| chapters.title(number))
            .map_or(String::new(), |title| format!(" [chapter: {title}]"));
        text.push_str(&format!(
            "\nid {}: {}{} \"{}\"{chapter} (opening: {}; why: {})\n",
            index + 1,
            draft
                .length_kind
                .map_or(String::new(), |kind| format!("{} ", kind.name())),
            draft.category.label(),
            draft.title,
            draft.hook_type.map_or("unknown", |hook| hook.name()),
            draft.reason,
        ));
        // A short stands on its first and last line, so they are shown on their own as well.
        if draft.length_kind == Some(LengthKind::Short) {
            text.push_str(&format!(
                "first line: \"{}\"\nlast line: \"{}\"\n",
                spoken[0],
                spoken[spoken.len() - 1]
            ));
        }
        if let Some(joke) = &draft.joke {
            text.push_str(&format!(
                "joke ({}, the picker's laugh score {}): \"{}\" because {}\n",
                joke.kind.name(),
                joke.laugh,
                joke.line,
                joke.why
            ));
        }
        text.push_str(&format!("{}\n", spoken.join(" ")));
    }
    text
}

pub fn ranking_schema(topic: bool) -> Value {
    let score = json!({"type": "integer", "minimum": 0, "maximum": 10});
    let mut required = vec!["id", "hook", "moment", "stands_alone", "energy", "share"];
    let mut properties = json!({"id": {"type": "integer", "minimum": 1}, "hook": score, "moment": score, "stands_alone": score, "energy": score, "share": score});
    if topic {
        required.push("on_topic");
        properties["on_topic"] = score;
    }
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clips"],
        "properties": {"clips": {"type": "array", "maxItems": MOST_RANKED, "items": {
            "type": "object",
            "additionalProperties": false,
            "required": required,
            "properties": properties
        }}}
    })
}

/// How many sentences, spread over the whole video, show the model what the video is like.
const SAMPLE_SENTENCES: usize = 40;

/// The request that tells which kind of video this is.
pub fn kind_prompt(info: &VideoInfo, transcript: &Transcript) -> String {
    let step = (transcript.sentences.len() / SAMPLE_SENTENCES).max(1);
    let sample: Vec<String> = transcript
        .sentences
        .iter()
        .step_by(step)
        .take(SAMPLE_SENTENCES)
        .map(|sentence| sentence.text.chars().take(160).collect())
        .collect();
    format!(
        "What kind of video is this? \"gaming\" is someone playing a video game, usually a live stream. \"podcast\" is people talking: a conversation, an interview or a show.\n\n\
         Title: \"{}\"\nChannel: {}\n\nSome sentences from it, in order:\n{}\n",
        info.title,
        info.channel.as_deref().unwrap_or("unknown"),
        sample.join("\n")
    )
}

pub fn kind_schema() -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["content_type"], "properties": {"content_type": {"enum": settings::content_types()}}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::Kind;
    use crate::speech::Sentence;

    fn info() -> VideoInfo {
        VideoInfo {
            key: "k".into(),
            kind: Kind::Link,
            origin: String::new(),
            title: "Kai plays".into(),
            channel: Some("Kai Live".into()),
            duration: 100.0,
            width: 1,
            height: 1,
            fps: 30.0,
            chapters: Vec::new(),
            has_captions: false,
            description: None,
            language: None,
        }
    }

    fn transcript() -> Transcript {
        let sentences = [
            ("Hello everyone.", 3.0, 5.0),
            ("No way!", 3725.0, 3727.5),
            ("Okay.", 3740.0, 3741.0),
        ]
        .iter()
        .map(|(text, start, end)| Sentence {
            text: text.to_string(),
            start: *start,
            end: *end,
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

    fn settled() -> Settled {
        Settled {
            instruction: None,
            categories: Category::ALL.to_vec(),
            lengths: Vec::new(),
            shortest: 20.0,
            longest: 60.0,
            count: 5,
            from: 0.0,
            to: 100.0,
            content_type: "gaming".into(),
        }
    }

    #[test]
    fn a_window_request_numbers_the_sentences_marks_moments_and_asks_for_numbers_not_times() {
        let window = Window {
            numbers: 2..=3,
            from: 3725.0,
            until: 3741.0,
        };
        let moment = Moment {
            start: 3720.0,
            end: 3728.0,
            score: 1.0,
            reasons: Vec::new(),
        };
        let prompt = window_prompt(
            &info(),
            &transcript(),
            &[moment],
            &settled(),
            &window,
            &[(None, 4)],
            &Chapters::default(),
        );
        assert!(
            prompt.contains("Transcript:\n2 [1:02:05] >> No way!\n3 [1:02:20]    Okay.\n"),
            "{prompt}"
        );
        assert!(!prompt.contains("Hello everyone"));
        assert!(
            prompt.contains("up to 4 clips")
                && prompt.contains("between 20 and 60 seconds")
                && prompt.contains("Never write a time")
        );
        assert!(
            prompt.contains("Pick the best moments of any kind.")
                && !prompt.contains("Use only these categories")
        );
        assert!(prompt.contains("from 1:02:05 to 1:02:21"));
    }

    #[test]
    fn hindi_speech_gets_a_note_on_hinglish_hooks_replies_and_roman_titles_and_other_languages_get_none(
    ) {
        let note = language_note("hi");
        for wanted in [
            "Roman letters",
            "kabhi ... mat",
            "aur",
            "haan",
            "never in Devanagari",
            "exactly as the transcript spells",
        ] {
            assert!(note.contains(wanted), "{wanted}");
        }
        assert_eq!(language_note("en"), "");
        let window = Window {
            numbers: 2..=3,
            from: 3725.0,
            until: 3741.0,
        };
        let mut hindi = transcript();
        hindi.language = "hi".into();
        let podcast = Settled {
            content_type: "podcast".into(),
            ..settled()
        };
        let prompt = window_prompt(
            &info(),
            &hindi,
            &[],
            &podcast,
            &window,
            &[(None, 4)],
            &Chapters::default(),
        );
        assert!(
            prompt.contains(note) && prompt.contains(&format!("{note}Transcript:\n2 [")),
            "{prompt}"
        );
        // A gaming video is told the same, and that its titles keep their own length, not the podcast's 70 characters.
        let gaming = window_prompt(
            &info(),
            &hindi,
            &[],
            &settled(),
            &window,
            &[(None, 4)],
            &Chapters::default(),
        );
        assert!(
            gaming.contains(note.trim_end())
                && gaming.contains(
                    "5 to 8 words, at most 48 characters), not 70 characters.\n\nTranscript:\n2 ["
                ),
            "{gaming}"
        );
        let english = window_prompt(
            &info(),
            &transcript(),
            &[],
            &settled(),
            &window,
            &[(None, 4)],
            &Chapters::default(),
        );
        assert!(!english.contains("Hinglish"));
        // The ranking that follows is told the same.
        assert!(ranking_prompt(&hindi, &[], None, &Chapters::default()).contains("Hinglish"));
        assert!(
            !ranking_prompt(&transcript(), &[], None, &Chapters::default()).contains("Hinglish")
        );
    }

    #[test]
    fn what_the_person_asked_for_goes_into_the_request() {
        let mut settled = settled();
        settled.instruction = Some("only the funny parts".into());
        settled.categories = vec![Category::Funny, Category::FirstReaction];
        let prompt = window_prompt(
            &info(),
            &transcript(),
            &[],
            &settled,
            &Window {
                numbers: 1..=3,
                from: 0.0,
                until: 10.0,
            },
            &[(None, 3)],
            &Chapters::default(),
        );
        assert!(prompt.contains("\"only the funny parts\""));
        assert!(prompt.contains("Use only these categories: funny, first_reaction."));
        // The reply may only use those categories.
        assert_eq!(
            window_schema(&settled)["properties"]["clips"]["items"]["properties"]["category"]
                ["enum"],
            json!(["funny", "first_reaction"])
        );
    }

    #[test]
    fn a_window_asks_for_its_share_of_the_clips_and_more_for_what_the_checks_drop() {
        let gaming = settled();
        let settled = Settled {
            content_type: "podcast".into(),
            ..gaming.clone()
        };
        // One window over the whole part: three times the count.
        assert_eq!(asked_for(&settled, 360.0, 360.0), [(None, 15)]);
        // A gaming video is asked for twice the count (its count is bigger, and each clip asked for is looked at with its pictures): 14 clips wanted from a
        // 26-minute stream in three windows are 28 asked, 10 from a window of a third of it.
        let stream = Settled {
            count: 14,
            ..gaming.clone()
        };
        assert_eq!(asked_for(&stream, 520.0, 1560.0), [(None, 10)]);
        assert_eq!(asked_for(&stream, 1560.0, 1560.0), [(None, 28)]);
        assert_eq!(asked_for(&gaming, 720.0, 7545.0), [(None, 3)]);
        // A twelve-minute window of a two-hour video needs few, but never fewer than three.
        assert_eq!(
            asked_for(
                &Settled {
                    count: 26,
                    ..settled.clone()
                },
                720.0,
                7545.0
            ),
            [(None, 8)]
        );
        assert_eq!(asked_for(&settled, 720.0, 7545.0), [(None, 3)]);
    }

    #[test]
    fn only_a_gaming_video_is_asked_to_name_the_joke_and_a_podcast_request_and_ranking_are_as_they_were(
    ) {
        let gaming = window_schema(&settled());
        let podcast = window_schema(&Settled {
            content_type: "podcast".into(),
            ..settled()
        });
        let required = |schema: &Value| {
            schema
                .pointer("/properties/clips/items/required")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|name| name.as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert!(required(&gaming).contains(&"joke".to_string()));
        assert!(!required(&podcast).contains(&"joke".to_string()));
        assert!(podcast
            .pointer("/properties/clips/items/properties/joke")
            .is_none());
        // And for the moment as a story (its setup, the sentence its payoff lands in, its outcome), which a podcast clip is not asked for.
        assert!(
            required(&gaming).contains(&"story".to_string())
                && !required(&podcast).contains(&"story".to_string())
        );
        assert!(podcast
            .pointer("/properties/clips/items/properties/story")
            .is_none());
        assert_eq!(
            gaming
                .pointer("/properties/clips/items/properties/story/required")
                .unwrap(),
            &json!(["setup", "payoff", "outcome"])
        );
        // A podcast reply without a joke is still good, and one with the field is refused by no one: the schema has no place for it.
        let clip = json!({"first": 1, "last": 3, "category": "funny", "scores": {"hook": 9, "moment": 8, "stands_alone": 7, "energy": 6, "share": 5}, "title": "T", "reason": "R", "hook_type": "question", "share_reason": "S", "mood": "hype", "punchlines": [], "keywords": [], "sponsor_or_intro": false, "risky": false});
        assert_eq!(
            crate::model::schema::check(&podcast, &json!({"clips": [clip.clone()]})),
            Ok(())
        );
        assert!(
            crate::model::schema::check(&gaming, &json!({"clips": [clip]}))
                .unwrap_err()
                .contains("joke")
        );
        // The ranking says nothing of jokes unless a draft has one.
        let words = crate::speech::Transcript {
            language: "en".into(),
            model: "x".into(),
            words: Vec::new(),
            sentences: vec![crate::speech::Sentence {
                text: "Hello.".into(),
                start: 0.0,
                end: 1.0,
                first_word: 0,
                word_count: 1,
            }],
        };
        let draft = |joke: Option<crate::picks::Joke>| Draft {
            first: 1,
            last: 1,
            category: Category::Funny,
            scores: crate::picks::Scores {
                hook: 5,
                moment: 5,
                stands_alone: 5,
                energy: 5,
                share: 5,
            },
            title: "T".into(),
            short_title: String::new(),
            reason: "R".into(),
            hook_type: None,
            length_kind: None,
            share_reason: String::new(),
            mood: None,
            punchlines: Vec::new(),
            best_moment: None,
            joke,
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
        };
        assert!(
            !ranking_prompt(&words, &[draft(None)], None, &Chapters::default())
                .contains("gaming clips")
        );
        let joke = crate::picks::Joke {
            kind: crate::picks::JokeKind::Roast,
            line: "Hello.".into(),
            why: "roast".into(),
            laugh: 8,
            on_screen: String::new(),
            start: 0.0,
            end: 1.0,
        };
        let text = ranking_prompt(&words, &[draft(Some(joke))], None, &Chapters::default());
        assert!(
            text.contains("picked to be funny")
                && text.contains("joke (roast, the picker's laugh score 8)")
        );
    }

    #[test]
    fn the_gaming_picker_is_asked_for_a_story_of_any_length_up_to_a_minute_and_the_podcast_prompt_is_as_it_was(
    ) {
        let gaming = include_str!("prompts/gaming.md");
        // A title is one event in 5 to 8 words on two lines, and the word for a pop on the screen, which nothing draws, is not asked for.
        assert!(gaming.contains("ONE event in 5 to 8 words, never more than 8, and at most 48 characters including the emoji") && gaming.contains("no \"then\", \"after which\", \"while\""));
        assert!(
            !gaming.contains("8 to 12")
                && !gaming.contains("78 characters")
                && !gaming.contains("\"pop\"")
        );
        // The three places of the story, and the founder's rules for its length, its start and its end.
        for said in [
            "\"first\"), where the payoff lands (\"story.payoff\") and where it is over (\"last\")",
            "the first sentence a stranger needs",
            "That can be 30 to 50 seconds before the payoff",
            "never over 60 seconds",
            "quick moments of about 30 seconds, and longer ones of 40 to 60 seconds",
            "Never pad",
            "Under about 25 seconds is right only for one beat that ends on its punch",
            "is unfinished: read on, and end after the thing that was promised has happened",
            // The end: the eventful stretch, the later of two, never a question or the first line of the next thing.
            "run on while they do, to the end of that eventful stretch, and not to the first sentence end after the payoff",
            "Of two sentences that both work as the last, take the later one",
            "Never end on a question, and never on the first line of the next thing",
            "lean long",
        ] {
            assert!(gaming.contains(said), "the gaming prompt does not say: {said}");
        }
        // What the old prompt asked for, which made every clip 18 to 22 s long with its setup cut off.
        for gone in [
            "18 to 30 seconds",
            "10 to 14 seconds in",
            "Start on the sentence where the event or the bit begins",
        ] {
            assert!(
                !gaming.contains(gone),
                "the gaming prompt still says: {gone}"
            );
        }
        // What makes a moment worth picking is as it was.
        assert!(
            gaming.contains("Loud is not funny")
                && gaming.contains("A clip whose joke you cannot name")
        );
        // The podcast prompt has none of it.
        let podcast = include_str!("prompts/podcast.md");
        assert!(!podcast.contains("story.payoff") && !podcast.contains("never over 60 seconds"));
    }

    #[test]
    fn replies_are_checked_against_the_schema() {
        let clip = json!({"first": 1, "last": 3, "category": "funny", "scores": {"hook": 9, "moment": 8, "stands_alone": 7, "energy": 6, "share": 5}, "title": "T", "short_title": "T", "reason": "R", "hook_type": "question", "share_reason": "S", "mood": "hype", "punchlines": [{"kind": "bust", "words": "no way"}], "joke": {"kind": "joke", "line": "thing", "why": "it is a funny thing", "laugh": 6}, "story": {"setup": "He wants the thing.", "payoff": 2, "outcome": "He gets it and laughs."}, "keywords": [{"sentence": 1, "words": ["way"]}], "sponsor_or_intro": false, "risky": false});
        let schema = window_schema(&settled());
        assert_eq!(
            crate::model::schema::check(&schema, &json!({"clips": [clip.clone()]})),
            Ok(())
        );
        // The best moment of a podcast clip is named in the reply, but not by force; a gaming reply has no such field.
        let mut named = clip.clone();
        named["best_moment"] = json!("you are a different speaker");
        assert!(
            crate::model::schema::check(&schema, &json!({"clips": [named.clone()]}))
                .unwrap_err()
                .contains("not an allowed field"),
            "a gaming reply has no best moment"
        );
        let mut podcast_clip = named;
        (
            podcast_clip.as_object_mut().unwrap().remove("joke"),
            podcast_clip.as_object_mut().unwrap().remove("story"),
        );
        let podcast = window_schema(&Settled {
            content_type: "podcast".into(),
            ..settled()
        });
        assert_eq!(
            crate::model::schema::check(&podcast, &json!({"clips": [podcast_clip.clone()]})),
            Ok(())
        );
        podcast_clip.as_object_mut().unwrap().remove("best_moment");
        assert_eq!(
            crate::model::schema::check(&podcast, &json!({"clips": [podcast_clip]})),
            Ok(()),
            "and a podcast reply without one is still a reply"
        );
        let mut too_high = clip.clone();
        too_high["scores"]["hook"] = json!(11);
        assert!(
            crate::model::schema::check(&schema, &json!({"clips": [too_high]}))
                .unwrap_err()
                .contains("hook")
        );
        let mut a_time = clip.clone();
        a_time["first"] = json!("0:01:05");
        assert!(crate::model::schema::check(&schema, &json!({"clips": [a_time]})).is_err());
        // A reply made to be enormous (by a transcript that tells the model to) is refused, as are an enormous title and one more field.
        assert!(
            crate::model::schema::check(&schema, &json!({"clips": vec![clip.clone(); 201]}))
                .unwrap_err()
                .contains("too many")
        );
        // A short title is not asked for by force: a reply without one, with an empty one or with one too long for the line is still a reply (the check
        // drops what cannot be a short line), and only one made to be enormous is refused.
        let short = |value: Option<&str>| {
            let mut one = clip.clone();
            match value {
                Some(text) => one["short_title"] = json!(text),
                None => drop(one.as_object_mut().unwrap().remove("short_title")),
            }
            crate::model::schema::check(&schema, &json!({"clips": [one]}))
        };
        let limit = super::super::checks::SHORT_TITLE_LETTERS;
        assert_eq!(
            (
                short(None),
                short(Some("")),
                short(Some(&"x".repeat(limit + 1)))
            ),
            (Ok(()), Ok(()), Ok(()))
        );
        assert!(short(Some(&"x".repeat(2 * limit + 1))).is_err());
        for kind in ["podcast", "gaming"] {
            let prompt =
                include_str!("prompts/podcast.md").to_string() + include_str!("prompts/gaming.md");
            assert!(
                prompt
                    .matches(&format!("at most {limit} characters"))
                    .count()
                    == 2,
                "{kind}: the prompts say the limit the check keeps to"
            );
        }
        let mut long_title = clip.clone();
        long_title["title"] = json!("x".repeat(91));
        assert!(
            crate::model::schema::check(&schema, &json!({"clips": [long_title]}))
                .unwrap_err()
                .contains("too long")
        );
        let mut extra = clip;
        extra["run"] = json!("touch /tmp/x");
        assert!(
            crate::model::schema::check(&schema, &json!({"clips": [extra]}))
                .unwrap_err()
                .contains("not an allowed field")
        );
    }

    #[test]
    fn short_and_long_clips_are_asked_for_on_their_own_and_the_reply_says_which_each_is() {
        let settled = Settled {
            lengths: LengthKind::ALL.to_vec(),
            shortest: 10.0,
            longest: 60.0,
            content_type: "podcast".into(),
            ..settled()
        };
        // Five clips are two shorts and three longs; a window of the whole part asks three times as many of each.
        let wanted = asked_for(&settled, 360.0, 360.0);
        assert_eq!(
            wanted,
            [(Some(LengthKind::Short), 6), (Some(LengthKind::Long), 9)]
        );
        let window = Window {
            numbers: 1..=3,
            from: 0.0,
            until: 10.0,
        };
        let prompt = window_prompt(
            &info(),
            &transcript(),
            &[],
            &settled,
            &window,
            &wanted,
            &Chapters::default(),
        );
        assert!(
            prompt.contains("up to 6 short clips of 15 to 25 seconds (never over 30)")
                && prompt.contains("up to 9 long clips of 30 to 60 seconds (never over 60)")
                && prompt.contains("length_kind")
                && !prompt.contains("between 10 and 60 seconds"),
            "{prompt}"
        );
        let schema = window_schema(&settled);
        assert_eq!(
            schema["properties"]["clips"]["items"]["properties"]["length_kind"]["enum"],
            json!(["short", "long"])
        );
        assert!(schema["properties"]["clips"]["items"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("length_kind")));
        // Without kinds there is no such field.
        assert!(
            window_schema(&self::settled())["properties"]["clips"]["items"]["properties"]
                .get("length_kind")
                .is_none()
        );
    }

    #[test]
    fn a_topic_is_asked_to_be_scored_in_the_windows_and_in_the_ranking() {
        let mut settled = settled();
        let schema =
            |settled: &Settled| window_schema(settled)["properties"]["clips"]["items"].clone();
        assert!(schema(&settled)["properties"].get("on_topic").is_none());
        settled.instruction = Some("money".into());
        let items = schema(&settled);
        assert!(items["required"]
            .as_array()
            .unwrap()
            .contains(&json!("on_topic")));
        // Without the topic score a reply is refused, with it the reply is read.
        let clip = json!({"first": 1, "last": 3, "category": "funny", "scores": {"hook": 9, "moment": 8, "stands_alone": 7, "energy": 6, "share": 5}, "title": "T", "short_title": "T", "reason": "R", "hook_type": "question", "share_reason": "S", "mood": "hype", "punchlines": [], "joke": {"kind": "joke", "line": "thing", "why": "it is a funny thing", "laugh": 6}, "story": {"setup": "He wants the thing.", "payoff": 2, "outcome": "He gets it and laughs."}, "keywords": [], "sponsor_or_intro": false, "risky": false});
        let reply = |clip: &Value| {
            crate::model::schema::check(&window_schema(&settled), &json!({"clips": [clip]}))
        };
        assert!(reply(&clip).unwrap_err().contains("on_topic"));
        let mut with = clip.clone();
        with["on_topic"] = json!(8);
        assert_eq!(reply(&with), Ok(()));
        let window = Window {
            numbers: 1..=3,
            from: 0.0,
            until: 10.0,
        };
        let prompt = window_prompt(
            &info(),
            &transcript(),
            &[],
            &settled,
            &window,
            &[(None, 3)],
            &Chapters::default(),
        );
        assert!(
            prompt.contains("\"money\"")
                && prompt.contains("\"on_topic\"")
                && prompt.contains("Clips on that topic come first"),
            "{prompt}"
        );
        // The ranking scores it again on one scale only when a topic was asked for.
        assert!(
            ranking_schema(false)["properties"]["clips"]["items"]["properties"]
                .get("on_topic")
                .is_none()
        );
        assert!(
            ranking_schema(true)["properties"]["clips"]["items"]["required"]
                .as_array()
                .unwrap()
                .contains(&json!("on_topic"))
        );
        assert!(
            ranking_prompt(&transcript(), &[], Some("money"), &Chapters::default())
                .contains("\"on_topic\"")
        );
        assert!(
            !ranking_prompt(&transcript(), &[], None, &Chapters::default()).contains("on_topic")
        );
    }

    #[test]
    fn the_chapters_of_a_video_are_listed_and_marked_in_the_transcript_and_a_video_without_any_is_asked_as_before(
    ) {
        let at = |start: f64, end: f64, title: &str| crate::intake::Chapter {
            start,
            end,
            title: title.into(),
        };
        let chapters = Chapters::new(&[
            at(0.0, 3700.0, "Hello Tigers"),
            at(3700.0, 7000.0, "Why Lions Win"),
        ]);
        let window = Window {
            numbers: 1..=3,
            from: 3.0,
            until: 3741.0,
        };
        let with = window_prompt(
            &info(),
            &transcript(),
            &[],
            &settled(),
            &window,
            &[(None, 4)],
            &chapters,
        );
        assert!(
            with.contains("Chapter 2 [1:01:40-1:56:40] Why Lions Win"),
            "{with}"
        );
        assert!(with.contains("Transcript:\n== Chapter 1: Hello Tigers ==\n1 [0:00:03]    Hello everyone.\n== Chapter 2: Why Lions Win ==\n2 [1:02:05]    No way!\n3 [1:02:20]    Okay.\n"), "{with}");
        assert!(with.contains("Never copy a chapter name as a clip's title"));
        assert!(with.contains("a clip starts and ends inside one chapter"));
        // No chapters: nothing about them, and the request is the one that was always made.
        let without = window_prompt(
            &info(),
            &transcript(),
            &[],
            &settled(),
            &window,
            &[(None, 4)],
            &Chapters::default(),
        );
        assert!(!without.to_lowercase().contains("chapter"), "{without}");
        assert!(without
            .contains("Transcript:\n1 [0:00:03]    Hello everyone.\n2 [1:02:05]    No way!\n"));
    }
}
