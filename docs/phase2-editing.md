# Phase 2: editing a finished clip (API built; engine and website to come)

The document is `EditDoc` (`packages/editdoc`, a clip file said by ids). The browser previews it, the AI changes it, and
only Export renders it on the server. One document per finished clip.

## Stored (D1, migration `0010_edits.sql`)

- `edits (id, user_id, job_id, clip, rev, doc_json, mark, ...)`, one for each `(job_id, clip)`.
- `edit_steps (edit_id, seq, by: person|ai, label, patch_json, inverse_json, undone)`: 200 steps and 1 MB of patches at
  most, the oldest go first (the newest always stays).
- One account: 200 edits, and 50 MB of documents and histories together, checked inside the statement that writes.
- Both go with the job's files (30 days) and with the account, and are in the data export.

## API

Exact requests, answers and error codes: `docs/design/edit-api.md`. In short: create from a finished clip, get, delete,
patch with the rev it was made on, undo, redo, render (503 while `EDIT_RENDERS` is not `true`; 422 rather than an export
that leaves something out). The document is made from the clip file and from what was measured of the video
(`video.json`), never from anything the browser says, and every change goes through `packages/editdoc`'s validator.

- Limits: document 1 MB, patch 256 KB, 60 new edits and 1200 writes an hour; asking for a render 120 an hour (refused
  ones included), renders 30 an hour and 100 a day. A render also meets every limit of a job (pause, cost caps, owed
  credits, 5 waiting, 2 running, fair share).
- The engine fetches one stretch of the source, from the first kept moment to the last, so the API refuses to render an
  edit whose stretch is over 15 minutes (422 `too_spread`).
- Credits of a render, held at once: priced as a job (`pricing.ts`) on the longer of that stretch (with 10 s either side)
  and the finished video, plus, for a link while `YOUTUBE_PROXY` is on, the stretch through the proxy. What is charged is
  the cost the engine reports × margin, when the clip is delivered, and at most what was held, as for any job.
- An export is a job of kind `edit`: it is in `GET /api/jobs` with `exported: true`, and its steps are `render` and
  `finish`.

## Switches

- `EDITOR_ENABLED` (default `false`): the edit routes, and "Edit" on finished clips. Turn on once the engine writes the
  previews below (the editor also works without them, with no picture).
- `EDIT_RENDERS` (default `false`): export. Turn on once the engine renders edits.

## Engine: the preview (built)

For each clip it makes, the `render` step also writes, under the job's own folder:

- `u/<userId>/j/<jobId>/preview/<n>.mp4`: the whole source picture (not cropped to the clip's frame: the editor frames it
  itself), the source's shape, 480 pixels high (never upscaled), H.264 yuv420p, about 600 kbit/s, AAC mono sound, a key
  frame every second, `+faststart`. From 10 s before the clip's first kept moment to 10 s after its last (the stretch
  already fetched, so a link costs no more through the proxy), within the video.
- `u/<userId>/j/<jobId>/preview/<n>.json`, at most 1 MB:
  `{ "version": 1, "start": 90.0, "end": 190.0, "width": 854, "height": 480, "words": [{ "s": 90.1, "e": 90.4, "text": "Most" }] }`.
  `start` and `end`: the seconds of the source at the video's first and last picture. `words`: the transcript from 30 s
  before the clip to 30 s after, in seconds of the source, spelled as the captions would be (Roman letters), at most 5000
  words of 100 characters.

`grant` for `render` allows writing both. A preview that cannot be made does not fail the clip: it is given only the time
the step has left over (none when under 80 s are left, 180 s at the most). They go with the job's
files after 30 days (the API already removes the whole folder). `GET /api/edits/:id/media` answers the video as a signed
link and the words; `videoUrl: null` when either file is missing.

## Engine: render an edit (built; `EDIT_RENDERS` stays `false` until it is deployed and tried)

`start_job` for a render has two more fields, and its job is a normal job to the API (same events):

`{ jobId, userId, source, options, videoId?, maxSeconds, r2Prefix, callbackUrl, kind: "edit",
   edit: { sourcePrefix: "u/<userId>/j/<32 hex>/", clip, clipKey: "<r2Prefix>edit.json" } }`

- `maxSeconds` here is how long the finished video may be (not the source): fail `too_long_for_credits` if it would be
  longer. The kept parts are what is counted; the end card and opening moment a clip's style adds are not.
- `source` is the original job's (`{type, url}` or `{type: "upload", key}`).
- `deploy/modal`: `check_start` and `JOB_FIELDS` must take `kind` and `edit` (today they are dropped, and the job would run as
  a whole new video: that is why the flag is off). Check `sourcePrefix` is `u/<same userId>/j/<id>/`, `clipKey` is
  `<r2Prefix>edit.json`, `clip` is 1 to 60. The orchestrator runs no fetch, transcript or pick: one `render`, then `finish`.
- `crates/step`, step input `job.kind`, `job.edit` (checked again in the step, as ids and keys are now):
  - `grant` for this render: read `video.json`, `audio`, speakers, `picks.json`, `clips/<clip>.json` under `sourcePrefix`,
    `edit.clipKey`, and the upload; write only `<r2Prefix>clips/1.{json,mp4,jpg}`. Nothing under `sourcePrefix` is written.
  - `render`: the clip file is `clipKey` (already lowered and validated; still through `trusted_clip`). From the original
    `clips/<clip>.json` take what a document cannot say: `patches`, `mature`, `blur_mature`, `post`, `scorecard`,
    `best_moment` (only if it is still inside `kept`), and of `recipe` everything except `name`, `captions.{off,anim,place}`,
    `title.mode`, `ending`, `size`, `cuts` and `brand`, which are the edit's. `overlays` are the edit's too (next
    section).
  - Set `planned_for` (this version, the look of the merged recipe) so the person's framing is not planned over; only parts
    whose layout is `auto` are the engine's to choose.
  - Fetch only the needed stretch, as now, and report the proxy's bytes in `usage`. `kept` may not be in source order; the
    stretch from its first moment to its last is at most 15 minutes (fail otherwise).
  - Output is clip 1: events `step_started`/`step_done` `render`, `clip_ready {n: 1, title, seconds}`, `done`, with `usage`.
    `failed` releases the hold.

The machine goes by the work, not only the finished length: before the render the orchestrator has the trusted step `weigh`
read `edit.json` and the video's size (no file is opened as video). The big machine takes a video over 180 s, parts over
180 s from first to last, a picture over 1080p, parts out of order, framing left to plan over more than 90 s, and an edit
that could not be weighed. A second try of an edit's render, whatever stopped the first, is on the big machine.

Before the flag goes on: deploy the Modal app and engine image first (an older engine drops `kind` and would run an export
as a new video), then export once from a link and once from an upload, one resized and one with parts out of order and far
apart, and look at the `render` times. L3 and L4 of `SECURITY-REVIEW-editdoc.md` are fixed.

When a part is made longer, the editor adds the words said in what it grew by (from the preview's transcript words) to the
document in the same change, so they are captioned in the preview and the export.

### Cutting by the words, and what was cut

The editor's transcript cuts chosen words by changing `video.segments` and writing a `cuts` record with reason `hand`.
`doc.cuts` (see `SpeechCut` in `packages/editdoc/src/types.ts`) says what was left out of the talk and why; the video is
still only what the segments say, and every change here moves both in one patch (`apps/web/src/cloud/editor/cuts.ts`).

Whoever writes records (the clean step of "AI edit my video" does, see below): one for every candidate, also the ones only
a stronger setting takes; `level` is the gentlest setting that takes it (absent: always); the times are the source's and
must be the segment edges (within 20 ms). The words under a cut stay in `captions.words`, not hidden. A word cut from
the start of a part is marked `atStart`: when the parts on its two sides have been moved apart, "What was cut" points at
the one after it and "Bring back" puts it there.

The strength switch only moves what the switch itself took: it never restores a hand trim or delete, and it leaves a cut
alone when a part beside it was trimmed or deleted since. `keep: true` is the person's word that a stretch stays: the
switch, "remove the ums / cut the pauses" and the AI's cuts leave it alone.

### Parts in another order, and phones (built)

- Parts can be moved: dragged along the bar (a finger holds the part a moment first), "Move earlier" / "Move later", or
  Alt with an arrow on a part. `video.order` is the only thing that changes (a transition shared by every cut goes to the
  part that is no longer first). The preview plays `kept` in its own order; the captions, the clip file and the export
  already did.
- The document's limits stay (20 moves back in source order, 8 readings of the source, 5 parts beginning in a second,
  10 minutes). The editor says them in plain words (`limitSaid` in `model.ts`).
- A phone (up to 640 px wide, or a low touch screen) has the whole editor: the picture on top, one tool at a time in a
  panel below it (Trim, Words, Motion, Cuts, Style, B-roll, Hooks, Ask AI). The bar zooms with two fingers or the buttons.
- Browser tests: `npm run test:e2e:phone` (iPhone SE and 14 in WebKit, Pixel 7 in Chromium; the held-finger and pinch
  gestures in Chromium only), `npm run test:e2e:editor` (moving parts), and `test:e2e:editfull` exports a moved part.
- Not tried on a real phone: the on-screen keyboard over the panel (iOS), and pinching in iOS Safari.

## Colour looks and plain panels in the editor (built)

- "Colour look": the seven lookup-table looks and "None", each tile the preview's current picture under the same SVG
  filter the preview uses (close to the export's `.cube`, not equal to it), a strength slider, and "Whole video"
  (`look`) or "Part of the video" (`effects` of kind `look`). The two are never both there: choosing one replaces the
  other. A stretch that overlaps another replaces it. The preview now draws a stretch's look only over that stretch.
- Each panel says in one line what it does, says so when there is nothing in it, and shows grey shapes while it loads.
- A phone has the looks and the logo under "Style".

## Clean voice (built)

`audio.voice: { clean: "off"|"light"|"strong", level: true }` in the document (absent is off), lowered to the clip file's
`voice: { clean, level }`, which the engine's own types check. The export does it to the voice before it is levelled to
-14 LUFS; a clip without it is not made again.

- `clean`: a highpass at 80 Hz and RNNoise (ffmpeg `arnndn`). `light` mixes in 85 % of its answer; `strong` all of it and
  turns what is left between words down. The network is RNNoise 0.1.1's own (BSD-3-Clause, `models/RNNOISE-LICENSE.txt`),
  built into the program. It takes out steady noise (fan, hum, traffic), not other voices or much of a room's echo.
- `level`: `dynaudnorm`, which brings quiet stretches up (6 times at most) and loud ones down.
- Preview: a new clip's `render` also writes `preview/<n>.voice-light.m4a` and `.voice-strong.m4a` (mono, the preview
  video's own stretch, level evened, as loud as the video's sound). `GET /api/edits/:id/media` answers
  `voice: { light?, strong? }` as signed links; the editor plays one in place of the video's sound ("Hear after"). It is
  close to the export, not equal to it (the export works on the cut voice). Clips made before this have none, and level
  alone has none.
- Cost: no speech or AI call. Noise reduction is about 1 CPU-second for each minute of sound, done twice in a render
  (measure, then make) and once for each preview: under $0.0001 a clip at Modal's CPU price.
- "Edit my video" (`tighten`) sets light and level on the clip file it renders and on the document it leaves
  (`audio.voice`). The desktop app has no control for it.

## Motion graphics (built, off: `MOTION_ENABLED`)

`motion: { <id>: { kind, from, to, ... } }` and `motionOff: true` in the document, lowered to the clip file's `motion`,
which the engine's own types check and `packages/captions` draws (so the preview and the export show the same). At most 12,
one at a time, 10 s each. Kinds: `side_text` (keyword, small line), `count` (value, unit, words), `gauge` (0 to 100,
title), `quote`, `pop` (a sticker). They keep off the captions and title as drawn while they are on, and off the parts of a
reel that Instagram covers; one with no room to be read in is left out, and the editor says so under it (the scene names it in
`crowded`).

- Editor: each moment is marked above the bar (dashed when it is not drawn) and listed in "Motion graphics" (a phone's
  "Motion" tab). Tapping either one opens it: kind, words or number, start and end half a second earlier or later, delete.
  One is added by choosing words in the transcript and pressing "Add motion". "Remove all motion" takes every one off in
  one change, so Undo brings them back. A switched-off video (`motionOff`) offers "Switch on".
- API: with the switch off a change that adds or alters a moment is `not_yet` (taking one off, and unpinning one from a
  part that is cut away, are allowed), and the edit says `motion: false`, so the editor has none of this.
- AI edit: with the switch on the job carries `ai.motion: true`, and only then are the motion edits on offer. Their words
  pass the same address filter as titles, within the same cost cap.

## AI edit (built; `AI_EDIT_ENABLED` stays `false` until Modal is deployed)

`clipkit-step aiedit` (`crates/engine/src/aiedit/`). The model does not write the patch: it picks from a fixed list of
edits (cut these words, caption style, title, zoom, ...) and names words by number; the engine builds the merge patch and
checks the limits (a filler or pause whose cut would crowd sounds, effects or other cuts past them stays in). So it can only touch `video`, `captions`, `title`, `zooms`, `effects`, `look`, `ending` (and unpins
items from a removed segment), never a path, link or asset. A plain "remove the ums / cut the pauses" uses no model.
An answer that does not pass is asked for once more; then the step fails `bad_reply`.

- stdin `{job, instruction, grant}`. `instruction` up to 500 characters. `job` is the usual one: `jobId` and `r2Prefix`
  are the **AI edit job's own** (`u/<user>/j/<jobId>/`), `source` the clip's, `options.language` the clip's if known.
- reads `<r2Prefix>edit.json` (the stored `EditDoc` as it is; instead of the `view.json` designed before), writes
  `<r2Prefix>patch.json` `{patch, summary}`. An empty `patch` means nothing to change; `summary` says why.
- prints `{summary, changed, modelCalls, usage}`.
- Cost: about $0.01 to $0.02 an edit (`anthropic/claude-sonnet-5.5`, low effort; estimated, not measured), never more than
  $0.17 (a request that could pass it is not sent); $0 for fillers and pauses. `CLIPKIT_AIEDIT_MODEL` changes the model.

### Modal (`deploy/modal`, built)

`start_job` takes `kind: "ai_edit"` with `ai: { instruction }` (1 to 500 characters); any other kind but `edit` is refused.
Such a job is one step, `aiedit`, on its own small machine (no media, the speech and AI secret): events `step_started` and
`step_done` of step `aiedit`, then `done`, or `failed` with the step's error. The steps are handed the job without `kind`
and `ai`, and the instruction beside it. Usage is the machine's line and what the model cost, also when the step fails, is
stopped or the job is cancelled (`spent` reads what was saved). Nothing is fetched, cached or rendered.

### API (`apps/api`, built)

1. `POST /api/edits/:id/ai {instruction, rev?}` (docs/design/edit-api.md). Removing filler words and pauses, asked in
   plain words, the API does itself, at once, for nothing and with no job (`src/tidy.ts`: the engine's `quick` and `cut`
   rules and its `clips/fillers.json`). Anything else is a job of kind `ai_edit`: a hold of 0.025 dollars times the margin (8 credits, the
   most it can cost the person),
   the usual admission and caps, one at a time for a person, 30 an hour and 100 a day; after 10 in a day that failed or were
   cancelled and cost something, no more AI edits that day. They do not count against clips and renders.
2. It writes the document to `<r2Prefix>edit.json` and sends the usual `start_job` body with `kind: "ai_edit"` and
   `ai: {instruction}`; `maxSeconds` is the clip's length, `options.language` the clip's.
3. On `done` it reads `<r2Prefix>patch.json` and checks the patch as a browser's (`applyPatch`, `assets` and `canvas.fps`
   refused, at most 256 KB; `toClipFile` must gain nothing unsupported). No patch, or one that does not pass: the job is
   `failed` (`bad_reply`). Passed: it is kept as the edit's **suggestion** (`edits.suggestion_json`,
   at most one an account), not written as a step; a clip changed meanwhile keeps nothing. The job's files are removed.
4. The page applies the suggestion with a normal `PATCH` on the same `rev`; the server sees that it is its own and records
   the step `by: "ai"`. Any other change, undo or redo drops it; so does `DELETE .../ai/:jobId`.
5. Credits: real cost times the margin, at most the hold, on `done` (also when the clip had changed). A `failed` job whose usage shows the
   model was paid for is charged the same way, unless the fault was ours alone (`failures.ts`); the rest of the hold is
   released. All reported usage counts towards the cost caps.

The transcript and the instruction are untrusted text to the model. The most a hostile one can do is a valid, visible,
undoable change to the person's own clip.

## AI edit my video (`edit_full`: engine, Modal, API and website built)

A raw recording in, a post-ready video and its edit document out. No clips are picked: the whole recording is one video.

### Request

`start_job` with the usual fields and:

```
{ ..., source: { type: "upload", key, name }, maxSeconds, kind: "edit_full",
  autoEdit: { strength: "light" | "normal" | "strong", format: "9:16" | "16:9", motion: boolean, broll?: true, style?: "clean" },
  docFaces: true }
```

- `docFaces`: the API reads `framing.*.faces` (where the faces are on the frame, for the preview). The engine writes them
  into the document only when told so: an API from before them refuses a document that has them.

- `name` is the person's name for the file; the video is titled by it (the stored key is always `video.<ext>`).
- `autoEdit` and each of its fields may be left out (`normal`, `9:16`, no motion graphics). Uploads only; no `edit`, no
  `ai`. The API sends `motion: true` only with `MOTION_ENABLED` (below), as it stands when the job starts.
- `style: "clean"` (left out unless asked for; refused unless `CLEAN_ENABLED` is on, where the upload screen offers it
  as "Simple"): up to six opening words for 3 s, written by the model within the edit's cost cap (`doc.texts.hook`); the `bold` captions, two to four words with one highlighted;
  punch-ins to 1.12 on sentence starts every 4 to 8 s (`doc.zooms`), none on a face that is already close;
  `motionStyle` clean, so no graphics.
- `maxSeconds` is the length of the recording the person paid for, as for a clips job.
- v1 limits: a recording of 15 minutes at most (`too_long`, in `fetch`), a finished video of 10 minutes at most (the edit
  document's limit; `too_long`, in `clean`). Raising them needs `editdoc`'s `MOST_SECONDS` and a longer render machine.
- A file often says it is longer than its picture or its sound. In `render` (any job from an upload), missing sound is silence, however much of it. Missing picture is the last frame held for up to 2 s; where more is missing, the clip (and a whole recording's document) ends where the picture does. `cut_short` is only for a clip left with next to no picture. A whole
  recording ended early says `recordingSeconds` (how far into it the video goes) on its clip, and is charged for that
  length only.

### Steps and events

`fetch` (seq 10, 11), `transcript` (20, 21), `clean` (35, 36), `render` (40), `clip_ready {n: 1}` (1001),
`step_done render` (5000), `finish` (5010, 5011), `done`. No `cache` for uploads. A video of about two minutes or more is
rendered in pieces side by side (`deploy/modal/README.md`); a shorter one by one `render` on `render_big`. The events are the
same either way.
A `failed` job releases the hold, and `usage` is reported as for any job, also what the model cost in a step that failed.

### `clean` (`crates/engine/src/tighten`, `clipkit-step clean`)

Reads `video.json`, `transcript.json` and the sound (`audio`), writes `clips/1.json` (the clip file of the whole recording) and `doc.json`
(its `EditDoc`, `id` "edit", `rev` 0).
With `style: "clean"` it also highlights the words the speaker stresses, from `audio`; `render`
then keeps a punch-in only where one person is on screen and not already close, and eases it in over 0.27 s.

- Rules, with no model: filler words, pauses (over 1.5 s light, 0.8 s normal, 0.45 s strong), stumbles and words said
  twice, sentences given up and begun again, lines said again (the better take is kept), "let me start over" and the like,
  and at strong, padding words set off by commas.
- The sound decides where a cut lands (`tighten/sound.rs`). Speech to text puts words a few tenths off and now and then
  leaves talk out, so: each word's times are moved to where it is heard; a pause is only what is quiet, and a sound of
  over 0.7 s inside one (talk with no words, a laugh) stays; the edges of a cut of words move to the nearest quiet, never into the time of a word that stays. 0.3 s
  of quiet is left after a sentence, 0.24 s within one. A sound whose level hardly moves (under 10 dB) says nothing, and
  the words' times are gone by.
- "Um" and "uh" can only be cut if something writes or hears them:

  | Where the words come from | What catches a filler |
  |---|---|
  | Deepgram, English or detected | `filler_words=true`: it writes them (documented; not tried with a real key) |
  | Deepgram `multi` (Hindi, Hinglish) | nothing is asked for; only the two checks below |
  | Groq, English or detected | a prompt with "um"s in it; keeps many, not all (tried on the same model locally, not on Groq) |
  | Local Whisper, English | the same prompt: 74 fillers written instead of 25 on 82 minutes |
  | Any, in a pause long enough to be cut | goes with the pause, written or not |
  | Any, left out by the transcript | by ear (`Sound::hesitations`), only the clearest ones |

  By ear means: a sound with at least 0.15 s of quiet on both sides (more than the stop inside "to-day"), 0.25 to 1.2 s, a
  voice held on one note with the mouth still, and no word that needs it. It is strict on purpose, since words are held
  sounds too, and it finds very little: 3 fillers on 82 minutes of real talk with 0.06 s of quiet asked for, of which 1 is
  left with 0.15 s. Most fillers run into the words beside them and cannot be told apart this way. Normal and strong cut what
  it finds, light does not. Hindi fillers are the "hi" list in `clips/fillers.json`: hesitation sounds only, never a word ("toh",
  "matlab", "haan", "na" and "mhm" for "yes" stay). A hum right after a question is the answer and stays. In Hindi
  "toh toh", "matlab matlab", "lekin lekin" and the like count as stumbles; "haan haan", "ek ek" are meant, two words
  written alike ("ki ki", "main main", "the the") are both kept, and so is a phrase said again after a comma. Measured on 32 minutes of Hinglish with local Whisper and three prompts: 2 hesitation sounds
  written each time, so no Hinglish prompt is sent.
- A line is another take of an earlier one only when nearly all of the earlier is said again (or it broke off), so that
  lines that are alike on purpose stay.
- The model (`anthropic/claude-sonnet-5.5` through OpenRouter, low effort, `CLIPKIT_TIGHTEN_MODEL` changes it) names words
  by number from a fixed list (`retake`, `false_start`, `aside`, key lines), as in AI edit: it writes no change, and its
  answer is checked (at most 150 words a cut and 35% of all). It spends at most $0.065 a recording. With no model, no
  money left for it, or no usable answer, the rules' cuts stand alone (`modelUsed: false`). An aside is recorded as
  `filler`, level `strong`, so only the strong setting cuts it.
- Every candidate is written to `cuts`, those stronger than the chosen strength too, each with its `level`; `cutStrength`
  is the chosen one; the segments are what is left after the cuts up to that strength. Words under a cut stay in
  `captions.words`, so restoring one brings its captions back.
- So that the video is not chopped up, the smallest pauses are left in where there would be more than 450 parts, or more
  than 5 starting within a second. Those are not recorded as cuts.
- Sound: the export already crossfades the voice at every cut. Picture: the zoom changes at jumps (1.08) and on key lines
  (1.18). Both need a face on screen: in other layouts the zooms stay in the document and are not drawn.
- `9:16` uses the existing layout planning and face framing; `16:9` keeps the whole picture, is `canvas` 1080 x 608 in the
  document (`recipe.size "16:9"` in the clip file) and exports at 1920 x 1080 only.
- The step prints `{seconds, recording, cuts: {filler, pause, false_start, retake}, modelUsed, motion, clips: 1}`. The API
  does not receive this; the editor counts `doc.cuts` itself.

#### Motion graphics in the same job (`tighten/motion.rs`, `autoEdit.motion`)

- After the cuts, a second question to the same model over the words that are left only: for each moment a kind (`count`,
  `gauge`, `side_text`, `quote`; no stickers), the words it is over, its text or number, and a mark from 1 to 10. It is
  asked only when what is left of the $0.065 covers its worst price (at most 1500 tokens of answer). No money, no usable
  answer or a failing model: the edit is made with no motion graphics, which is also a good answer for a dull talk.
- The engine checks each one and drops what it cannot show: a mark under 7; a text with an address (the filter of titles)
  or too long; a quote of fewer than 4 words (its text is the words as said, never the model's); a number that is not the
  one said (figures must match; a number said in words is taken as the model reads it).
- Taste: the highest marks first, starts at least 9 s of the finished video apart, no two of one kind running, about one
  for each 9 s in all, 12 at most. 1.2 to 8 s each.
- They are written to the clip file (`motion`) and to `doc.json` (`motion.m1`, ... pinned to the source), so the render
  draws them and the editor shows each to change or remove. The renderer keeps them off captions and Instagram's areas as
  for any motion graphic, and leaves out one with no room.

#### B-roll in the same job (`autoEdit.broll`)

Off unless asked for, and only with `BROLL_ENABLED` (without it, `broll: true` is refused, `not_yet`). It reuses the b-roll job's step (below), with these differences:

- `clipkit-step broll` runs after `clean` (step `broll`, seq 70, 71). It reads `doc.json` and `gallery.json`, writes the
  inserts into `doc.json` and `clips/1.json`, and `patch.json` as usual. A step that fails is passed over: the video is
  made without b-roll.
- Nobody sees the inserts before the video is made, so none is over the first 3 s or the opening words, and a stock
  service's video is taken only when every telling word of the search is said of it (as for the gallery; filler words
  do not count). A search of one wide word ("people") is not made.
- `render` brings the footage (`broll/slot-N.mp4` or `gallery/<hash>.mp4`) and draws it under the captions, in one run or
  in pieces (no join falls within an insert). Footage that cannot be had or drawn is left out, never the video. The clip
  says `broll`, how many inserts it has.
- Price: the b-roll job's (12 credits at the default margin) on top of the recording's, in the estimate and the hold.
  It is charged only when `clip_ready` says `broll` above 0; else it is given back, `GET /api/jobs/:id` says `noBroll`
  and the job page tells the person.
- On `done` the Worker keeps each video in the gallery and copies it for the person, and the edit shows ordinary inserts.
  These copies (`unlisted`) are not in their b-roll library and take no room there. An insert whose video cannot be kept
  stays in the edit without a file, to be changed or removed before an export (unless the words it is over are cut out). The person's own uploads are not used here:
  the step has no words for them to match by.
- **Deploy the engine image and the Modal app before the API**: an older engine refuses `autoEdit.broll`.

### Outputs, under `u/<userId>/j/<jobId>/`

- `clips/1.mp4`, `clips/1.jpg`, `clips/1.json`: the finished video, its cover, the clip file as rendered.
- `doc.json`: the edit document; `render` puts the planned framing and layouts into it before it ends.
- `preview/1.mp4`, `preview/1.json`: as for a clip, here of the whole recording. As for a clip it may be missing when the
  step has no time left.

### Cost

Estimated, not measured. A quarter of an hour: speech $0.01 (Groq), model about $0.04 (with the motion graphics question about
$0.06) and never over $0.065, so at most
$0.30 an hour of recording plus machines. With Deepgram in place of Groq, speech alone is $0.26 an hour ($0.35 for mixed
Hindi) and the total passes $0.30.

### API and website (built)

Behind `EDITOR_ENABLED`. **Deploy the engine image and the Modal app before turning it on**: the website offers "Edit my
video" with it, and an older engine refuses the job.

- `POST /api/jobs` and `/api/jobs/estimate` take `kind: "edit_full"`, `source: { type: "upload", key }`,
  `options: { language? }` and `autoEdit`. `autoEdit.motion` is on unless sent `false`, and is dropped while
  `MOTION_ENABLED` is off; the price is the same either way. `GET /api/me` says `motion`. A link, other choices and a recording over 15 minutes (as the probe measured
  it; 400 `too_long`) are refused before any hold. The 10 minutes of finished video cannot be known before the cutting:
  the engine enforces it (`too_long`, nothing is charged, and the failure counts among a person's unpaid jobs).
- Price (`pricing.ts`, the founder's): 120 credits for each 10 minutes of recording, linear by length, rounded up to a
  whole credit (at least 10), whatever the margin. It is held at the start and all of it is charged when the video arrives
  (a recording ended where its picture stops: the price of that length, but never less than what the speech-to-text of
  all of it cost us times the margin, and the rest is given back);
  a job that fails or is cancelled before then gives it back. Admission, fair share, the queue limit and the cost caps are
  those of any job. `maxSeconds` is what the hold pays for, with a tenth to spare.
- Events: step `clean`; one clip, `n` 1, which the job page shows and downloads as any clip (`GET /api/jobs/:id` says
  `kind` and its steps; the list of videos has it too). A recording ended where its picture stops also has
  `cutShort: {kept, of}` (seconds), which the job page puts in words (migration `0016_recording_cut.sql`).
- On `done` `doc.json` is kept as the edit of `(job, 1)`, within the account's limits on edits. When it cannot be
  (missing, refused by `parseEditDoc`, no room), the job still succeeds; `POST /api/edits` tries again and says why.
  Starting over reads `doc.json` again.
- Export and "Tell the AI" are those of any edit.
- `apps/api/src/seed.ts` also records the cuts of an ordinary clip (`cuts`, with no `level`) from its clip file.
- Website: Home has "Clips" and "Edit my video" (with "Motion graphics: On / Off", on by default, where `me.motion`); the job page shows the progress, then "Open in editor" and "Download".
  The editor shows what was cut (`doc.cuts`) and changes how hard.

### Several files (take 1, take 2...)

- Website: "Edit my video" takes up to 10 files (`mostTakes`, `crates/engine/limits.json`), listed in the order of their
  names until the person rearranges them. Each uploads by itself and is retried by itself. Clips and links take one video.
- API: `source: { type: "upload", keys: [...] }`, each the person's own finished upload. The 15 minute limit and the price
  are of their lengths added up, and `estimate` also says `seconds`.
- `POST /api/uploads` takes `take: true` for one of several (60 a day, counted apart from the 20 single files) and
  `silentOk: true` where more files can still be added: either keeps a file with no sound (`uploads.silent`, migration
  `0021_takes.sql`). One of the joined files must have sound, and a silent one by itself is refused when a job asks for it.
  What is stored is limited by its size (20 GB), takes or not.
- The job keeps `source.takes` and a new upload of its own, `u/<user>/uploads/<jobId>/joined.mp4`, made with the job in one
  transaction, which exports read. It is kept 7 days as any upload is. A job that ends with no video takes the row with it
  and has the file purged. The files that were joined are deleted about a day after the video is made (unless a job still
  needs one): the editor and every later render read only the joined one.
- Engine: `start_job` gets `source: { type: "upload", key, name, takes }` and `takesLoad`. `fetch` brings the files one at a
  time, writes each in the shape and frame rate of the first (held to 24 to 60 frames a second; turned upright; another
  shape gets black around it; silence where there is no sound, and exactly as much sound as picture), puts them end to end
  and stores the result at `key`. HDR is brought to the usual colours: HLG as an ordinary curve, PQ through a tone map
  (`crates/step/src/hdr.rs`). Everything after sees one recording, so a cut may cross a join.
- A join is fetched on `fetch_big` when it is over 5 minutes, or its `takesLoad` is over 300: each file's seconds, times how
  many 1080p pictures its picture is, times two for HDR (the probe measures both).
- The document has `takes`: the second of the joined video where each file starts. Nothing draws or changes it. It is
  the place for a later "keep only the best take of a repeated line", which is not built.
- **Deploy the engine image and the Modal app before the API**: an older engine refuses a job of several files.

### The whole flow on one computer

`npm run test:e2e:editfull` (in `apps/web`) drives the dev stack through upload, the job, the editor (what was cut,
strength, bringing back) and the export, tall and wide, with `CLIPKIT_FAKE_SPEECH=stumbles`. Chromium only: WebKit does
not keep the `Secure` session cookie over http on localhost. Gaps found joining the lanes, all fixed:

- Engine (fakes only): the fake speech had nothing to cut; `stumbles` adds filler words, long pauses and repeated lines.
- Web: the engine's word times are sums with float noise, so a word starting where a part ends (20.04999... against
  20.05) was still listed in the transcript after it was cut.
- Web: the strength radio jumped back until the server had answered.
- API: the export of a whole recording's edit was told of as `clips`, and its page offered "Open in editor" again.

## Engine: overlays and the brand in an export (built; nothing sends them yet)

- The clip file has `overlays: [{ asset, kind: "video" | "image", start, end, from?, fit, rect?, opacity? }]`: source
  seconds, as the effects; `rect` in the 1080-wide frame, none is the whole frame. `toClipFile` writes them only for
  assets `Source.file(asset)` says the server holds; without it they stay `unsupported` and the export is refused.
- It names no file. The step takes each from `edit.assets: { "<asset>": "<key>" }`, whose keys must be this user's:
  `u/<userId>/j/<job>/assets/<asset>.mp4`, or `u/<userId>/brand/logo-<hex>.<png|jpg|webp>` for `brand_logo`. Never an
  address. The grant reads only those.
- Video (MP4, at most 80 MB): drawn under the captions, silent (`volume` above 0 is unsupported), fades 0.15 s in and
  out. A missing or odd one fails the render.
- Picture (PNG, JPEG or WebP, at most 2 MB, 16 to 4096 a side): read as that format only, written again as a fresh PNG,
  drawn over the captions without a fade. One that fails these is left off and the clip is still made.
- Limits, checked in `packages/editdoc` and again in Rust: 40 stretches, 4 at once, 600 s of playing overlay in all,
  inside the frame.
- `doc.brand: { font?, text?, accent? }`: a bundled font (`packages/captions/fonts/fonts.json`) and `#` colours, drawn
  by the captions and title. A title in a box keeps its own colours, so that it stays readable.

## API: b-roll (built, off: `BROLL_ENABLED`)

Needs `EDITOR_ENABLED` too. Migrations `0013_broll.sql` (`broll_clips`, `gallery`, `stock_searches`) and
`0022_broll_oneshot.sql`. An edit then answers
`broll: true` and `files`, a link for each asset its overlays show.

| Request | Body | 200 |
|---|---|---|
| `GET /api/broll/search?q=` | | `{ results, services }`: our gallery first; a service only when the gallery has under 12 hits |
| `GET /api/broll/preview/:source/:id?q=` | | a found video's smallest size, through us (`Range` works) |
| `GET /api/broll/clips` | | `{ clips }`: the person's own |
| `POST /api/broll/clips` | `{ hash }` or `{ source, id, q }` | the clip, now theirs |
| `DELETE /api/broll/clips/:asset` | | |
| `POST /api/broll/upload` | `{ type, size }` | `{ asset, url, headers }`: `PUT` the file there |
| `POST /api/broll/upload/:asset/complete` | | the clip, once it has been looked at |
| `POST /api/edits/:id/inserts` | `{ rev, asset, at, corner? }` or `{ rev, asset, overlay }` | the edit |
| `POST /api/edits/:id/broll` | `{ rev }` | `{ jobId, credits, rev }` |
| `GET\|DELETE /api/edits/:id/broll/:jobId` | | `{ status, summary, clips, error }`; nothing is applied |
| `POST /api/edits/:id/broll/:jobId/accept` | `{ rev }` | the edit |

- The job is `kind: "broll"` (`clipkit-step broll`, its own Modal function, the only one with the stock keys). It reads
  `edit.json` and `gallery.json` and writes `patch.json`, which the Worker checks: only new overlays of the footage it
  brought, silent, over the whole frame, over words that are still there. A job holds and charges like `ai_edit` (12 credits
  at the default price), 10 an hour and 30 a day, one at a time.
- **Gallery**: every stock video we fetch is kept once, at `gallery/<sha256>.mp4`, with source, licence, page, author and
  words, and is used before a service is asked; a video is taken from it only when every telling word of the search is said
  of it. One turned as the output is (wide or tall), of the gallery or else of a service, goes before one to be cropped.
  At 200 GB, what was taken longest ago is dropped for what comes in.
- **Files**: a person's are `u/<userId>/broll/<asset>.mp4`, at most 100 videos or 2 GB. Uploads: MP4 or MOV, 80 MB, 10
  minutes, 20 a day; the Worker reads the file's own boxes (`mp4.ts`) and the render probes it again. Footage no edit
  shows is deleted after 30 days, and all of it with the account. It is in the data export.
- Remove is an ordinary `PATCH` (`removeOverlayPatch`). Export passes the key of every asset an overlay shows.
- An edit answers `credits` (`{ source, author, page }` by asset) for its stock footage; the editor shows each beside its
  insert.

The brand logo (needs only `EDITOR_ENABLED`; the editor's "Your logo" panel puts it on, moves it and takes it off):

| Request | Body | 200 |
|---|---|---|
| `POST /api/edits/:id/logo` | `{ rev, place?, size?, opacity? }` | the edit, with the person's logo over the whole video; asked again, moved |

Taking it off is an ordinary `PATCH` (`removeOverlayPatch(doc, "brand_logo")`).

## Hooks, title and thumbnails (built, off: `HOOKS_ENABLED`)

Needs `EDITOR_ENABLED` too. Migration `0014_hooks.sql` (`edits.hooks_json`). An edit then answers `hooks: true`.

| Request | Body | 200 |
|---|---|---|
| `POST /api/edits/:id/hooks` | `{ rev }` | `{ jobId, credits, rev }` |
| `GET\|DELETE /api/edits/:id/hooks/:jobId` | | `{ status, openings, titles, thumbnails, error }`; nothing is applied |
| `GET /api/edits/:id/hooks` | | `{ openings, titles, thumbnails }`: what was suggested last |
| `GET /api/edits/:id/thumbs` | | `{ frames: [{ face }] }` |
| `GET /api/edits/:id/thumbs/:k` | | frame `k` (1 to 3), a JPEG, through the Worker so the page may draw on it |

- The job is `kind: "hooks"` (`clipkit-step hooks`, its own Modal function with the AI keys). It reads `edit.json` and
  writes `hooks.json`: three lines of the clip that could open it (each with at most 8 words to show), three titles (60
  characters) and three sets of thumbnail words (4 words). One model request, at most $0.10 (`CLIPKIT_HOOKS_MODEL`).
  It holds and charges like `ai_edit` (9 credits at the default price), 20 an hour and 60 a day, one at a time.
- Picking is an ordinary `PATCH`. Opening words are `doc.texts.hook` (`hookPatch`): 1 to 8 words from the start for 0.5
  to 3 seconds (2 from the panel), drawn in the title's room, and the title follows them. "Open with the best moment" is
  `doc.opening.first` (`openingPatch`), there when picking named one for the clip (documents made from now on).
- **Thumbnails**: a new clip's `render` also saves `thumbs/<n>/<k>.jpg`, up to three of the sharp frames its cover was
  chosen from, at least 2 s apart, and `thumbs/<n>.json` (where the face is). The browser draws the words on one
  (`packages/captions/src/thumbnail.ts`, brand font and colours) and saves a 1280x720 or 1080x1920 PNG; nothing is sent
  back. Clips rendered earlier, and gaming clips, have no frames.

## Templates and brand kit (API and website built)

Behind `EDITOR_ENABLED`, each person's own only. Migration `0012_brand.sql` (`brand_kits`, `templates`); both are in
the data export and go with the account.

| Request | Body | 200 |
|---|---|---|
| `GET /api/brand` | | `{ colours, font, fonts, logo: { url, type, width, height, bytes } \| null }` |
| `PATCH /api/brand` | `{ colours?: string[], font?: string \| null }` | the same |
| `POST /api/brand/logo` | `{ type, size }` | `{ url, headers }`: `PUT` the file there within 10 minutes |
| `POST /api/brand/logo/complete` | | the brand kit |
| `DELETE /api/brand/logo` | | the brand kit |
| `GET /api/templates` | | `{ templates: [{ id, name, style, isDefault }], limit }` |
| `POST /api/templates` | `{ name, style, isDefault? }` | the same |
| `PATCH\|DELETE /api/templates/:id` | `{ name?, style?, isDefault? }` | the same |

- Colours: at most 4, `#rrggbb`. Font: one of `packages/captions/fonts/fonts.json`; no font files from people.
- Logo: one. PNG, JPEG or WebP, not animated, at most 2 MB, 16 to 4096 pixels a side; never SVG. 10 uploads a day.
- Templates: 20, names of 1 to 40 characters, at most one the default.
- A template's `style` (`packages/editdoc/src/style.ts`, checked by `parseStyle`): `captions { style, anim?, place?, off? }`,
  `look { name | "none", strength? }`, `zoom` (1 to 2: how far the close-ups the clip already has go; 1 removes them),
  `ending` (replaces the clip's; `{}` is none), `title: "off"`. What it does not say is left alone. Nothing in it names a
  word, a time, a path or an asset.
- The editor applies one with `stylePatch(doc, style)` through the ordinary `PATCH`, so it is one step to undo.
- The default is copied into the job (`source_json.template`) when a video is made, and put on each of its clips as a step
  when the clip is first opened in the editor. The first render, and so the clips as delivered, do not have it: that
  needs the engine.

### The logo: what is checked

The browser uploads to one place per person (`u/<userId>/brand/upload`, size and type signed into the link).
`complete` reads it, checks size and type and the file's structure (`apps/api/src/picture.ts`: header, dimensions, no
animation, nothing after the end of a PNG), and writes those very bytes as `u/<userId>/brand/logo-<hex>.<ext>`, which
no upload link reaches. An upload not completed is removed after a day. The Worker does not decode the pixels, so the
file is still untrusted: the engine checks and redraws it (above).

## Open (founder)

Uploads are removed after 7 days, so an edit of an uploaded video can be exported only that long; a YouTube link only while
YouTube has it. Keep uploads longer, or keep each clip's stretch of the source for the 30 days?

The `EditDoc` has no caption size, so "bigger captions" can only switch to a caption style with larger text. Add a size
setting to the captions?

"AI edit my video" takes uploads only, 15 minutes of recording and 10 of finished video. Is that enough for a first version,
or are longer recordings and YouTube links needed?
