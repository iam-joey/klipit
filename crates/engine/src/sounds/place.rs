//! From the rules to cues: read the clip's cuts, highlighted words and tagged
//! punchlines, and decide which sounds go where. Nothing here plays a sound.
//!
//! Every possible sound is a candidate with a priority: a sound on a tagged
//! punchline (2) beats one on a picture event (1: the opening, a jump cut),
//! which beats a pop on a highlighted word (0). Then the candidates are thinned,
//! best first, so no two start closer than the rules' minimum gap. Cues a person
//! added (marked `manual`) are never thinned, and the others keep away from them.

use std::collections::HashSet;

use super::library::{Kind, Library};
use super::rules::{Edge, Rules};
use crate::clips::{caption, ClipFile, CueSource, SoundCue, Timeline};
use crate::picks::norm;

/// When `cue` starts playing, in seconds into the clip. A sound starts as early as its own peak (a riser's is its end), so that
/// its moment lands on the cue's. `None` when the library has no such sound or the moment was cut out.
pub fn starts(cue: &SoundCue, library: &Library, timeline: &Timeline) -> Option<f64> {
    let sound = library.find(&cue.name)?;
    let moment = timeline.clip_time(cue.at)?;
    Some((moment - sound.peak).max(0.0))
}

struct Candidate {
    cue: SoundCue,
    start: f64,
    priority: u8,
}

/// The cues for `clip` by `rules`, in the order they play. Cues a person added stay as they are.
pub fn plan(clip: &ClipFile, library: &Library, rules: &Rules) -> Vec<SoundCue> {
    // A clip with a style's edit recipe has its sounds from the recipe (which puts them where the clip's own beats are): planning keeps those
    // and a person's own, and adds none of the rules'.
    if clip.recipe.as_ref().is_some_and(|recipe| recipe.edit.is_some()) {
        return clip
            .sounds
            .cues
            .iter()
            .filter(|cue| matches!(cue.by, CueSource::Manual | CueSource::Recipe))
            .cloned()
            .collect();
    }
    let timeline = Timeline::new(clip);
    let mut found: Vec<Candidate> = Vec::new();
    let mut add = |at: f64, kind: Kind, by: CueSource, priority: u8| {
        let Some(sound) = library.first_of(kind) else {
            return;
        };
        let cue = SoundCue::new(at, sound.name.clone(), by);
        if let Some(start) = starts(&cue, library, &timeline) {
            found.push(Candidate {
                cue,
                start,
                priority,
            });
        }
    };

    if let Some(card) = &clip.scorecard {
        let big = card
            .scores
            .is_some_and(|scores| scores.moment >= rules.riser.moment_score_at_least);
        let mut risen = false;
        for punchline in &card.punchlines {
            let Some(kind) = rules.sound_for(punchline.kind) else {
                continue;
            };
            let at = match rules.punchline.edge {
                Edge::Start => punchline.start,
                Edge::End => punchline.end,
                Edge::LastWord => clip
                    .words
                    .iter()
                    .rev()
                    .find(|word| {
                        word.start >= punchline.start - 1e-6 && word.end <= punchline.end + 1e-6
                    })
                    .map_or(punchline.end, |word| word.start),
            };
            add(at, kind, CueSource::Tagged, 2);
            if big
                && !(risen && rules.riser.first_only)
                && rules
                    .riser
                    .before
                    .iter()
                    .any(|name| name == punchline.kind.name())
            {
                add(at, rules.riser.sound, CueSource::Tagged, 2);
                risen = true;
            }
        }
    }

    if clip.sounds.auto {
        add(
            timeline.source_time(0.0),
            rules.opening.sound,
            CueSource::Auto,
            1,
        );
        for index in 0..clip.kept.len().saturating_sub(1) {
            add(
                timeline.source_time((timeline.part_end(index) - rules.jump_cut.lead).max(0.0)),
                rules.jump_cut.sound,
                CueSource::Auto,
                1,
            );
        }
        let keywords: HashSet<String> = clip
            .captions
            .keywords
            .iter()
            .map(|word| norm(word))
            .collect();
        let highlighted = clip
            .words
            .iter()
            .filter(|word| caption(word).is_some_and(|text| keywords.contains(&norm(text))));
        for word in highlighted
            .skip(rules.highlight.every.saturating_sub(1))
            .step_by(rules.highlight.every.max(1))
        {
            add(word.start, rules.highlight.sound, CueSource::Auto, 0);
        }
    }

    let mut kept: Vec<(f64, SoundCue)> = clip
        .sounds
        .cues
        .iter()
        .filter(|cue| cue.by == CueSource::Manual)
        .map(|cue| {
            (
                starts(cue, library, &timeline).unwrap_or(cue.at),
                cue.clone(),
            )
        })
        .collect();
    found.sort_by(|a, b| {
        b.priority
            .cmp(&a.priority)
            .then(a.start.total_cmp(&b.start))
    });
    for candidate in found {
        if kept
            .iter()
            .all(|(start, _)| (candidate.start - start).abs() >= rules.min_gap)
        {
            kept.push((candidate.start, candidate.cue));
        }
    }
    kept.sort_by(|a, b| a.0.total_cmp(&b.0));
    kept.into_iter().map(|(_, cue)| cue).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clips::tests::made;
    use crate::clips::{ClipWord, Span};

    fn rules() -> Rules {
        Rules::built_in()
    }

    fn library() -> Library {
        Library::starter().unwrap()
    }

    fn shown(cues: &[SoundCue], clip: &ClipFile) -> Vec<(String, f64)> {
        let (timeline, library) = (Timeline::new(clip), library());
        cues.iter()
            .map(|cue| {
                (
                    cue.name.clone(),
                    (starts(cue, &library, &timeline).unwrap() * 100.0).round() / 100.0,
                )
            })
            .collect()
    }

    #[test]
    fn a_clip_gets_a_hit_to_open_and_a_sound_on_its_punchline_and_nothing_within_a_gap_of_them() {
        let clip = made();
        let cues = plan(&clip, &library(), &rules());
        // The whooshes at 0.34 and 2.08 are too close to the hit and the boom; the boom is on "wild", the last word.
        assert_eq!(
            shown(&cues, &clip),
            [("impact".into(), 0.0), ("boom".into(), 1.66)]
        );
        assert_eq!(
            (cues[0].by, cues[1].by),
            (CueSource::Auto, CueSource::Tagged)
        );
        assert!((cues[1].at - 12.0).abs() < 1e-9);
    }

    #[test]
    fn a_whoosh_goes_over_every_jump_cut_a_pop_on_every_third_highlighted_word_and_a_tagged_sound_wins(
    ) {
        let mut clip = made();
        clip.scorecard.as_mut().unwrap().punchlines.clear();
        // Three long parts, so nothing is thinned.
        clip.kept = vec![
            Span {
                start: 10.0,
                end: 14.0,
            },
            Span {
                start: 20.0,
                end: 24.0,
            },
            Span {
                start: 30.0,
                end: 34.0,
            },
        ];
        let said = [
            ("wild", 10.5),
            ("so", 11.0),
            ("wild", 12.0),
            ("wild", 13.0),
            ("wild", 20.5),
            ("so", 21.0),
            ("wild", 22.0),
            ("wild", 23.0),
            ("so", 31.0),
        ];
        clip.words = said
            .iter()
            .map(|&(text, start)| ClipWord {
                text: text.into(),
                start,
                end: start + 0.3,
                confidence: 1.0,
                fix: None,
            })
            .collect();
        clip.video.duration = 100.0;
        let rules = rules();
        let cues = plan(&clip, &library(), &rules);
        let names: Vec<(&str, CueSource)> =
            cues.iter().map(|cue| (cue.name.as_str(), cue.by)).collect();
        // A hit, a whoosh over each of the two cuts, and a pop on the third and sixth of the six highlighted words.
        assert_eq!(
            names.iter().filter(|(name, _)| *name == "impact").count(),
            1
        );
        assert_eq!(
            names.iter().filter(|(name, _)| *name == "whoosh").count(),
            2
        );
        assert_eq!(names.iter().filter(|(name, _)| *name == "pop").count(), 2);
        let pops: Vec<f64> = cues
            .iter()
            .filter(|cue| cue.name == "pop")
            .map(|cue| cue.at)
            .collect();
        assert_eq!(pops, [13.0, 23.0]);
        let whooshes: Vec<f64> = cues
            .iter()
            .filter(|cue| cue.name == "whoosh")
            .map(|cue| cue.at)
            .collect();
        assert_eq!(whooshes, [13.8, 23.8]);

        // A punchline sound on top of the third highlighted word's pop wins the place.
        clip.scorecard
            .as_mut()
            .unwrap()
            .punchlines
            .push(crate::picks::Punchline {
                kind: crate::picks::TagKind::Bust,
                words: "x".into(),
                start: 12.8,
                end: 13.1,
            });
        let cues = plan(&clip, &library(), &rules);
        assert!(
            cues.iter().any(|cue| cue.name == "fail")
                && !cues.iter().any(|cue| cue.name == "pop" && cue.at == 13.0)
        );
        let timeline = Timeline::new(&clip);
        let starts: Vec<f64> = cues
            .iter()
            .filter_map(|cue| super::starts(cue, &library(), &timeline))
            .collect();
        assert!(
            starts
                .windows(2)
                .all(|pair| pair[1] - pair[0] >= rules.min_gap - 1e-9),
            "{starts:?}"
        );
    }

    #[test]
    fn a_riser_ends_exactly_on_the_big_moment_it_leads_into() {
        let mut clip = made();
        clip.kept = vec![Span {
            start: 0.0,
            end: 30.0,
        }];
        clip.cuts.clear();
        clip.sounds.auto = false;
        clip.scorecard
            .as_mut()
            .unwrap()
            .scores
            .as_mut()
            .unwrap()
            .moment = 9;
        let punchline = &mut clip.scorecard.as_mut().unwrap().punchlines[0];
        (punchline.start, punchline.end) = (19.0, 20.0);
        let library = library();
        let cues = plan(&clip, &library, &rules());
        assert_eq!(
            cues.iter().map(|cue| cue.name.as_str()).collect::<Vec<_>>(),
            ["riser", "boom"]
        );
        let timeline = Timeline::new(&clip);
        let riser = library.find("riser").unwrap();
        assert!(
            (starts(&cues[0], &library, &timeline).unwrap() + riser.seconds() - 20.0).abs() < 1e-9
        );
        // A clip whose moment is not big gets none.
        clip.scorecard
            .as_mut()
            .unwrap()
            .scores
            .as_mut()
            .unwrap()
            .moment = 7;
        assert_eq!(plan(&clip, &library, &rules()).len(), 1);
    }

    #[test]
    fn automatic_cues_can_be_turned_off_and_a_cue_a_person_added_is_kept() {
        let mut clip = made();
        clip.sounds.auto = false;
        assert_eq!(
            plan(&clip, &library(), &rules())
                .iter()
                .map(|cue| cue.name.as_str())
                .collect::<Vec<_>>(),
            ["boom"]
        );
        // A cue of a person's own, close to the boom: it stays, and the boom (which is not theirs) gives way.
        clip.sounds
            .cues
            .push(SoundCue::new(12.4, "ding", CueSource::Manual));
        let cues = plan(&clip, &library(), &rules());
        assert_eq!(
            cues.iter()
                .map(|cue| (cue.name.as_str(), cue.by))
                .collect::<Vec<_>>(),
            [("ding", CueSource::Manual)]
        );
    }
}
