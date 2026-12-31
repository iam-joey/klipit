//! Security review of the edit document and out-of-order kept parts (SECURITY-REVIEW-editdoc.md).

use clipkit_engine::clips::{check, ClipFile};
use serde_json::{json, Value};

/// The first clip the editor's lowering wrote, keeping `parts` half-second stretches, in the video's order or backwards.
fn clip(parts: usize, backwards: bool) -> ClipFile {
    let mut file: Value = serde_json::from_str::<Vec<Value>>(include_str!("../../../packages/editdoc/test/fixtures/lowered.json")).unwrap().remove(0);
    let mut starts: Vec<usize> = (0..parts).collect();
    if backwards {
        starts.reverse();
    }
    let kept: Vec<(f64, f64)> = starts.iter().map(|&n| (n as f64, n as f64 + 0.5)).collect();
    file["video"]["duration"] = json!(600);
    file["kept"] = kept.iter().map(|&(start, end)| json!({ "start": start, "end": end })).collect();
    file["cuts"] = kept.windows(2).map(|pair| json!({ "reason": "hand", "earliest": pair[0].1, "latest": pair[1].0, "hide": "zoom" })).collect();
    serde_json::from_value(file).unwrap()
}

/// M2: each step back in the video is one more reading of the picture file in the export (a decoder and its frames).
#[test]
fn a_clip_that_steps_back_hundreds_of_times_is_refused() {
    check(&clip(500, false)).expect("in the video's order it is a good clip file");
    assert!(check(&clip(500, true)).is_err(), "500 parts backwards are taken: 500 readings of the picture file");
}
