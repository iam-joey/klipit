//! What the model is asked, and the shape its answers must have.
//!
//! The judgement itself (what makes a good clip, how to score) lives in the
//! prompt files, one per kind of video. What is here is the part that does not
//! change from one kind to the next: the task, the options the person chose,
//! the transcript, and the reply format.

use serde_json::{json, Value};

use super::checks::Draft;
use super::settings;
use super::windows::Window;
use super::{Category, HookType, Settled, TagKind};
use crate::intake::VideoInfo;
use crate::moments::{self, Moment};
use crate::music::Mood;
use crate::speech::Transcript;

/// A window is asked for this many times the clips its share of the video
/// needs. Good moments bunch up (one stretch of a stream can hold a third of
/// the best clips), and the checks and the ranking cut the pool back afterwards.
const EXTRA: f64 = 3.0;
const FEWEST_ASKED: usize = 3;

/// How many clips to ask for from a window that is `window_seconds` long, in
/// a part of the video that is `span` seconds long.
pub fn asked_for(settled: &Settled, window_seconds: f64, span: f64) -> usize {
    let share = settled.count as f64 * window_seconds / span;
    FEWEST_ASKED.max((EXTRA * share).ceil() as usize)
}

/// The most clips a reply may hold for one part of the video, and for the ranking of all of them: a reply made by a transcript that
/// talks the model into answering with thousands is refused (and asked for again), not worked through.
const MOST_CLIPS: u64 = 200;
const MOST_RANKED: u64 = 5000;

/// The fields of one clip in the model's reply.
fn clip_schema(categories: &[Category]) -> Value {
    let score = json!({"type": "integer", "minimum": 0, "maximum": 10});
    let names: Vec<&str> = categories.iter().map(|category| category.name()).collect();
    let kinds: Vec<&str> = TagKind::ALL.iter().map(|kind| kind.name()).collect();
    let hooks: Vec<&str> = HookType::ALL.iter().map(|hook| hook.name()).collect();
    let moods: Vec<&str> = Mood::ALL.iter().map(|mood| mood.name()).collect();
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["first", "last", "category", "scores", "title", "reason", "hook_type", "share_reason", "mood", "punchlines", "keywords", "sponsor_or_intro", "risky"],
        "properties": {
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
        }
    })
}

pub fn window_schema(settled: &Settled) -> Value {
    json!({"type": "object", "additionalProperties": false, "required": ["clips"], "properties": {"clips": {"type": "array", "maxItems": MOST_CLIPS, "items": clip_schema(&settled.categories)}}})
}

/// The request for one window.
pub fn window_prompt(
    info: &VideoInfo,
    transcript: &Transcript,
    marked: &[Moment],
    settled: &Settled,
    window: &Window,
    wanted: usize,
) -> String {
    let who = info
        .channel
        .as_ref()
        .map(|channel| format!(" by {channel}"))
        .unwrap_or_default();
    let wish = match &settled.instruction {
        Some(instruction) => format!("The person who asked for these clips wants this: \"{instruction}\". Pick only what fits it."),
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
    let lines = moments::lines_for_model(transcript, marked, window.numbers.clone());
    format!(
        "Video: \"{title}\"{who}.\n\
         You are reading the part of it from {from} to {until}.\n\n\
         Choose up to {wanted} clips from this part, best first. {wish} \
         A later step ranks the clips of the whole video against each other, so include every stretch that could be a clip, not only the sure things. Choose fewer, or none, only when this part really has nothing worth watching.\n\
         {only}\
         Each clip runs from the start of its first sentence to the end of its last sentence and must be between {shortest:.0} and {longest:.0} seconds long. \
         The time on a line is when its sentence starts, so the time on the line after the last one is about where the clip ends. Check the length against the times before you answer: clips outside the range are thrown away.\n\
         Name each clip by sentence numbers (the number at the start of every line): \"first\" is its first sentence and \"last\" its last. Never write a time. \
         Start on a sentence that makes sense without the one before it, and end on the sentence that completes the thought. Clips must not overlap.\n\n\
         Lines marked >> fall in a stretch that a program found loud or lively, so someone is often reacting there even when the words are few (game noise, shouting, laughter). Look closely at those stretches. They are only a hint, though: read all of the transcript, because a good quiet moment is as welcome as a loud one, and a loud moment with nothing behind it is not a clip.\n\n\
         Transcript:\n{lines}",
        title = info.title,
        from = moments::clock(window.from),
        until = moments::clock(window.until),
        shortest = settled.shortest,
        longest = settled.longest,
    )
}

/// The request that scores every candidate again, together, on one scale.
pub fn ranking_prompt(transcript: &Transcript, drafts: &[Draft]) -> String {
    let mut text = format!(
        "Below are {} candidate clips from different parts of one long video. Each was scored by someone who read only its own part, so their scores cannot be compared with each other. \
         Read them all, then score every clip again, all five scores, on one common scale. The same quality must get the same score wherever the clip came from. \
         Use the whole range: only a few clips deserve an 8 or more on any score. Return every clip, by its id.\n",
        drafts.len()
    );
    for (index, draft) in drafts.iter().enumerate() {
        let spoken: Vec<&str> = (draft.first..=draft.last)
            .map(|number| transcript.sentences[number - 1].text.as_str())
            .collect();
        text.push_str(&format!(
            "\nid {}: {} \"{}\" (opening: {}; why: {})\n{}\n",
            index + 1,
            draft.category.label(),
            draft.title,
            draft.hook_type.map_or("unknown", |hook| hook.name()),
            draft.reason,
            spoken.join(" ")
        ));
    }
    text
}

pub fn ranking_schema() -> Value {
    let score = json!({"type": "integer", "minimum": 0, "maximum": 10});
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["clips"],
        "properties": {"clips": {"type": "array", "maxItems": MOST_RANKED, "items": {
            "type": "object",
            "additionalProperties": false,
            "required": ["id", "hook", "moment", "stands_alone", "energy", "share"],
            "properties": {"id": {"type": "integer", "minimum": 1}, "hook": score, "moment": score, "stands_alone": score, "energy": score, "share": score}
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
        let prompt = window_prompt(&info(), &transcript(), &[moment], &settled(), &window, 4);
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
            3,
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
        let settled = settled();
        // One window over the whole part: three times the count.
        assert_eq!(asked_for(&settled, 360.0, 360.0), 15);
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
            8
        );
        assert_eq!(asked_for(&settled, 720.0, 7545.0), 3);
    }

    #[test]
    fn replies_are_checked_against_the_schema() {
        let clip = json!({"first": 1, "last": 3, "category": "funny", "scores": {"hook": 9, "moment": 8, "stands_alone": 7, "energy": 6, "share": 5}, "title": "T", "reason": "R", "hook_type": "question", "share_reason": "S", "mood": "hype", "punchlines": [{"kind": "bust", "words": "no way"}], "keywords": [{"sentence": 1, "words": ["way"]}], "sponsor_or_intro": false, "risky": false});
        let schema = window_schema(&settled());
        assert_eq!(
            crate::model::schema::check(&schema, &json!({"clips": [clip.clone()]})),
            Ok(())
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
}
