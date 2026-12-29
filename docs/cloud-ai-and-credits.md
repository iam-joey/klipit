# Clipkit Cloud: AI gateway and credits

Two pieces, built side by side on top of `cloud-foundation.md`. Self-hosted Clipkit and the desktop app behave exactly as
today when `CLIPKIT_MODE` is not `cloud` (Claude Code, Codex and `providers.json` keep working; no credits anywhere).

## 1. AI gateway (branch `ai-gateway`): our own API keys, any model

Goal: in Cloud nobody needs Claude Code or Codex. Every AI step (finding clips, titles, covers' prompts, vision checks, the
chat editor) runs on API keys the operator sets, on a model the user picks from a short list.

- **New providers in `crates/engine/src/model/`** (each one file, behind the existing `ModelProvider` trait):
  - `anthropic.rs`: the Messages API directly (`x-api-key`, `anthropic-version`), with images (`sees_pictures` true),
    tool use and prompt caching. Key: `CLIPKIT_ANTHROPIC_API_KEY` (or `ANTHROPIC_API_KEY`).
  - `gemini.rs`: Google's Gemini API (its OpenAI-compatible endpoint is fine), images, tools. Key: `CLIPKIT_GEMINI_API_KEY`.
  - OpenRouter: an `api.rs`-style provider with a built-in entry (no `providers.json` needed). Key: `CLIPKIT_OPENROUTER_API_KEY`.
    Take the real cost from OpenRouter's usage accounting in the reply when given.
  - All of them: base URL overridable by env (`CLIPKIT_ANTHROPIC_BASE_URL`, ...) so tests point them at a local fake server.
- **Every request reports `prices::Usage`** (tokens, cache tokens, `cost_usd`, model) through `prices::report_usage`, on every
  path, including the chat loop and retries. This is what credits charge from: a request with no usage is a bug.
  Add Gemini and OpenRouter prices to `prices.rs` (current model ids and prices from the providers' own pages; mark the date).
- **Model picker:** a curated list per job kind (picking clips, chat editing, vision), each with a plain note and a
  relative cost (`$`, `$$`, `$$$`). Default: Sonnet 5.5 for picking and chat, Haiku 5.5 / a Gemini Flash for cheap checks.
  In cloud mode only providers whose key is set are shown; Claude Code and Codex are hidden.
  Self-hosted: the same API providers are offered too, with the key typed in Settings (kept like the other secrets).
- **Chat editor over the API:** `crates/engine/src/chat/api_loop.rs`: a tool-calling loop that sends the same tool list
  `chat/tools.rs` exposes (`call(chat, name, args)`), runs the tools, sends results back, streams text to the UI exactly as
  the Claude Code chat does today. Cloud mode uses this loop; self-hosted can pick it or keep Claude Code.
- **Errors:** rate limit / overloaded / out of money on our key / bad key each become a clear `Problem` (the user never sees
  our key or raw provider errors). Retry with backoff on 429/529/5xx, at most 3 tries.
- Tests use a local fake HTTP server only. **Never call a real AI API in tests, never spend money.**

## 2. Credits (branch `credits`): users pay for what the AI and the machine use

Unit: **1 credit = 1 US cent of what the user is charged.** What we are charged × `CLIPKIT_CREDIT_MARGIN` (default `3`) = what the
user is charged. Rounded up to whole credits per job, never below 1 for a job that used anything.

- **Gateway (`crates/cloud`)** owns all money. New table `credit_ledger(id, user_id, delta, kind, job_id, detail_json,
  created_at)`; balance = sum of `delta`. Holds: `credit_holds(user_id, job_id, amount, created_at)`.
  - Sign-up grant: `CLIPKIT_SIGNUP_CREDITS` (default 100).
  - Operator tool until payments exist: `clipkit-cloud credits grant <email> <n> [--note ...]` and `credits show <email>`.
  - `GET /api/credits` (browser, signed in): `{balance, held, history:[...last 50]}` (served by the gateway, not proxied).
- **Internal API for workers** (same rules as the Slot API: loopback only, worker token):
  - `POST /internal/credits/hold {job_id, estimate}` → `200 {held}` or `402 {code:"out_of_credits", balance, needed}`.
  - `POST /internal/credits/charge {job_id, kind, cost_usd, detail}` (kind: `ai`, `speech`, `render`, `storage`):
    adds a negative ledger row (cost × margin, in credits, fractions carried within the job) and answers `{balance}`.
    When a job has used more than its hold and the balance is gone, answer `402`: the worker stops the job like a cancel,
    keeps what is done, and the UI says "Out of credits".
  - `POST /internal/credits/release {job_id}`: drops the rest of the hold when the job ends (done, failed, cancelled).
- **Worker (`crates/engine`, `crates/server`)**, only when `CLIPKIT_MODE=cloud` and `CLIPKIT_GATEWAY_URL` is set:
  - Before a job: estimate (video minutes × chosen model's typical cost per minute + speech + render), hold it; refuse to
    start with `out_of_credits` when the hold fails.
  - After every AI request (the `Usage` the provider reported), every speech run (`prices::speech_cost`) and every render
    (`CLIPKIT_RENDER_COST_PER_MIN`, default 0.002 USD per output minute): charge.
  - `estimate_job` command: credits a job would take for a video and the chosen model, shown before the user starts.
- **Hard limits:** `CLIPKIT_DAILY_CREDIT_CAP` per user (default off), and a job never holds more than its estimate × 2 without
  asking again.
- **UI:** balance in the header (cloud only), cost estimate on the start button ("Find clips · ~12 credits"), an
  "Out of credits" state, Settings → Credits with history. Nothing of this in self-hosted or desktop.

## Seam between the two

The AI gateway branch makes sure every AI call reports a complete `Usage` with `cost_usd`. The credits branch reads it
(after `prices::last_usage()` / in a hook at `report_usage`) and charges. Neither branch changes the other's files beyond that
seam; `prices.rs` gets new prices from `ai-gateway` only.

## Done means

- Cloud with only `CLIPKIT_ANTHROPIC_API_KEY` set (pointed at a fake server in tests): a user finds clips and chats with the
  editor, no Claude Code on the machine.
- A new user starts with 100 credits; a job shows its estimate, holds, charges per request, releases; the ledger adds up;
  a user with 0 credits cannot start a job; a job that runs out stops cleanly with parts kept.
- Self-hosted and desktop: all existing tests pass, nothing changes.
