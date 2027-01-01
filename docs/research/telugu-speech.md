# Telugu and Telugu-English speech for "Edit my video" and clipping

Research only, 2027-01-01. Nothing was built, no paid API was called, and **no Telugu audio was tested**. Prices and
features are from the vendors' own pages unless marked. Follows the Hindi study in `~/clipkit-research/hindi-asr/report.md`
(2026-11-27).

## Pick

**Sarvam Saaras v4, batch, `mode=translit`, `timestamp_granularity=word`.** About **$0.33 per hour of audio**.

- One call gives Roman Telugu-English with a start and end for every word. No second romanising step.
- Sarvam's earlier models had the best Telugu score in the only independent comparison found.
- The price is about what Hindi costs today on Deepgram (`multi`, $0.31 to $0.35).
- Use Sarvam for Telugu only. English stays on Groq and Hindi on Deepgram.

**Backup: ElevenLabs Scribe v3** ($0.20, plus about $0.02 to romanise) if Sarvam fails the trial below.

**Trial before building.** The pick rests on an independent test of older models, on phone calls, not on podcasts.

## Cost per hour of podcast

| Path | Speech | Roman letters | Speech total |
|---|---|---|---|
| **Sarvam v4 translit (pick)** | $0.33 (₹29.40) | included | **$0.33** |
| Sarvam v4 with their speaker labels | $0.40 (₹35.40) | included | $0.40 |
| ElevenLabs Scribe v3 | $0.20 | about $0.02 (our LLM step) | $0.22 |
| Soniox | $0.10 | about $0.02 | $0.12 |
| Deepgram Nova-3 `multi` (already wired) | $0.31 to $0.35 | about $0.02 | $0.33 to $0.37 |
| For comparison: English today (Groq turbo) | $0.04 | none | $0.04 |

- Rupees at ₹88 to the dollar (assumed). Sarvam prices exclude GST.
- **Budget warning.** The target is AI plus speech under $0.50 per hour (`docs/phase1-plan.md`), and quotes assume $0.45
  (`apps/api/src/pricing.ts`). The AI requests cost roughly $0.22 per hour in the timed stand-in (not measured on real
  models). With Sarvam that is about **$0.55 for Telugu**; with Scribe about $0.44. Telugu needs its own price per hour in
  the quote, or the slightly higher cost accepted. Hindi on Deepgram is in the same position.
- Speaker labels are not needed: the English path (Groq) has none.

## Services compared

| Service | Telugu | Telugu-English mix | Word times | Filler words | $/hour | Licence |
|---|---|---|---|---|---|---|
| **Sarvam Saaras v4** | yes (`te-IN`) | yes, vendor claim; Roman output | yes (v4 only) | kept in `verbatim`; not stated for `translit` | 0.33 | paid API |
| ElevenLabs Scribe v3 | yes | secondary-language codes (batch) | yes | kept unless `no_verbatim=true` | 0.20 | paid API |
| Soniox `stt-async-v6` | yes | yes, vendor claim | per token (sub-word), join them | not documented | 0.10 | paid API |
| Deepgram Nova-3 | yes (`te`, and in 55-language `multi`) | yes (`multi`) | yes | filler option is English only; "uh/um" removed by default | 0.26 mono, 0.31 to 0.35 multi | paid API |
| Groq Whisper turbo / large-v3 | Whisper lists `te`; Groq's page lists no languages | no feature for it | yes | often dropped (community reports) | 0.04 / 0.111 | weights MIT, API paid |
| AI4Bharat IndicConformer 600M on Modal | yes | not documented | not documented | not documented | about 0.02 to 0.05 GPU time (estimate) | MIT, gated download |
| Google Chirp 3 | yes (`te-IN`) | writes the dominant language; mixing not documented | yes, batch up to 20 min | not documented | 0.96 (0.18 dynamic batch, up to 24 h wait) | paid API |

### Notes

- **Sarvam.** Saarika (v2.5) is deprecated: requests for it now return `saaras:v3` output. Word times are new with
  `saaras:v4`, in every mode except `translate`, REST (30 s per request) and batch (2 h per file). A word's time can be
  `null` when it could not be timed. This changes the Hindi study, which found chunk times only.
- **Sarvam fillers.** `verbatim` is documented to keep them but writes native script. `translit`'s example reads as the
  verbatim one in Roman letters, but the docs do not promise fillers. Check in the trial. If they are lost, use `verbatim`
  and our romaniser.
- **Scribe.** Telugu is in the vendor's "high accuracy" tier (5 to 10% error, stated for v2). Output is in Telugu script.
  Keyterms +$0.05 an hour. Free tier 4.5 hours.
- **Soniox.** Its 1.25% Telugu error rate is its own study and is far from independent numbers for the others; ignore it.
  Files up to 300 minutes. No Roman output.
- **Deepgram.** The cheapest to add, since `multi` already covers Telugu. Its 43.1% score below is from before Telugu model
  updates (the latest, batch, 2026-12-21), so it belongs in the trial. Its pricing page refused the request today; the
  prices are the Hindi study's and the engine's (`model/prices.rs`).
- **Groq Whisper.** Not recommended: weak on Telugu and no control over mixing or fillers. In the Hindi study Whisper turbo
  dropped whole sentences of mixed speech.
- **IndicConformer.** No word times from the model card, so we would need a separate aligner, and a GPU (`phase1-plan.md`:
  no GPU in Phase 1). AI4Bharat now points to Indic-Transcribe (BodhanAI): gated, licence not read, no word times
  documented.
- **Chirp.** Too dear at normal speed, and needs a Google Cloud account.

## Accuracy evidence

Voice of India benchmark (arXiv 2604.19151), Telugu, 51.7 hours of unscripted **phone** calls, error rate that forgives
spelling variants. Lower is better.

| Model | Telugu WER |
|---|---|
| Sarvam Audio | 18.2% |
| Sarvam Saarika 2.5 | 18.9% |
| Amazon Transcribe | 19.7% |
| Gemini 3 Pro | 21.9% |
| ElevenLabs Scribe v2 | 23.0% |
| IndicConformer | 23.7% |
| Gemini 3 Flash | 27.9% |
| Deepgram Nova-3 | 43.1% |
| GPT-4o Transcribe | 69.3% |

Not in it: Saaras v4, Scribe v3, Soniox, Whisper, Chirp. It has no Telugu-English result, and no independent test of
Telugu-English podcasts was found.

## Roman letters

Captions are Roman, as for Hinglish; native script only if the user asks.

| Option | Cost per hour of speech | Verdict |
|---|---|---|
| **Sarvam `translit` inside transcription** | nothing extra | **Use it.** Word times come with it. |
| Our LLM step (`speech/roman.rs`, Haiku), extended to Telugu | about $0.02 (estimate; Telugu token counts not measured) | For Scribe, Soniox, Deepgram, and the user's own subtitles. Already keeps one word per word. |
| Rule table in the engine (like `transliterate` for Devanagari) | free | Needed as the fallback. Telugu spelling is regular, so it reads well; English words come out as they sound. |
| Sarvam transliterate API | about $1.20 to $1.40 (₹2 per 1,000 characters) | No: four times the transcription. |
| AI4Bharat IndicXlit (MIT, 11M parameters, runs on CPU) | free | No: 54.6% top-1 on native Telugu words against reference spellings, and old dependencies (fairseq). |

## What it takes in the app (later)

- A Sarvam service in `crates/engine/src/speech/` (batch: upload, start, poll, download), its price in `model/prices.rs`, its
  key in the cloud secrets. Group tokens or handle `null` word times.
- **Telugu in the language choice** (web and API take only `en` and `hi`) and in detection. Detection must not trust an
  "English" guess for mixed speech (the Hinglish bug): the existing Deepgram `multi` probe can also count Telugu letters
  (U+0C00 to U+0C7F).
- A `te` filler list in `clips/fillers.json`, thinking sounds only (without a list only pauses are cut). Words like "ante"
  are cut only at a clip's start, as "matlab" is in Hindi.
- Pass the video's names as Sarvam `keyterms` (up to 50); tell the proofreading prompt about Telugu and keep its
  never-change rule for Telugu words.
- Keep the Telugu rule table as the guard that no Telugu script reaches captions or titles.

## Trial before building (needs a yes: under $1)

- 10 minutes: pure Telugu, Telugu-heavy with English, English-heavy with Telugu, from two or three creators.
- Sarvam (`translit` and `verbatim`), Scribe v3, Deepgram `multi`, Soniox. Keys needed: Sarvam, ElevenLabs, Soniox.
- A Telugu reader judges. Check words kept, English words spelled as English, fillers kept, word times on the cut points,
  Roman spelling a creator would accept, batch turnaround (it sets the time to the first clip).

## Not proved

- No audio run. Accuracy on podcasts, filler behaviour in `translit`, and Sarvam batch speed are unknown.
- Vendor claims about mixed speech have no numbers behind them.
- Sarvam rate limits at many users at once were not checked.

## Sources

- Deepgram: [languages](https://developers.deepgram.com/docs/models-languages-overview),
  [code switching](https://developers.deepgram.com/docs/multilingual-code-switching),
  [filler words](https://developers.deepgram.com/docs/filler-words),
  [2026-12-21 changelog](https://developers.deepgram.com/changelog/2026/12/21)
- Groq: [speech to text](https://console.groq.com/docs/speech-to-text); Whisper [licence](https://github.com/openai/whisper)
- ElevenLabs: [speech to text](https://elevenlabs.io/docs/overview/capabilities/speech-to-text),
  [API reference](https://elevenlabs.io/docs/api-reference/speech-to-text/convert), [prices](https://elevenlabs.io/pricing/api)
- Soniox: [models](https://docs.soniox.com/stt/models), [languages](https://docs.soniox.com/stt/concepts/supported-languages),
  [timestamps](https://docs.soniox.com/stt/concepts/timestamps), [prices](https://soniox.com/pricing)
- Sarvam: [Saaras](https://docs.sarvam.ai/api/getting-started/models/saaras),
  [transcribe API](https://docs.sarvam.ai/api-reference-docs/speech-to-text/transcribe),
  [batch](https://docs.sarvam.ai/api/api-guides-tutorials/speech-to-text/batch-api),
  [Saarika](https://docs.sarvam.ai/api/getting-started/models/saarika),
  [transliteration](https://docs.sarvam.ai/api-reference-docs/text/transliterate-text),
  [prices](https://docs.sarvam.ai/api-reference-docs/getting-started/pricing)
- AI4Bharat: [IndicConformer](https://huggingface.co/ai4bharat/indic-conformer-600m-multilingual),
  [IndicXlit](https://github.com/AI4Bharat/IndicXlit); [Modal prices](https://modal.com/pricing)
- Google: [Chirp 3](https://docs.cloud.google.com/speech-to-text/docs/models/chirp-3),
  [languages](https://docs.cloud.google.com/speech-to-text/docs/speech-to-text-supported-languages),
  [prices](https://cloud.google.com/speech-to-text/pricing)
- Benchmark: [Voice of India](https://arxiv.org/abs/2604.19151)
