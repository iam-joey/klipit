//! Replays the model's saved answers (`pick-answers.json` of a video's work folder) through the checks, with no model and no cost, to see
//! what the checks do to the ends of the clips: `CLIPKIT_REPLAY=<video folder>[:<folder>...] CLIPKIT_REPLAY_OUT=<file> cargo test -p
//! clipkit-engine replay_saved_answers -- --ignored --nocapture`. It writes one line per candidate the model named, as JSON: where the clip
//! ends after the checks (or why it was thrown out), so that two versions of the checks can be set side by side. A last line of each
//! video (`"best"`) lists the clips that would be chosen from the model's answers (each window's own scores, no ranking request).
//!
//! With `CLIPKIT_REPLAY_ENDINGS=1` the model is asked (one request, as a run does) whether each clip ends where its thought is finished, and
//! a line (`"endings"`) says what became of each clip. This is the only part that is not free.
//!
//! Every line of a clip the checks kept (and of the clips chosen) carries the best moment the model named for it (`best_moment`: its words and where they are said in the clip), or null.
//!
//! For a gaming video whose signals are in the folder a line (`"shaped"`) says where the shaping puts the start and end of each clip.
//!
//! The video's chapters are read from its `video.json`. `CLIPKIT_REPLAY_INFO=<folder>` reads them from `<folder>/<video id>.json`
//! (what `yt-dlp -J` printed) instead, for a video that was made from a file; `CLIPKIT_REPLAY_NO_CHAPTERS=1` reads none.

#[cfg(test)]
mod tests {
    use super::super::checks::{
        best_first, merge_overlaps, rank, refine_with, shorts_that_land, Dropped,
    };
    use super::super::finish::{self, Check};
    use super::super::{settings, windows, Candidate, Chapters, Settled};
    use crate::speech::Transcript;
    use serde_json::{json, Value};
    use std::io::Write;
    use std::path::PathBuf;

    #[test]
    #[ignore = "needs saved picks: set CLIPKIT_REPLAY"]
    fn replay_saved_answers() {
        let folders = std::env::var("CLIPKIT_REPLAY").expect("CLIPKIT_REPLAY");
        let mut out =
            std::fs::File::create(std::env::var("CLIPKIT_REPLAY_OUT").expect("CLIPKIT_REPLAY_OUT"))
                .unwrap();
        let nowhere = std::env::temp_dir().join("clipkit-replay-no-settings");
        for folder in folders.split(':').map(PathBuf::from) {
            let video = folder.file_name().unwrap().to_string_lossy().to_string();
            let transcript: Transcript = serde_json::from_str(
                &std::fs::read_to_string(folder.join("transcript.json")).unwrap(),
            )
            .unwrap();
            let saved: Value = serde_json::from_str(
                &std::fs::read_to_string(folder.join("pick-answers.json")).unwrap(),
            )
            .unwrap();
            let settled: Settled =
                serde_json::from_value(saved["made_from"]["settled"].clone()).unwrap();
            let sentences = &transcript.sentences;
            // Who says each sentence, when the video's voices were told apart.
            let talkers = crate::speech::speakers::of_sentences(
                &crate::speech::speakers::read(&folder),
                sentences,
            );
            let plan = windows::plan(sentences, settled.from, settled.to);
            let chapters = chapters_of(&folder);
            let mut all = Vec::new();
            let opening = settings::opening(&nowhere, &transcript.language).unwrap();
            for window in saved["windows"].as_array().unwrap() {
                let numbers = plan[window["index"].as_u64().unwrap() as usize]
                    .numbers
                    .clone();
                let clips: Vec<Candidate> =
                    serde_json::from_value(window["clips"].clone()).unwrap();
                for clip in &clips {
                    let mut dropped = Dropped::default();
                    let drafts = refine_with(
                        std::slice::from_ref(clip),
                        numbers.clone(),
                        sentences,
                        &transcript.words,
                        if std::env::var_os("CLIPKIT_REPLAY_NO_VOICES").is_some() {
                            &[]
                        } else {
                            &talkers
                        },
                        &settled,
                        opening.as_ref(),
                        &chapters,
                        &mut dropped,
                    );
                    all.extend(drafts.iter().cloned());
                    let line = match drafts.first() {
                        Some(draft) => json!({
                            "video": video, "title": clip.title.trim(), "model_first": clip.first, "model_last": clip.last, "kind": clip.length_kind,
                            "first": draft.first, "last": draft.last,
                            "seconds": draft.end(sentences) - draft.start(sentences),
                            "last_text": sentences[draft.last - 1].text, "dangling": draft.dangling_end, "note": draft.note,
                            "chapter": draft.chapter, "first_text": sentences[draft.first - 1].text,
                            "best_moment": draft.best_moment,
                        }),
                        None => json!({
                            "video": video, "title": clip.title.trim(), "model_first": clip.first, "model_last": clip.last, "kind": clip.length_kind,
                            "dropped": serde_json::to_value(&dropped).unwrap(),
                        }),
                    };
                    writeln!(out, "{line}").unwrap();
                }
            }
            let weights = settings::weights(&nowhere, &settled.content_type).unwrap();
            let mut dropped = Dropped::default();
            let before = all.len();
            let all = if std::env::var_os("CLIPKIT_REPLAY_NO_SHORT_RULE").is_some() {
                all
            } else {
                shorts_that_land(
                    all,
                    sentences,
                    &talkers,
                    &settled,
                    opening.as_ref(),
                    &chapters,
                    &mut dropped,
                )
            };
            let grown = all
                .iter()
                .filter(|draft| {
                    draft
                        .note
                        .as_deref()
                        .is_some_and(|note| note.contains("was grown"))
                })
                .count();
            let kept: Vec<Value> = all
                .iter()
                .map(|draft| json!({"title": draft.title, "first": draft.first, "last": draft.last, "kind": draft.length_kind, "seconds": draft.end(sentences) - draft.start(sentences), "note": draft.note}))
                .collect();
            writeln!(out, "{}", json!({"video": video, "short_rule": {"candidates": before, "grown": grown, "dropped": dropped.unfinished_short}, "kept": kept})).unwrap();
            let drafts = merge_overlaps(all, sentences, &weights, &mut dropped);
            if std::env::var_os("CLIPKIT_REPLAY_ENDINGS").is_some() {
                let rules = opening.as_ref().expect("opening rules");
                let check = Check {
                    sentences,
                    talkers: &talkers,
                    rules,
                    chapters: &chapters,
                    settled: &settled,
                    language: &transcript.language,
                };
                let asked = check.asked(&drafts, |draft| draft.total(&weights));
                let chosen: Vec<&super::super::checks::Draft> =
                    asked.iter().map(|at| &drafts[*at]).collect();
                let reply = crate::model::ask_json(
                    crate::model::default_provider().unwrap().as_ref(),
                    &check.prompt(&chosen),
                    &finish::schema(chosen.len()),
                    &Default::default(),
                )
                .unwrap();
                let verdicts = finish::verdicts(&reply, chosen.len());
                let mut thrown = Dropped::default();
                let after = check.apply(drafts.clone(), &asked, &verdicts, &mut thrown);
                let lines: Vec<Value> = drafts
                    .iter()
                    .map(|before| {
                        let now = after.iter().find(|draft| draft.first == before.first && draft.title == before.title);
                        let said = asked.iter().position(|at| drafts[*at].first == before.first && drafts[*at].title == before.title).and_then(|slot| verdicts[slot].clone());
                        json!({"first": before.first, "last": before.last, "seconds": before.end(sentences) - before.start(sentences), "last_after": now.map(|draft| draft.last), "seconds_after": now.map(|draft| draft.end(sentences) - draft.start(sentences)), "verdict": said.map(|v| json!({"finished": v.finished, "end": v.end, "there": v.there, "reason": v.reason})), "title": before.title, "note": before.note})
                    })
                    .collect();
                writeln!(out, "{}", json!({"video": video, "endings": lines})).unwrap();
            }
            let (picks, chosen) = best_first(rank(drafts, sentences, &weights), &settled);
            let best: Vec<Value> = picks
                .iter()
                .take(chosen)
                .map(|pick| json!({"first": pick.first, "last": pick.last, "kind": pick.length_kind, "seconds": pick.end - pick.start, "total": pick.total, "chapter": pick.chapter, "title": pick.title, "best_moment": pick.best_moment}))
                .collect();
            writeln!(out, "{}", json!({"video": video, "best": best})).unwrap();
            // A gaming video's clips as the shaping leaves them (its signals are read from the folder): where each starts and ends, and what the shaping said.
            if let Some(signals) =
                crate::gaming::saved(&folder).filter(|_| settled.content_type == "gaming")
            {
                let mut shaped = picks.clone();
                crate::gaming::shape::apply(
                    &mut shaped,
                    &transcript,
                    &signals,
                    signals.seconds as f64,
                );
                let lines: Vec<Value> = picks
                    .iter()
                    .zip(&shaped)
                    .map(|(before, after)| json!({"title": after.title, "picked": [before.start, before.end], "start": after.start, "end": after.end, "seconds": after.end - after.start, "note": after.adjustments.last().map(|said| said.reason.clone())}))
                    .collect();
                writeln!(out, "{}", json!({"video": video, "shaped": lines})).unwrap();
            }
        }
    }

    /// The chapters of the video in `folder`: those of its `video.json`, or of the page's details given in `CLIPKIT_REPLAY_INFO`.
    fn chapters_of(folder: &std::path::Path) -> Chapters {
        if std::env::var_os("CLIPKIT_REPLAY_NO_CHAPTERS").is_some() {
            return Chapters::default();
        }
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(folder.join("video.json")).unwrap())
                .unwrap();
        let info = &saved["info"];
        if let (Some(given), Some(origin)) = (
            std::env::var_os("CLIPKIT_REPLAY_INFO"),
            info["origin"].as_str(),
        ) {
            let id = std::path::Path::new(origin)
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_string();
            let page: Value = serde_json::from_str(
                &std::fs::read_to_string(PathBuf::from(given).join(format!("{id}.json"))).unwrap(),
            )
            .unwrap();
            return Chapters::new(
                &crate::intake::ytdlp::parse_info(&page, origin)
                    .unwrap()
                    .chapters,
            );
        }
        Chapters::new(
            &serde_json::from_value::<Vec<crate::intake::Chapter>>(info["chapters"].clone())
                .unwrap_or_default(),
        )
    }
}
