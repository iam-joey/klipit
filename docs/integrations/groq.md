# Groq speech-to-text

Read on 2026-12-31. Used for English (and other non-Hindi) speech. Code: `crates/engine/src/speech/groq.rs`.

Sources:
- https://console.groq.com/docs/speech-to-text
- https://console.groq.com/docs/model/whisper-large-v3-turbo
- https://console.groq.com/docs/rate-limits
- https://console.groq.com/docs/errors

## API

- `POST https://api.groq.com/openai/v1/audio/transcriptions` (OpenAI-compatible, multipart form), `Authorization: Bearer <key>`.
- Fields: `file` (or `url`), `model`, `language` (ISO-639-1, optional), `prompt` (up to 224 tokens, spelling and style only;
  see Filler words),
  `response_format` (`verbose_json` for times), `temperature`, `timestamp_granularities[]` (`word`, `segment`).
- Formats: flac, mp3, mp4, mpeg, mpga, m4a, ogg, wav, webm. Audio is downsampled to 16 kHz mono.

## Models and price

| Model | Price per hour of audio | Speed factor | Word error rate (their figure) |
|---|---|---|---|
| `whisper-large-v3-turbo` (default) | $0.04 | 216x | 12% |
| `whisper-large-v3` | $0.111 | 189x | 10.3% |

Each request is billed at least 10 seconds.

## Limits

- File upload: 25 MB on the free tier, 100 MB on the Developer tier; attachments at most 25 MB (larger files go by `url`).
  Our pieces are about 3.6 MB (15 minutes of 32 kbit/s Opus).
- Rate limits as the public page lists them (it calls them the base Developer limits), for both Whisper models:
  **10 requests a minute, 100 a day, 1,800 audio seconds an hour, 7,200 a day**. A 2-hour podcast is 7,200 audio seconds.
  **Higher limits have to be asked of Groq (or checked at console.groq.com/settings/limits) before launch.**
- 429 carries `retry-after` (seconds). Other errors: 400, 401, 403, 413, 422, 498 (flex tier full), 5xx (not billed).

## Filler words ("um", "uh")

Read on 2027-01-01. Whisper leaves most of them out, and what is not written cannot be cut. There is no switch for it; the
only lever is `prompt`, which Whisper writes in the style of.

- Groq's speech page: the prompt guides "style and context", holds 224 tokens and should be in the audio's language. It says
  nothing about fillers.
- OpenAI's guide for the same model names preserving filler words as a use of the prompt
  (https://developers.openai.com/api/docs/guides/speech-to-text). The sentence often quoted as its example ("Umm, let me
  think like, hmm...") kept none in our test and lost some the plain prompt had, so it is not used.
- What is sent (`ENGLISH_STYLE` in `speech/whisper_cpp.rs`, after the video's names): "Hello. Um, this is a conversation,
  uh, written with, um, full punctuation and, uh, capital letters."
- Measured with the local `whisper-large-v3-turbo` (the same model, **not Groq's servers**) on 82 minutes of English talk:
  25 fillers written with the old prompt, 74 with this one. Punctuation stayed. It does not catch every one.
- Sent for English and when the language is left to Whisper. A piece it then finds is not English (or Urdu, which is
  listened to again as Hindi anyway) is asked again without it, and both requests are billed. Nothing is sent for other
  languages.
- The prompt said back is taken out only at the very start of a piece's reply, word for word, and in less than 0.1 s a
  word. Anything else is kept.

**To check with a real key:** that Groq keeps fillers the same way, and how far into a 15-minute piece the prompt carries.

## What it means for us

- Word entries have only `word`, `start`, `end`: **no punctuation and no confidence** can be relied on. The engine takes the
  punctuation from the segment text, and takes a word's confidence from its segment's `avg_logprob`.
- **No speaker labels** (no diarization). Clips made from a Groq transcript have no `speakers.json`; the checks that use voices
  (host cutting in, a clip ending on the other person's line) then have nothing to go by.
- The audio is cut at quiet moments into pieces of about 15 minutes, sent in parallel, and put back on the video's clock.
- When Groq is rate limited or down and a Deepgram key is set, that piece is sent to Deepgram instead.

## Settings

| Environment variable | What |
|---|---|
| `CLIPKIT_GROQ_API_KEY` (or `GROQ_API_KEY`) | The key. Also saved like other keys (`clipkit keys set groq`). |
| `CLIPKIT_GROQ_BASE_URL` | Another address (tests use a fake server). |
| `CLIPKIT_GROQ_MODEL` | Default `whisper-large-v3-turbo`. |
| `CLIPKIT_GROQ_PIECE_SECONDS` | Length of a piece, default 900. |
