# Security and edge-case review: p2-cutquality (cut rules by sound, filler words)

## Re-check at 4b01e2e

**PASS.** M1, M2, M3, L1 and L2 are fixed. The three review tests are unchanged and pass. Nothing medium or higher.

- M1 fixed: a cut of words stops at the neighbor's start or end, and a cut found by ear is clipped to the words' times. An edge moves only to quiet or to a dip of 6 dB.
- M2 fixed: a moved word stops at the next one's start. 6,000 fuzzed runs with overlapping times: no "comes before" error.
- M3 fixed: only the prompt said back word for word at the start of a reply, at under 0.1 s a word, is taken off. Real talk that opens alike stays.
- L1 fixed: 0.15 s of quiet is asked on both sides. The author reports 1 of 3 real finds left, and mid-sound edges up from 16 to 21 on 9 files (not re-run here). Safer, so accepted.
- L2 fixed: no more than 15 minutes and 1 second of sound is read.
- Cuts into kept words: over 60,809 words that overlap no other, 2 lost 40 and 140 ms, both next to a made-up word of no or almost no length, from logic main already has (below).

Remaining, low:
- A prompt echo over silence that is later in a piece, or spread out in time, now stays and would show in captions. Segments Whisper marks as no speech are still dropped.
- Already on main, not from this branch: `rules::around` looks only at the words right beside a cut, so with overlapping times a cut can reach an earlier word; local Whisper's `without_echo` drops "Hello, this is a" wherever it is said.

Tests: engine 1,641 passed in release (8 ignored), step all passed, editdoc 52 passed, Modal 125 run with 9 skipped, all pass. No paid service was called. It does not merge cleanly: main (31d13aa) conflicts in `crates/engine/src/tighten/mod.rs` and `tighten/tests.rs`. The merged result was not reviewed or tested.

## First review (80e0819)

Head 80e0819 against main (merge base 5905851).

**FAIL.** No high. Three medium, each with a failing test. Two low.

## Medium

- **M1. A cut of words goes into the words that stay.** `crates/engine/src/tighten/rules.rs` `snap`, `tighten/sound.rs` `quiet_near`. With no quiet between words, the edge goes to the quietest 10 ms within 180 ms, however small the difference, and to the first one when the level is even. In the test, cutting "um" (0.8 to 1.2) takes 0.62 to 1.33: 180 ms of "saw" and 130 ms of "ten". Main never cut into a neighbor's time. Fix: move only to real quiet; with none, leave the edge where it was (or allow a few tens of ms at most).
  Test: `tighten::tests::review_an_edge_of_a_cut_does_not_go_into_a_word_that_stays`.
- **M2. The whole edit fails: "word 2 comes before the word before it".** `tighten/sound.rs` `hesitations`. A word stretched back over an "um" is moved to the sound after it, with no limit at the next word's start. A soft or overlapping word under the stretch is then out of order, and `clips::check` refuses the clip file after speech to text was paid for. Retrying gives the same. A fuzz run hit it 4 times in 500. Fix: cap the new start at the next word's start.
  Test: `tighten::tests::review_a_word_moved_off_an_um_stays_before_the_next_one`.
- **M3. Real words are taken out of Groq transcripts.** `crates/engine/src/speech/groq.rs:242`. `without_echo` is now run on Groq, the cloud default. It drops any 4 words in the style sentence's order, so "Hello, this is a show about money." loses "Hello, this is a". Captions and the edit both lose them. Fix: drop an echo only where the sound is silent or Whisper says no speech (`no_speech_prob`), or ask for a run that includes words of the sentence people do not say ("full punctuation").
  Test: `speech::groq::tests::review_a_video_that_opens_like_the_style_sentence_keeps_its_words`.

## Low

- **L1.** `tighten/sound.rs` `hesitations`: a drawn-out, flat last syllable after a stop is taken for an "um". A made-up "to-day" (0.35 s, 80 ms of quiet, 0.57 s held) lost 1.4 to 2.03 s as a filler. Real speech rarely meets all the conditions; the author's 82 minutes (not re-run here) touched no word.
- **L2.** `crates/step/src/steps/clean.rs:28`: the sound is decoded for `video.info.duration` before the 15-minute limit is checked. Fix: cap it at `MOST_RECORDING + 1`.

## Checked and sound

- Broken times: non-finite word times are refused; negative, reversed and far-past-the-end times are held inside the video. 600 rounds of random broken and overlapping input: no panic, kept parts in order and inside the video.
- Limits: never over 2,000 cut records; 100 fuzzed documents pass `parseEditDoc`.
- Prompt: the added text is a fixed constant. No user content is added (the video's names were already sent). The names are cut at 500 letters and the fixed sentence comes last.
- Deepgram: `filler_words=true` matches https://developers.deepgram.com/docs/filler-words (boolean; Nova, Nova-2, Nova-3; English only; read 2027-01-01). Not sent for `multi`. The retry loop ends.
- Speed (release, loaded machine): 15 minutes of sound analyzed in 24 ms; 20,000 words in under 0.1 s; 2,250 held voices examined in 5.2 s.
- `clean` may read `audio` in its grant, and the one engine image has ffmpeg.

## Tests

Engine 1,646 tests in release: all pass apart from the three new ones (one 4K caption test needed `CLIPKIT_CAPTIONS` set in a release build). Step tests pass (`pick` and `faceless` in a debug build). editdoc 52 passed. Modal 125 run, 9 skipped, all pass. No paid service was called.
