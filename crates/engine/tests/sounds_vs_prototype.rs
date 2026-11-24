//! The sound cues against the prototype's, on its four hand-tagged test clips (the files in `examples/`,
//! kept in the gaming video's `clips/prototype/gaming-scored` folder).
//!
//! `fixtures/prototype-sound-cues.jsonl` holds what the prototype's placement makes of each clip (made by
//! `prototype/engine/sound_cues.py`, which runs render.py's own grouping and thinning). The hand-tagged beats are
//! the clip file's own cues, so both sides start from the same tagged moments; what is compared is what the rules
//! add around them and how the minimum gap thins them all. This needs the gaming video's clip files in
//! `CLIPKIT_HOME`, so it is ignored by default:
//! `CLIPKIT_HOME=work/home cargo test --release --test sounds_vs_prototype -- --ignored --nocapture`.

use clipkit_engine::clips::{self, Timeline};
use clipkit_engine::paths;
use clipkit_engine::sounds::{plan, starts, Library, Rules};
use serde::Deserialize;

#[derive(Deserialize)]
struct Expected {
    clip: String,
    cues: Vec<(f64, String)>,
}

/// How far apart, in seconds, the same sound may be in the two lists and still be the same cue.
const SAME: f64 = 0.25;

#[test]
#[ignore = "needs the gaming test video's clip files in CLIPKIT_HOME"]
fn cues_match_the_prototypes() {
    let library = Library::starter().unwrap();
    let rules = Rules::load(&paths::home()).unwrap();
    let folder = paths::videos_dir().join("youtube-7mjhCbFi9Wk/clips/prototype/gaming-scored");
    let (mut matched, mut total, mut extra) = (0, 0, 0);
    for line in include_str!("fixtures/prototype-sound-cues.jsonl").lines() {
        let expected: Expected = serde_json::from_str(line).unwrap();
        let clip = clips::load(&folder.join(format!("{}.json", expected.clip))).unwrap();
        let timeline = Timeline::new(&clip);
        let ours: Vec<(f64, String)> = plan(&clip, &library, &rules)
            .iter()
            .filter_map(|cue| {
                starts(cue, &library, &timeline).map(|start| (start, cue.name.clone()))
            })
            .collect();
        let mut unused: Vec<&(f64, String)> = ours.iter().collect();
        let mut report = Vec::new();
        for (time, name) in &expected.cues {
            total += 1;
            let found = unused
                .iter()
                .position(|(start, ours)| ours == name && (start - time).abs() <= SAME);
            match found {
                Some(index) => {
                    matched += 1;
                    report.push(format!(
                        "{name}@{time:.2} = {:+.2}",
                        unused.remove(index).0 - time
                    ));
                }
                None => report.push(format!("{name}@{time:.2} MISSING")),
            }
        }
        extra += unused.len();
        println!(
            "{:42} {}  | not in the prototype: {:?}",
            expected.clip,
            report.join(", "),
            unused
                .iter()
                .map(|(t, n)| format!("{n}@{t:.2}"))
                .collect::<Vec<_>>()
        );
    }
    println!("{matched} of the prototype's {total} cues are here within {SAME} s, with {extra} more of ours");
    assert!(
        matched * 10 >= total * 9,
        "fewer than nine in ten of the prototype's cues are matched"
    );
}
