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
