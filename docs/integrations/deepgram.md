# Deepgram speech-to-text

Read on 2026-12-31. Used for Hindi, Hinglish and mixed Hindi/English speech, and as the fallback when Groq cannot be used.
Code: `crates/engine/src/speech/deepgram.rs`.

Sources:
- https://developers.deepgram.com/docs/models-languages-overview
- https://developers.deepgram.com/docs/multilingual-code-switching
- https://developers.deepgram.com/docs/getting-started-with-pre-recorded-audio
- https://deepgram.com/pricing (the page refused an automated fetch; the figures below are as a web search quoted it)

## API

- `POST https://api.deepgram.com/v1/listen` with the sound as the body, `Authorization: Token <key>`.
- `model=nova-3`. For Hindi and Hinglish `language=multi`: code-switching, every word in its own language (Hindi in
  Devanagari, English in Latin letters). `multi` covers English, Spanish, French, German, Hindi, Russian, Portuguese,
  Japanese, Italian, Dutch and more. Nova-3 is still the current general model for recordings (Flux is for live voice agents).
- `punctuate`, `diarize`, `keyterm` as before.

## Filler words ("um", "uh")

Read on 2027-01-01: https://developers.deepgram.com/docs/filler-words

- Without `filler_words=true` Deepgram strips "uh" and "um" from the transcript.
- Documented for the Nova, Nova-2 and Nova-3 general models, **in English only**. It writes uh, um, mhmm, mm-mm, uh-uh,
  uh-huh and nuh-uh (only uh and um are among the fillers we cut). The page does not mention `multi` or Hindi.
- Sent for `language=en` and with `detect_language`. Not sent with `multi` (Hindi, Hinglish): not documented.
- No documented setting keeps fillers for `hi` or `multi` (the filler words page lists English only). If Hinglish
  fillers are wanted from a service: Sarvam `saaras:v4` with `mode=verbatim` documents kept fillers and word times
  (₹29.40 an hour); not tried.
- A request left to detect the language that is refused (HTTP 400) is tried once more without it.

**To check with a real key:** the words and times for an English recording, and whether `multi` keeps any fillers.

## Limits

2 GB a file; a request that runs over 10 minutes fails with 504; 100 concurrent requests per project.

## Price (per minute of audio, pay as you go)

| | Official page, as quoted | What third parties say for recordings | What the engine counts |
|---|---|---|---|
| Nova-3 one language | $0.0048 | $0.0043 | $0.0043 |
| Nova-3 `multi` | $0.0058 | $0.0052 | $0.0058 |

The official page does not clearly say whether its figures are for live or recorded sound. Third parties say diarization is
included for recordings and costs $0.002 a minute only on live sound. **Check the first real invoice.**

At $0.0058 a minute a Hindi podcast costs about $0.35 an hour for speech alone.

## Settings

| Environment variable | What |
|---|---|
| `CLIPKIT_DEEPGRAM_API_KEY` (or `DEEPGRAM_API_KEY`) | The key. |
| `CLIPKIT_DEEPGRAM_BASE_URL` | Another address (tests use a fake server). |
| `CLIPKIT_DEEPGRAM_MIP_OPT_OUT` | On; see [retention.md](retention.md). |
