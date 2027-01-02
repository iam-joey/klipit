//! The checker: a clip file that cannot be drawn is refused with a plain reason,
//! before anything is made from it.

use std::path::Path;

use anyhow::Result;

use super::{ClipFile, Fix, VERSION};
use crate::export::plan::readings;
use crate::problem::{Code, Problem, OWN_FILE};

/// How far the kept parts may be moved about: each step back in the video is a join the export cannot read straight through, and each reading of the
/// picture file it must have open at once is a decoder of its own (about 28 MB at 1080p). The editor's document is held to the same two numbers
/// (`packages/editdoc`).
const MOST_STEPS_BACK: usize = 20;
const MOST_READINGS: usize = 8;
/// The most effects a clip file has: every pair of them is compared, and each is drawn.
const MOST_EFFECTS: usize = 2000;

/// Refuses a clip file that is broken, saying why.
pub fn check(clip: &ClipFile) -> Result<()> {
    match broken(clip) {
        Some(reason) => Err(broken_problem(None, &reason).into()),
        None => Ok(()),
    }
}

/// The problem to show for a clip file that is broken for `reason`, naming the file when it is known.
pub(super) fn broken_problem(file: Option<&Path>, reason: &str) -> Problem {
    let which = file.map_or("This clip file".to_string(), |path| {
        format!("The clip file {}", path.display())
    });
    Problem::new(Code::BadFile, format!("{which} is broken: {reason}."))
        .fix("Make the clip again, or put back an earlier copy of the file.")
        .about(OWN_FILE)
}

/// What is wrong with `clip`, as the end of the sentence "This clip file is broken: ...", if anything.
pub(super) fn broken(clip: &ClipFile) -> Option<String> {
    if clip.version != VERSION {
        return Some(format!(
            "it is version {}, and this Clipkit reads version {VERSION}",
            clip.version
        ));
    }
    if clip.id.trim().is_empty() {
        return Some("it has no name".into());
    }
    if !is_plain_name(&clip.id) {
        return Some(
            "its name is not a plain name (it has a slash or an odd character in it)".into(),
        );
    }
    let video = &clip.video;
    if video.key.trim().is_empty() {
        return Some("it does not say which video it comes from".into());
    }
    if video.duration <= 0.0 || video.width == 0 || video.height == 0 {
        return Some("it does not say how long or how big its video is".into());
    }
    kept_fault(clip)
        .or_else(|| words_fault(clip))
        .or_else(|| hook_fault(clip))
        .or_else(|| hook_words_fault(clip))
        .or_else(|| parts_fault(clip))
        .or_else(|| post_fault(clip))
        .or_else(|| best_moment_fault(clip))
        .or_else(|| extras_fault(clip))
        .or_else(|| super::overlay::fault(clip))
        .or_else(|| super::motion::fault(clip))
        .or_else(|| steps_fault(clip))
}

/// Is `id` a name that is safe to be a file or folder name inside a video's work folder? The id names the clip's files, and a
/// caption folder is made from it by the caption program, so it must not hold a path, a control character or be very long.
pub fn is_plain_name(id: &str) -> bool {
    !matches!(id, "." | "..")
        && id.len() <= 200
        && !id
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\' || c == ':')
}

/// As the edit document limits them (`packages/editdoc/src/validate.ts`).
fn hook_words_fault(clip: &ClipFile) -> Option<String> {
    let words = clip.hook_words.as_ref()?;
    let count = words.text.split_whitespace().count();
    let fits = (1..=8).contains(&count) && words.text.chars().count() <= 60 && (0.5..=3.0).contains(&words.seconds);
    (!fits).then(|| "the words it opens with are more than they may be, or on for too long".into())
}

fn kept_fault(clip: &ClipFile) -> Option<String> {
    if clip.kept.is_empty() {
        return Some("it keeps nothing of the video".into());
    }
    for (index, span) in clip.kept.iter().enumerate() {
        let number = index + 1;
        if span.end <= span.start {
            return Some(format!("kept part {number} ends before it starts"));
        }
        if span.start < 0.0 || span.end > clip.video.duration {
            return Some(format!("kept part {number} reaches outside the video"));
        }
    }
    // The parts may play in any order (a moment may have been moved), but each moment of the video only once.
    let mut by_start: Vec<usize> = (0..clip.kept.len()).collect();
    by_start.sort_by(|&a, &b| clip.kept[a].start.total_cmp(&clip.kept[b].start));
    if let Some(pair) = by_start.windows(2).find(|pair| clip.kept[pair[1]].start < clip.kept[pair[0]].end) {
        return Some(format!("kept parts {} and {} show the same moment of the video", pair[0].min(pair[1]) + 1, pair[0].max(pair[1]) + 1));
    }
    let back = clip.kept.windows(2).filter(|pair| pair[1].start < pair[0].start).count();
    let open = readings(clip.kept.iter().map(|span| (span.start * 1000.0).round() as i64)).into_iter().max().map_or(0, |last| last + 1);
    if back > MOST_STEPS_BACK || open > MOST_READINGS {
        return Some(format!("its kept parts are moved about too much (more than {MOST_STEPS_BACK} steps back, or {MOST_READINGS} readings of the video at once)"));
    }
    if clip.cuts.len() != clip.kept.len() - 1 {
        return Some(format!(
            "it keeps {} parts and so needs {} cuts between them, but has {}",
            clip.kept.len(),
            clip.kept.len() - 1,
            clip.cuts.len()
        ));
    }
    for (index, cut) in clip.cuts.iter().enumerate() {
        let (left, right) = (&clip.kept[index], &clip.kept[index + 1]);
        if cut.earliest > left.end || cut.latest < right.start {
            return Some(format!(
                "cut {} lies outside the room it is allowed to move in",
                index + 1
            ));
        }
    }
    None
}

fn words_fault(clip: &ClipFile) -> Option<String> {
    let mut before = f64::MIN;
    for (index, word) in clip.words.iter().enumerate() {
        let number = index + 1;
        if word.end < word.start {
            return Some(format!("word {number} ends before it starts"));
        }
        if word.start < before {
            return Some(format!("word {number} comes before the word before it"));
        }
        before = word.start;
        if !(0.0..=1.0).contains(&word.confidence) {
            return Some(format!("word {number} has a confidence outside 0 to 1"));
        }
        if let Some(Fix::Text { text, .. }) = &word.fix {
            if text.trim().is_empty() {
                return Some(format!(
                    "word {number} has a fix with no text; a word left out is a removal"
                ));
            }
        }
    }
    None
}

fn hook_fault(clip: &ClipFile) -> Option<String> {
    let hook = &clip.hook;
    if hook.lines.is_empty() || hook.lines.iter().any(|line| line.trim().is_empty()) {
        return Some("the hook title has an empty line, or none".into());
    }
    let words: usize = hook
        .lines
        .iter()
        .map(|line| line.split_whitespace().count())
        .sum();
    if let Some(number) = hook.highlight.iter().find(|&&number| number >= words) {
        return Some(format!(
            "the hook highlights word {number}, but the title has only {words} words"
        ));
    }
    let mut seen = hook.highlight.clone();
    seen.sort_unstable();
    seen.dedup();
    (seen.len() != hook.highlight.len()).then(|| "the hook highlights the same word twice".into())
}

/// The most characters Instagram takes in a caption.
pub const POST_MOST: usize = 2200;

fn post_fault(clip: &ClipFile) -> Option<String> {
    let post = clip.post.as_deref()?;
    if post.trim().is_empty() {
        return Some("the post caption is empty, which is no caption at all".into());
    }
    (post.chars().count() > POST_MOST).then(|| format!("the post caption is over {POST_MOST} characters, which Instagram does not take"))
}

/// A best moment that is no stretch of the video. One that a later cut ran through is not broken: it is only not shown first (`ClipFile::lead`).
fn best_moment_fault(clip: &ClipFile) -> Option<String> {
    let moment = clip.best_moment.as_ref()?;
    if moment.end <= moment.start {
        return Some("its best moment ends before it starts".into());
    }
    (moment.start < 0.0 || moment.end > clip.video.duration).then(|| "its best moment reaches outside the video".into())
}

fn parts_fault(clip: &ClipFile) -> Option<String> {
    let Some(first) = clip.parts.first() else {
        return Some("it has no parts to say how the picture is laid out".into());
    };
    if first.start > clip.extent().0 {
        return Some("the first layout part starts after the clip does".into());
    }
    let mut before = f64::MIN;
    for (index, part) in clip.parts.iter().enumerate() {
        let number = index + 1;
        if part.start <= before {
            return Some(format!(
                "layout part {number} does not start after the one before it"
            ));
        }
        before = part.start;
        if part.layout.trim().is_empty() {
            return Some(format!("layout part {number} has no layout"));
        }
        if part
            .speaker
            .as_deref()
            .is_some_and(|speaker| speaker.trim().is_empty())
        {
            return Some(format!("layout part {number} has a speaker with no name"));
        }
        for (name, rect) in &part.crop {
            let inside = u64::from(rect.x) + u64::from(rect.width) <= u64::from(clip.video.width)
                && u64::from(rect.y) + u64::from(rect.height) <= u64::from(clip.video.height);
            if rect.width == 0 || rect.height == 0 || !inside {
                return Some(format!("the \"{name}\" crop of layout part {number} is empty or reaches outside the picture"));
            }
        }
    }
    None
}

fn extras_fault(clip: &ClipFile) -> Option<String> {
    if clip.captions.style.trim().is_empty() {
        return Some("it has no caption style".into());
    }
    let inside = |time: f64| (0.0..=clip.video.duration).contains(&time);
    if clip
        .zooms
        .iter()
        .any(|zoom| zoom.zoom <= 0.0 || !inside(zoom.at))
    {
        return Some("a zoom is not a positive amount, or is outside the video".into());
    }
    if clip.mature.iter().any(|range| !(range.start.is_finite() && range.end.is_finite() && range.start < range.end && inside(range.start) && inside(range.end))) {
        return Some("an 18+ stretch is empty, or is outside the video".into());
    }
    if clip.effects.len() > MOST_EFFECTS {
        return Some(format!("it has more than {MOST_EFFECTS} effects"));
    }
    if let Some(reason) = clip
        .effects
        .iter()
        .find_map(|effect| effect.fault(clip.video.duration))
        .or_else(|| super::effects::list_fault(&clip.effects))
    {
        return Some(format!("an effect is not right: {reason}"));
    }
    if let Some(reason) = clip.recipe.as_ref().and_then(super::Recipe::fault) {
        return Some(format!("its style settings are not right: {reason}"));
    }
    if clip
        .sounds
        .cues
        .iter()
        .any(|cue| cue.name.trim().is_empty() || !inside(cue.at))
    {
        return Some("a sound cue has no name, or is outside the video".into());
    }
    let loud = |volume: f64| volume.is_finite() && volume >= 0.0;
    if !loud(clip.sounds.volume) || clip.sounds.cues.iter().any(|cue| !loud(cue.volume)) {
        return Some("a sound volume is not a number from zero up".into());
    }
    if let Some(reason) = clip.music.as_ref().and_then(super::Music::fault) {
        return Some(reason);
    }
    let card = clip.scorecard.as_ref()?;
    if card.punchlines.iter().any(|punchline| {
        punchline.end < punchline.start || !inside(punchline.start) || !inside(punchline.end)
    }) {
        return Some(
            "a punchline on the scorecard ends before it starts, or is outside the video".into(),
        );
    }
    if card.scores.is_some_and(|scores| {
        [
            scores.hook,
            scores.moment,
            scores.stands_alone,
            scores.energy,
            scores.share,
        ]
        .iter()
        .any(|&score| score > 10)
    }) {
        return Some("a score on the scorecard is above 10".into());
    }
    (!(0.0..=10.0).contains(&card.total))
        .then(|| "the total on the scorecard is outside 0 to 10".into())
}

fn steps_fault(clip: &ClipFile) -> Option<String> {
    let bad = clip.steps.iter().position(|step| {
        step.changes.is_empty()
            || step
                .changes
                .iter()
                .any(|change| !change.path.starts_with('/'))
    })?;
    Some(format!(
        "step {} of its history is empty or does not say what it changed",
        bad + 1
    ))
}

#[cfg(test)]
mod tests {
    use super::super::tests::made;
    use super::super::{Rect, Span};
    use super::*;

    /// The reason `change` makes a good clip file broken.
    fn reason(change: impl FnOnce(&mut ClipFile)) -> String {
        let mut clip = made();
        change(&mut clip);
        broken(&clip).expect("the change should break the clip")
    }

    #[test]
    fn a_clip_as_made_passes() {
        assert_eq!(broken(&made()), None);
    }

    /// What the editor's one lowering writes (`packages/editdoc`, whose own tests keep this file up to date) is a clip file this engine reads and takes.
    #[test]
    fn what_the_editor_lowers_a_document_to_is_read_and_taken() {
        let clips: Vec<ClipFile> = serde_json::from_str(include_str!("../../../../packages/editdoc/test/fixtures/lowered.json")).unwrap();
        assert!(clips.len() > 3);
        for clip in &clips {
            assert_eq!(broken(clip), None, "{}", clip.id);
        }
    }

    #[test]
    fn says_in_plain_words_what_is_wrong() {
        assert!(reason(|clip| clip.version = 7).contains("version 7"));
        assert!(reason(|clip| clip.id = " ".into()).contains("no name"));
        for id in ["../../x", "a/b", "..", "a\\b", "x\0y", "name:with:colons"] {
            assert!(
                reason(|clip| clip.id = id.into()).contains("not a plain name"),
                "{id:?}"
            );
        }
        assert_eq!(
            broken(&{
                let mut clip = made();
                clip.id = "3-kai-waited-13-years-für-日本語".into();
                clip
            }),
            None
        );
        assert!(reason(|clip| clip.video.duration = 0.0).contains("how long"));
        assert!(reason(|clip| clip.kept.clear()).contains("keeps nothing"));
        assert!(reason(|clip| clip.kept[0].end = 1.0).contains("kept part 1 ends before it starts"));
        assert!(reason(|clip| clip.kept[2].end = 500.0)
            .contains("kept part 3 reaches outside the video"));
        assert!(reason(|clip| clip.kept[1] = Span {
            start: 9.9,
            end: 12.0
        })
        .contains("kept parts 1 and 2 show the same moment"));
        // A part moved in front of the ones before it in the video is no fault.
        assert_eq!(
            broken(&{
                let mut clip = made();
                clip.kept.rotate_right(1);
                clip.cuts.rotate_right(1);
                (clip.cuts[0].earliest, clip.cuts[0].latest) = (clip.kept[0].end, clip.kept[1].start);
                (clip.cuts[1].earliest, clip.cuts[1].latest) = (clip.kept[1].end, clip.kept[2].start);
                clip
            }),
            None
        );
        assert!(reason(|clip| {
            clip.cuts.pop();
        })
        .contains("needs 2 cuts between them, but has 1"));
        assert!(reason(|clip| clip.cuts[0].earliest = 99.0).contains("cut 1 lies outside the room"));
        assert!(reason(|clip| clip.words[3].end = 0.0).contains("word 4 ends before it starts"));
        assert!(reason(|clip| clip.words[3].confidence = 1.5).contains("confidence"));
        assert!(
            reason(|clip| clip.words[3].fix = Some(Fix::Text { text: " ".into() }))
                .contains("a word left out is a removal")
        );
        assert!(reason(|clip| clip.hook.lines = vec![String::new()]).contains("hook title"));
        assert!(reason(|clip| clip.hook.highlight = vec![9]).contains("only 4 words"));
        assert!(reason(|clip| clip.hook.highlight = vec![1, 1]).contains("twice"));
        assert!(reason(|clip| clip.parts.clear()).contains("no parts"));
        assert!(reason(|clip| clip.parts[0].start = 50.0).contains("starts after the clip does"));
        assert!(reason(|clip| {
            clip.parts[0].crop.insert(
                "picture".into(),
                Rect {
                    x: 1900,
                    y: 0,
                    width: 100,
                    height: 100,
                },
            );
        })
        .contains("\"picture\" crop"));
        assert!(reason(|clip| clip.captions.style.clear()).contains("caption style"));
        assert!(
            reason(|clip| clip.sounds.cues.push(super::super::SoundCue::new(
                1.0,
                "",
                super::super::CueSource::Manual
            )))
            .contains("sound cue")
        );
        assert!(
            reason(|clip| clip.scorecard.as_mut().unwrap().punchlines.push(
                crate::picks::Punchline {
                    kind: crate::picks::TagKind::Bust,
                    words: "x".into(),
                    start: 3.0,
                    end: 2.0
                }
            ))
            .contains("punchline")
        );
        assert!(reason(|clip| clip.scorecard.as_mut().unwrap().total = 11.0).contains("total"));
    }

    #[test]
    fn a_refusal_is_a_problem_with_the_reason_in_its_message() {
        let mut clip = made();
        clip.kept.clear();
        let problem = Problem::of(&check(&clip).unwrap_err());
        assert_eq!((problem.code, problem.subject.as_deref()), (Code::BadFile, Some(OWN_FILE)));
        assert_eq!(
            problem.message,
            "This clip file is broken: it keeps nothing of the video."
        );
        assert!(problem.fix.is_some());
    }
}
