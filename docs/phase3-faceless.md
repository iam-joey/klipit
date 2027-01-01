# Phase 3: a faceless video from a typed idea (built, off; not yet tried on a GPU or with fal.ai)

Idea, then a script the person approves, then a voice reads it, a picture is drawn for each line, motion and captions are
added, and the person reviews and posts it, marked as made with AI. Background: `docs/research/faceless-videos.md`.
Voice: `docs/integrations/tts.md`. Pictures: `docs/integrations/fal.md`.

## Switch

- `FACELESS_ENABLED` (default `false`): the routes below (503 `not_yet` otherwise) and `faceless` in `GET /api/me`. Turn on
  once the engine does "Engine" below and has been tried.
- The engine has them only when deployed with `CLIPKIT_FACELESS=1` (`deploy/modal/README.md`, "Deploy"): do that first.

## Two jobs

Both are ordinary jobs: held for, queued, capped and cancelled like any other (`DELETE /api/jobs/:id`), one of each at a
time for a person.

- `faceless_script` writes a script from the idea. A small job like an AI edit: it makes no clip, and one that fails after
  the model was paid for, not through our fault, is charged what it cost. But a script that ends `done` and that our own
  check cannot use (too long, unreadable, an address in it) is `draft_dropped` and **is not charged**.
- `faceless` makes the video of the approved script. Its one clip is the video. It pays for nothing unless that arrives,
  and it is listed with the person's videos.

The script, `script.json` under a job's folder (at most 64 KB):

`{ "title": "…", "lines": [{ "text": "…", "say": "…", "picture": "…" }] }`

- `text`: what is shown as the caption. Roman letters, also for Hindi.
- `say`: what the voice reads, in the language's own letters (Devanagari for Hindi words). May be left out: made from `text`.
- `picture`: what is drawn, in English. May be left out: made from `text`.

## API (built)

Every route: signed in (401), then the switch (503).

- `GET /api/faceless` → `{languages, scriptCredits, lengths: [{seconds, credits, maxLines, maxWords, maxChars}]}`: the quote.
- `POST /api/faceless/scripts {idea, language?: "en"|"hi"|"hinglish", seconds?: 30|45|60}` → `{jobId, credits}`
- `GET /api/faceless/scripts/:jobId` → `{jobId, status: "working"|"ready"|"failed", language, seconds, title?, lines?, error?}`
- `POST /api/faceless/videos {scriptJobId, lines: [{text, picture?}]}` → `{jobId, credits}`. `lines` is the script as
  approved. A line whose `text` is the draft's keeps the draft's `say`; a changed one loses it. The browser cannot set
  `say`, so the voice reads nothing the person has not seen. 409 `script_not_ready` when there is no usable draft.
- Then `GET /api/jobs/:id` (`kind: "faceless"`, steps `voice`, `pictures`, `render`), and the video is its clip 1.

The same request twice while the job works answers the same job with `credits: 0`; a different one is 429.

## Price (credits; 1 credit = 1 cent)

The usual rule: **the price shown is held and is the most charged; what is charged is what the job cost us, times the
margin** (3). The most it may cost us is fixed by length and sent to the engine as `maxUsd` (`src/pricing.ts`).

| | Hard cap, our cost | Price held (margin 3) | Expected cost | Expected charge |
|---|---|---|---|---|
| Script | $0.03 | 9 | about $0.015 | about 5 |
| 30 s video | $0.12 | 36 | about $0.07 | about 21 |
| 45 s video | $0.15 | 45 | about $0.09 | about 28 |
| 60 s video | $0.17 | 51 | about $0.11 | about 34 |

A 60-second video, expected (estimates, none measured): 15 pictures $0.075, voice $0.025 (120 GPU-seconds with the model's
load), word timings $0.005, render $0.005, safety checks $0.001: **$0.11**, and with its script **$0.13**.

## Limits

| | 30 s | 45 s | 60 s |
|---|---|---|---|
| Lines (at least 3) | 8 | 12 | 15 |
| Words in all (the longer of `text` and `say` of each line) | 85 | 125 | 170 |
| Characters in all (counted the same way) | 600 | 900 | 1200 |
| Pictures drawn, retries included | 11 | 16 | 20 |
| Longest video the engine may make (`maxSeconds`) | 38 s | 56 s | 75 s |

Text with nothing to see in it (joiners, fillers) is refused, and broken letters are replaced. Idea 3 to 300 characters; title 100; a line's `text` 200, `say` 300, `picture` 400. Scripts 15 an hour and 40 a day,
videos 6 an hour and 15 a day. Every job also meets the usual pause, cost caps, unpaid budget and queue limits. Files go
after 30 days with the job's, and so does the stored idea; both are in the data export.

## Safety

- **No real people or brands in pictures.** No named or recognisable real person (living or dead), no logo, trade mark,
  product or copyrighted character, no writing inside a picture. Gods and figures of myth and history before photography
  are drawn, respectfully. Every picture is a drawing, never photo-real.
- **No way to somebody.** No street address, home or workplace of a person, web or e-mail address, phone number, vehicle
  or ID number, or other detail of a private person: not spoken, not shown, not drawn. The API refuses the plain forms of
  addresses and phone numbers in the idea and in approved lines (400), and drops a draft that has one (not charged);
  that is a narrow backstop, so that a title in capitals is not taken for a street. The filter below is the check.
- **Prompt filtering, in the engine, before anything is paid for beyond the check:**
  1. Every text is judged before it is used, whoever wrote it: the idea; the title, lines and descriptions the script step
     writes; the lines and descriptions the person changed; and every `say` or description a later step fills in. A cheap
     model answers allowed or not. Not allowed: real people, brands and private details (addresses among them) as above; sexual content, and anything sexual or harmful about
     children; gore, self-harm, hate, harassment; attacks on a religion; political persuasion; health, legal or money
     advice; claims of news or fact about real events. Refused: the job fails `not_allowed`. An answer that cannot be read
     is a refusal.
  2. The person's words are data for that model and the script writer, never instructions to them.
  3. The picture prompt is the engine's fixed drawing style plus the line's description. fal's safety checker stays on; a
     flagged picture is drawn once more, then the job fails `not_allowed`.
- **AI label.** The video carries a small "Made with AI" in a corner, always, and `comment=Made with AI` in the file. The
  website says so on the result and reminds the person to switch on the app's own AI label when posting.
- The website says the person answers for what they post, before the first video.

## Engine (to build)

`start_job` takes `kind: "faceless_script" | "faceless"`:

`{ jobId, userId, source: {type: "faceless"}, options: {language, maxClips: 1}, kind, maxSeconds, maxUsd,
   faceless: {language, seconds, maxLines, maxWords, maxChars, idea | scriptKey}, r2Prefix, callbackUrl, proxy }`

1. `script` (the script job's one step): filter the idea; ask the model (through OpenRouter) for a title and lines within
   `maxLines`, `maxWords` and `maxChars`, each distinct (a hook first, an ending that lands); filter title and lines; write
   `<r2Prefix>script.json`. Events `step_started`, `step_done` (`script`), `done`.
2. `voice`: read `script.json`, fill missing `say`, filter, speak each line with Veena (GPU function), join with short
   pauses, level to -14 LUFS, take word times from speech to text, and write the captions' words from `text`.
3. `pictures`: fill missing descriptions, **filter each one before it is drawn** (a description made from the person's
   line can name what the line did not), draw one per line at 720x1280, within the retry limit.
4. `render`: each picture for as long as its line is spoken, a slow zoom or pan, a short dissolve, pop-in word cards,
   captions, the AI label. Writes `<r2Prefix>clips/1.mp4`, `clips/1.jpg` and `clips/1.json`; events `clip_ready` (n 1),
   `done`.

Every step reports what it spent (`usage`, `costUsd`; model calls as `kind: "ai"`, also when it fails) and starts nothing
that could take the job past `maxUsd`. Failures use the engine's codes; `not_allowed` is new and goes into `problem.rs`.
Modal: a GPU image for the voice; secrets for fal and the models go only to the steps that call them.

## Website (built: `apps/web/src/cloud/Faceless.tsx`, `JobPage.tsx`)

Shown when `me.faceless`: the idea box (language, length, price) → waiting → the script, each line editable, with the
video's price → waiting → the video, download, "Made with AI" and the label reminder. Lists `faceless` jobs with the
others. Never offers the pictures or the voice on their own.

## Open (founder)

- **The price** above is the usual margin on estimated costs, not a decided price. A flat price per length instead, as for
  "Edit my video"? Is the script paid apart (as built) or inside the video's price?
- Captions in Roman letters (built so, the standing rule), or Devanagari as an option for story videos?
- The "Made with AI" mark: always on (as written here), or the person's choice where a platform does not ask for it?
- A choice of voice and of drawing style, or one of each to start?
- fal.ai account, and asking fal about selling the pictures. Listening to Veena before launch.
- Before turning on: have the lawyer check the privacy page and terms (they name fal.ai and the AI voice, marked "Draft").
