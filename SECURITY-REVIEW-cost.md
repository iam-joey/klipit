# Security review: cheaper picking (branch p1-cost, 4465f86)

**Verdict: PASS.** High 0, medium 0, low 2.

Tests at 4465f86: engine 1614 passed (12 ignored), step 64 passed. The 3 tests of `step/tests/pick.rs` also pass on the
merge with main (436044e), where both sides changed that file.

## Checked and holding

- **What is marked for caching.** Only the system prompt of a Claude request through OpenRouter, from 8000 bytes. The
  transcript, title, the person's instruction and pictures are in the user message, which is not marked. In the cloud
  each step has a fresh `CLIPKIT_HOME`, so the instructions are the built-in files plus the fixed guard line (but see L1).
- **Zero data retention.** The `provider` rules (`zdr`, `data_collection: deny`) are on the request as before. The entry
  is the default 5-minute one. OpenRouter's ZDR page says in-memory caching of prompts is not retaining (read
  2027-01-01). `session_id` is a hash of the instructions; OpenRouter says it falls back to another provider when the
  sticky one is unavailable.
- **Money.** The cost counted is the `cost` OpenRouter reports for each reply, and the job's ceiling and the Worker's caps
  count dollars. Without a reported cost, writes are priced at 1.25x and reads at the read price or more. The amount set
  aside before a request does not include the 1.25x, but its estimate of the input (3 letters a token) is higher than
  that premium, and it assumes the longest answer. No way found to pass a cap.
- **Reused verdicts.** They are in the job's own answers file, which is read only when video, transcript, settings,
  instructions and models are the same. A verdict is used only for the same first and last sentence, and an end it names
  is checked again against the ends allowed for the clip it is applied to.
- **Races.** One mutex; verdicts are added under it, and the final check runs after the picking threads have ended. A
  verdict not yet saved when a step dies is only asked again.

## Low

### L1. For gaming videos the cached text is not fixed

`picks/mod.rs` builds the instructions as the prompt file plus `gaming::prompt::fingerprint(signals)`, a line
`[gaming signals <12 hex digits>]` made from the video's sound, chat and picture. That whole string is the system prompt,
so it is in the marked block and in the `session_id` hash. It holds no words and only a job on the same video could match
it, so nothing is exposed. It does mean the comment, `retention.md` and `openrouter.md` overstate ("only the
instructions"), and each gaming video writes its own entry at 1.25x that no other video reads.
Fix: keep the fingerprint in the saved basis and leave it out of the text sent.

### L2. Early verdicts outlive a change of the question

`finish::Saved` is dropped when `finish::METHOD` changes. `early_ends` is not: it is tied only to the picking's own
`METHOD`. After an engine update that changes the ending question, a job taken up again would use verdicts on the old one.
Also, an early verdict was asked with the early draft's title and length kind: one that names no end (0) drops the final
clip on the same sentences even if that clip's kind would have allowed one.
Fix: keep `finish::METHOD` with each early verdict and ignore others.

## Notes

- The usage `units` of a step are `input + output` tokens, and input now leaves out cached and written tokens, so `units`
  is lower than what was sent. The dollars are right.
- All podcast jobs share one `session_id`, so they go to one provider while it answers.
