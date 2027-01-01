//! Security re-check of the faceless filter fixes: plain forms of an address that were refused at `aa2878a` must stay refused
//! (`SECURITY-REVIEW-faceless-engine.md`).

use clipkit_engine::faceless::safety::forbidden;

#[test]
fn a_house_number_written_against_its_word_and_a_second_avenue_are_still_refused() {
    let passed: Vec<&str> = [
        "House No45, second floor",
        "flat no7 is hers",
        "plot no12",
        "door number5",
        "meet me at 350 Second Avenue",
        "he lives at 45 second street",
    ]
    .into_iter()
    .filter(|text| forbidden(text).is_none())
    .collect();
    assert!(passed.is_empty(), "these pass: {passed:?}");
}
