# Gate review: p1-voicefix (eb7ac79) against main (d579641)

**PASS.** No medium or higher finding comes from this branch. It merges into main without conflicts.
One medium cost fault that is already on main (M1) should be fixed separately.

## Checked

| Question | Result |
| --- | --- |
| Every export path uses full-quality audio | Yes for cloud renders: upload clips, link clips, Edit my video, edit exports. All go through `Work::folder` (`crates/step/src/work.rs:142`, `voice_in_parts: true`) and `crates/engine/src/export/batch.rs:906`. Desktop and self-hosted paths are unchanged. |
| Speech-to-text still 16 kHz mono | Yes. `transcript.rs` and `pick.rs` still use `media::speech_audio`. |
| Stereo and mono | Stereo stays stereo, each channel keeps its own sound. Mono is doubled by `aformat`, 5.1 is mixed down. The added `aresample` in `media::cut` changes nothing for 192 kHz mono, 8 kHz mono, 5.1 or 3-channel sources. |
| A/V sync | Upload clips: same as before (0 to 6 ms). Link clips: better, up to 70 ms off before and 6 ms now, as picture and voice come from the same part. Measured with flashes and beeps through the real steps and a stand-in yt-dlp. |
| Loudness and clean voice | Both run on the same file and seek as the voice that is mixed. |
| Extra proxy cost | None added. A YouTube part already carried `+ba[ext=m4a]` before this change, and the fetch step is untouched. See M1. |
| Temporary files | No new ones. The mix uses the same scratch folders as before. |
| Regression test | `crates/step/tests/voice.rs` fails with the old behaviour (above 9 kHz: -33 dB against -2.5 dB) and passes with the fix. See L1. |

Engine and step tests: 1754 passed, 1 failed, 13 ignored. The failure was a timing test in `process.rs`
(untouched by the branch) under a load of 30 to 50; it passed when run alone.

## Findings

### M1 (medium, cost, already on main): a YouTube render downloads its part of the video twice

- Where: `crates/step/src/steps/render.rs:345` (`part`), `crates/engine/src/layouts/run.rs:219`.
- What happens: `part` downloads the clip's stretch plus 10 s on each side. The layout scan then asks for a
  window about 1 s wider on each side, which that part does not cover, so yt-dlp runs again
  (`*24.200-57.100`, then `*23.200-58.100`).
- Cost: anyone who renders a YouTube clip (automatic layout, away from both ends of the video) makes us pay
  the proxy twice. The second download is also missing from the usage record, as `proxied` is only called
  after the first (`render.rs:373`).
- Fix: have `part` ask for the widest window the render will need, and count proxy bytes after `make::run`
  from all the parts downloaded.
- Test (ignored, fails today): `cargo test -p clipkit-step --test one_download -- --ignored`.

### L1 (low): no test holds the voice and picture together

`voice.rs` renders a clip that starts at 0.5 s, so the part starts where the video does. Passing `0.0`
instead of `source_start` at `batch.rs:906` puts the voice seconds out of step and the test still passes.
Fix: also render a clip that starts more than 10 s in, and compare the sound with the source at that time.
It covers uploads only; no test renders a link clip's voice.

### Notes (no action needed)

- `crates/engine/src/sounds/mix.rs:546`: if a YouTube part began later than the first word wanted, the seek
  is held at 0 and the voice would be early. That needs a part about 10 s off what was asked for.
- A link clip's voice is now cut at the same estimated position as its picture, so any error in that estimate
  (up to 80 ms in the stand-in test) moves the word cuts by as much, in exchange for correct lip sync.
- The editor's preview sound is still mono at 64 kb/s. It is not a delivered file.
