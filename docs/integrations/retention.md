# What providers keep

Read on 2027-01-01. A video's sound goes to Deepgram or Groq; its words (and some pictures) go to a model through OpenRouter.
The engine asks them not to keep it and not to learn from it wherever a request can say so. Code: `crates/engine/src/model/privacy.rs`.

## Switches

Each is on unless the variable is `off` (or `0`, `false`, `no`). The desktop app and the cloud are alike.

| Environment variable | What every request then says |
|---|---|
| `CLIPKIT_OPENROUTER_ZDR` | `"provider": {"zdr": true}` |
| `CLIPKIT_OPENROUTER_DENY_DATA_COLLECTION` | `"provider": {"data_collection": "deny"}` |
| `CLIPKIT_DEEPGRAM_MIP_OPT_OUT` | `?mip_opt_out=true` on `/v1/listen` |

Groq has no such request setting (see below).

## To do by hand, once, in the operator's accounts

- **Groq:** turn on Zero Data Retention in Console > Settings > Data Controls. Until then nothing in the code turns it on.
- **OpenRouter:** in [privacy settings](https://openrouter.ai/settings/privacy), choose "ZDR only", and leave input/output logging
  and "use of inputs/outputs" off (they are off by default). A request's `zdr: true` still allows "Safety Retention" endpoints
  (kept for abuse checks, not training) unless the account says "ZDR only".

## OpenRouter

- `data_collection: "deny"` routes only to providers that do not collect user data; the default is `allow`.
- `zdr: true` routes only to Zero Data Retention endpoints. A request can add this but cannot take away what the account enforces.
- OpenRouter does not store prompts or replies unless one of the two logging settings is turned on; it keeps request metadata, may
  keep a small anonymous sample for categorising, and may keep content flagged as child abuse material.
- A model with no endpoint that fits cannot be used while the switches are on. In the public list
  (https://openrouter.ai/api/v1/endpoints/zdr, 2027-01-01):
  - `anthropic/claude-sonnet-5.5` and `claude-haiku-5.5` (the defaults): Amazon Bedrock and Google Vertex, neither with Safety
    Retention, at the same token prices as in [openrouter.md](openrouter.md).
  - `deepseek/deepseek-v4.1-flash`: many. Which one answers sets the price, which the reply reports.
  - `google/gemini-3.8-flash`: only endpoints with Safety Retention, so it stops working if the account is "ZDR only".
- Price: the docs name no fee. Fewer endpoints can mean a dearer one answers, or none when they are busy.
- An OpenRouter set up by hand in `providers.json` (id `openrouter`, or an `openrouter.ai` address) is sent the same rules.

Sources: [zero data retention](https://openrouter.ai/docs/guides/features/zdr),
[provider routing](https://openrouter.ai/docs/guides/routing/provider-selection),
[data collection](https://openrouter.ai/docs/guides/privacy/data-collection).

## Deepgram

- `mip_opt_out=true` takes a request out of the Model Improvement Program; opted-out data is "retained only for the duration
  necessary to process the request".
- Price: since 2026-03-05 Pay as you Go and Growth customers can opt in or out with no change to the listed rates. The API
  reference still says to check the docs for pricing effects, and nothing read here covers Enterprise contracts.

Sources: [Model Improvement Program](https://developers.deepgram.com/docs/the-deepgram-model-improvement-partnership-program),
[changelog, 2026-03-05](https://developers.deepgram.com/changelog/2026/3/5),
[pre-recorded audio reference](https://developers.deepgram.com/reference/speech-to-text/listen-pre-recorded).

## Groq

- Audio transcription is not kept by default, but may be logged for up to 30 days to fix faults or look into abuse.
- Zero Data Retention is available to all customers as a console setting, for transcription too. It turns off batch and
  fine-tuning, which Clipkit does not use. No fee is named.
- The services agreement (section 4.2) does not let Groq train on inputs or outputs without the customer's permission.

Sources: [your data](https://console.groq.com/docs/your-data),
[services agreement](https://console.groq.com/docs/legal/services-agreement).

## Not covered

A person's own Anthropic or Gemini key, Claude Code, Codex and other hand-set services follow their own account terms.
