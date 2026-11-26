//! Replays the model's saved answers (`pick-answers.json` of a video's work folder) through the checks, with no model and no cost, to see
//! what the checks do to the ends of the clips: `CLIPKIT_REPLAY=<video folder>[:<folder>...] CLIPKIT_REPLAY_OUT=<file> cargo test -p
//! clipkit-engine replay_saved_answers -- --ignored --nocapture`. It writes one line per candidate the model named, as JSON: where the clip
//! ends after the checks (or why it was thrown out), so that two versions of the checks can be set side by side.

#[cfg(test)]
mod tests {
    use super::super::checks::{refine_with, Dropped};
    use super::super::{settings, windows, Candidate, Settled};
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
            let talkers = crate::speech::speakers::of_sentences(&crate::speech::speakers::read(&folder), sentences);
            let plan = windows::plan(sentences, settled.from, settled.to);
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
                        if std::env::var_os("CLIPKIT_REPLAY_NO_VOICES").is_some() { &[] } else { &talkers },
                        &settled,
                        opening.as_ref(),
                        &mut dropped,
                    );
                    let line = match drafts.first() {
                        Some(draft) => json!({
                            "video": video, "model_first": clip.first, "model_last": clip.last, "kind": clip.length_kind,
                            "first": draft.first, "last": draft.last,
                            "seconds": draft.end(sentences) - draft.start(sentences),
                            "last_text": sentences[draft.last - 1].text, "dangling": draft.dangling_end, "note": draft.note,
                        }),
                        None => json!({
                            "video": video, "model_first": clip.first, "model_last": clip.last, "kind": clip.length_kind,
                            "dropped": serde_json::to_value(&dropped).unwrap(),
                        }),
                    };
                    writeln!(out, "{line}").unwrap();
                }
            }
        }
    }
}
