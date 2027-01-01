# OpenRouter

Read on 2026-12-31. Used for picking clips (a cheap model reads everything, a strong model makes the final picks) and the small
text steps. Code: `crates/engine/src/model/{openrouter,compat,tiers,cache}.rs`.

Sources:
- https://openrouter.ai/docs/use-cases/usage-accounting
- https://openrouter.ai/docs/features/prompt-caching
- https://openrouter.ai/docs/use-cases/reasoning-tokens
- https://openrouter.ai/docs/api/reference/errors-and-debugging
- https://openrouter.ai/docs/guides/features/structured-outputs
- https://openrouter.ai/api/v1/models (ids and prices)

## API

- `POST https://openrouter.ai/api/v1/chat/completions`, `Authorization: Bearer <key>`.
- Every reply has `usage`: `prompt_tokens`, `completion_tokens`, `total_tokens`, `prompt_tokens_details.cached_tokens` and
  `.cache_write_tokens`, `completion_tokens_details.reasoning_tokens`, and `cost` (what the account was charged). The old
  `usage: {include: true}` is deprecated and does nothing.
- `reasoning: {effort: "low" | "medium" | "high" | ...}`. Reasoning tokens are billed as output. Claude Sonnet 5.5 thinks at
  `high` unless told otherwise, so the engine always says which effort it wants.
- A 200 reply can still hold only an `error` object. 402 no credit, 429 rate limited (`Retry-After` sometimes), 502 model down,
  503 no provider.
- Structured outputs (`response_format: {type: "json_schema"}`) depend on the provider behind a model; the engine asks for
  `json_object` with the schema in the prompt and checks the reply itself.
- Prompt caching: Anthropic needs `cache_control` (write 1.25x input, read 0.1x, 5 minutes); Gemini and OpenAI cache by
  themselves. The engine does not ask for it: its requests are sent side by side, so there is little to read back. It keeps its own
  cache of answers instead (below).

## Models and prices (US dollars per million tokens, 2026-12-31)

| Id | Input | Output | Used for |
|---|---|---|---|
| `anthropic/claude-haiku-5.5` | 0.10 | 0.50 | cheap first pass, proofreading, romanising |
| `anthropic/claude-sonnet-5.5` | 2.00 | 10.00 | final picks, the check of clip endings |
| `anthropic/claude-sonnet-5.6` | 2.00 | 10.00 | same price; not tried by us yet |
| `google/gemini-3.5-flash-lite` | 0.30 | 2.50 | another cheap choice |
| `google/gemini-3.8-flash` | 0.825 | 4.125 | |
| `deepseek/deepseek-v4.1-flash` | 0.05 | 0.24 | cheapest |

## Settings

| Environment variable | Default |
|---|---|
| `CLIPKIT_OPENROUTER_API_KEY` (Cloud also `OPENROUTER_API_KEY`) | |
| `CLIPKIT_OPENROUTER_BASE_URL` | `https://openrouter.ai/api/v1` |
| `CLIPKIT_OPENROUTER_ZDR`, `CLIPKIT_OPENROUTER_DENY_DATA_COLLECTION` | on; see [retention.md](retention.md) |
| `CLIPKIT_OPENROUTER_ALLOW_RETAINING` | off; `on` allows endpoints that keep prompts for abuse checks |
| `CLIPKIT_PICK_RECIPE` | `tiered` on OpenRouter; `single` goes back to the one-model way |
| `CLIPKIT_PICK_CHEAP_MODEL` | `anthropic/claude-haiku-5.5` |
| `CLIPKIT_PICK_STRONG_MODEL` | the model chosen in Settings, else `anthropic/claude-sonnet-5.5` |
| `CLIPKIT_PICK_CHEAP_EFFORT` | `low` |
| `CLIPKIT_PICK_STRONG_EFFORT` | `medium` |
| `CLIPKIT_PICK_OPENING_MODEL`, `CLIPKIT_PICK_OPENING_EFFORT` | the strong model and effort. The model that picks from the opening of a long video by itself, whose clip comes first. `anthropic/claude-haiku-5.5` (zero retention, [retention.md](retention.md)) makes it sooner; what it picks passes the same checks, and the final ranking decides its place |
| `CLIPKIT_ANSWER_CACHE` | a folder for saved answers, default `<home>/cache/answers`; `off` turns it off |
| `CLIPKIT_ANSWER_SCOPE` | who saved answers are shared among: the user's id, or `shared` for a public video with the usual options. In Cloud nothing is saved without it |
| `CLIPKIT_JOB_MAX_USD` | the most a whole job may spend on AI; 3 on a server, none on a Mac. Counted from `pick-usage.json`, so pass each step the full figure, not what is left |
| `CLIPKIT_MODE` | set `cloud` on the worker: no provider error text in logs. A process with `CLIPKIT_ANSWER_SCOPE` set is treated the same |
