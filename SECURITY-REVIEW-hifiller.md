# Review: p2-hifiller at 723c52f against main (b569368)

**FAIL** (1 medium, 2 low)

## Medium: "ki ki" and "main main" lose a real word
`crates/engine/src/tighten/rules.rs:26` (`HINDI_STUMBLES` has `ki` and `main`). Two different words are written alike
in Roman letters, and both pairs are ordinary speech. Both were kept on main. A single repeated word is cut at every
strength, light too.

- "Maine koshish ki ki woh samjhe." (की कि, "did" then "that") becomes "Maine koshish ki woh samjhe."
- "Ab main main point pe aata hoon." (मैं "I", then "main") becomes "Ab main point pe aata hoon."
- "Yeh main main cheez hai." (the main things) loses a "main".

Fix: take `ki` and `main` out of the list, and change the two lines of `hindi_hesitations_and_stumbles_go` that expect
them to go.

Failing test: `two_words_written_alike_in_roman_letters_are_both_kept` in `crates/engine/src/tighten/tests.rs`.

## Low (as on main, not from this branch)
- A phrase said twice is still cut: "Kya baat, kya baat!", "Bahut accha, bahut accha.", "Jai Shri Ram, jai Shri Ram.",
  "Ek do, ek do."
- The English stumble words also match Hindi ones: "the the" (थे), "to to", "is is", "so so" lose one.

## Checked, no finding
- "itne itne" stays, "toh toh" goes. "haan haan", "nahi" and "bas" said four times, "thoda thoda", "kabhi kabhi",
  "jaldi jaldi", "apne apne", "kaun kaun" stay.
- The "hi" filler list has only sounds. "mhm" and a hum that answers a question stay.
- "हम्म" and "अम्म" match whole words only: "अम्मा" stays "amma".

## Tests
Engine and step: all pass but the new failing test (engine lib 1658 passed, 1 failed, 8 ignored).

## Re-check at 7c76fdd: PASS
- Medium fixed: `ki`, `main`, `ke`, `mein` and `agar` are out of the list; the failing test passes unchanged.
- "ka ka" / "ko ko": no common pair of two words. Each comes from one word (का, को). English "car" is written "car",
  and कार is "kar". Rare exceptions, accepted: a crow's "ka ka", Bhojpuri "का का" (what all) and "को को" (who all).
- Lows fixed where there is a comma ("Kya baat, kya baat!") and for "the", "to", "is", "so", "in", "he". A phrase said
  twice with no comma is still cut, as on main.
- The new rules only keep more than main did, apart from the Hindi list above.
- Engine and step: all pass (engine lib 1659, 8 ignored).
- main is now d579641: the branch merges without conflicts and touches none of the same files, but is no longer a
  fast-forward. The merged tree was not tested.
