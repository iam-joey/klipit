# Security review: provider data retention (branch p1-retention), 2027-01-01

Reviewed: `git diff main...p1-retention` at ec459c0. The engine's tests for `privacy`, `openrouter`, `deepgram`, `compat`,
`groq` and `api::` pass (39, 1 ignored). Nothing was sent to a paid service; only public documentation and OpenRouter's
public ZDR endpoint list were fetched.

**Merge gate: not passed until M1 is fixed.** No critical or high. 1 medium, 3 low, 1 note. The request code is right as
far as a request can go; M1 and L1 are closed by two go-live steps (or, for M1, by not offering the model).

Tests, each failing until fixed: `crates/engine/tests/security_retention.rs`
(`cargo test -p clipkit-engine --test security_retention`) for M1 and L1.

## Medium

### M1. With the defaults, `zdr: true` can still go to an endpoint that keeps prompts
- Where: `crates/engine/src/model/openrouter.rs:35` (the model offered), `model/privacy.rs:44` (what is asked);
  `docs/integrations/cloudflare-deploy.md:8` (the by-hand steps, which say nothing of it).
- What happens: OpenRouter's `zdr: true` follows the account's choice about "Safety Retention" endpoints, which may keep
  prompts and replies to prevent abuse. A self-serve account that has chosen nothing allows them. Every endpoint of
  `google/gemini-3.8-flash` is of that kind, so a person who picks it in Settings has their transcript and pictures sent
  there, with no error. `openai/gpt-4o` (docker's default for a hand-set OpenRouter, `docker/entrypoint.sh:17`) has one such
  endpoint and one without. The default Claude models have none.
- No request field excludes them: only the account setting or a guardrail does
  (https://openrouter.ai/docs/guides/features/zdr#allowing-or-excluding-safety-retention).
- `retention.md` says this, but nothing makes the operator do it.
- Fix: add "Privacy settings: ZDR only" to the go-live account steps (then Gemini through OpenRouter fails closed), or stop
  offering that model while `CLIPKIT_OPENROUTER_ZDR` is on.

## Low

### L1. Groq's zero data retention is in no go-live step
- Where: `docs/integrations/cloudflare-deploy.md:8`; `speech/groq.rs:176` (no field exists to send, checked at
  https://console.groq.com/docs/your-data).
- What happens: English speech, the usual case, goes to Groq. Until Console > Settings > Data Controls has Zero Data
  Retention on, audio may be logged for up to 30 days. Only `retention.md` says to turn it on.
- Fix: add it to the go-live account steps.

### L2. An operator's Anthropic or Gemini key is used with no retention control, ahead of OpenRouter
- Where: `model/mod.rs:42` (`KEYED` order) and `:328`; `chat/driver.rs:110`; `cloud/src/workers.rs:33` passes both keys;
  `docker/cloud-compose.yaml:33` passes Anthropic's.
- What happens: in the cloud, if either key is set, it is preferred over OpenRouter and a person can pick it. None of the
  three switches applies. A free-tier Gemini key may also be trained on. `retention.md` excludes only "a person's own" key.
- Not affected: the Cloudflare/Modal deploy, which gives the engine only Groq, Deepgram and OpenRouter keys.
- Fix: say in `retention.md` that an operator's direct keys follow that account's terms and are not to be set where this
  promise is made (or leave them out of the cloud's list). No test: which of the two is a product choice.

### L3. A new test can read the developer's real OpenRouter key
- Where: `model/api.rs:288` (`an_openrouter_set_up_by_hand_is_asked_to_keep_nothing_either`).
- What happens: it uses the id `openrouter` outside `with_home`, so `secrets::find` looks in the real Keychain service and
  the `CLIPKIT_*` variables. A key found there is sent to the local stand-in, and the assert message prints the whole
  request, key included, if it fails (test output, CI logs). Nothing leaves the computer otherwise.
- Fix: wrap the test in `crate::process::with_home(...)`, as the `compat.rs` test is.

## Note
- `privacy::is_openrouter` reads the host with `host_of`, not as `ureq` does: a hand-written `https://openrouter.ai\api\v1`
  under another id would get no rules. Only a file the person writes themselves; no change needed.

## Checked and holding
- **Every path.** OpenRouter: all JSON requests (picking, scouting, titles, frames, proofreading, romanising, posts, gaming,
  blind and stand-alone passes, connection test) go through `Compat::ask_json` or `ApiProvider::ask_json`; the chat editor
  through `Compat::round`. Both `Compat` paths call `extras`. Retries (`http::post`, the schema retry) resend the rules.
  No other code in the product calls OpenRouter, Deepgram or Groq (the gateway and the API Worker do not).
- **Deepgram.** One sending function; the key-term retry, Hindi/`multi`, detection, and both Groq hand-overs (Hindi or an
  unknown language, and a piece Groq cannot take) use it. The key check and Groq's `/models` send no content.
- **Operator only.** The switches are environment variables; no setting, command or job field sets one. Cloud workers get
  the operator's `CLIPKIT_*`; the Modal secrets set none, so they are on. Only `0`, `off`, `false`, `no` turn one off.
  Language and key terms are URL-encoded, so they cannot add `mip_opt_out=false`. The cloud's model list is fixed, so a
  person cannot type a variant such as `:online`.
- **Fails closed.** `zdr` and `data_collection` are hard filters. A refusal (404 when no endpoint fits) is an error: it is
  not retried without the rules, and there is no change of provider after a failed request. M1 is the exception in what
  counts as fitting.
- **Names and values** match the providers' pages: `provider.zdr`, `provider.data_collection: "deny"`, `mip_opt_out=true`,
  and no Groq request field.
- **No secrets** in the diff; the new tests use stand-in servers (see L3).

## Re-check, 2027-01-01 (head 7c51159)

**Merge gate: not passed until R1 is fixed** (one line). M1, L1 and L3 are fixed. L2 by documentation is accepted.
1 new medium (R1), which breaks a setup path and leaks nothing.

Run here: engine unit tests 1515 pass, 6 ignored, 1 fails only because `packages/captions` is not installed in this
worktree; `security_retention` (M1, L1 as first written) and `security_lane1` pass; deploy and review tests 10 pass;
`sh -n` on both changed scripts. No paid service was called.

- **M1, fixed.** Gemini is offered only with `CLIPKIT_OPENROUTER_ALLOW_RETAINING` saying yes; a saved choice of it falls
  back to Sonnet. Every non-Claude model is sent `ignore`, on all three request paths, so a model named by hand or by an
  environment variable is refused, not served with retention. In OpenRouter's public list today the Safety Retention
  endpoints are exactly `openai`, `google-vertex` and `azure` (all covered) and no Claude model has one; a base slug in
  `ignore` covers its regions. The list is fixed in the code, so "ZDR only" in the account still matters: it is a go-live step.
- **L1, fixed.** In the go-live steps and printed by `go-live.sh`.
- **L2, accepted as documentation.** No person using the product can cause it. The Cloudflare/Modal deploy writes its
  secrets with `--force` from a fixed list with no Anthropic or Gemini key. Refusing to start in cloud mode is not needed
  for this merge, and as a rule in the engine it would leave `docker/cloud-compose.yaml` (which passes only an Anthropic key)
  with no model. If a guard in code is wanted, the small one is in the engine lane: add the Anthropic and Gemini key names
  to what `deploy/modal/runner.py` `step_env` never passes (its `*_API_KEY` rule would pass a key added by hand).
- **L3, fixed.** Own home, Keychain service and fake key.
- **Docker's default model** (`anthropic/claude-sonnet-5.5`): fine, it has two endpoints with no retention and a known price.

### R1 (medium). Setup's OpenRouter preset can no longer be answered
- Where: `crates/engine/src/setup.rs:374` (`model: "openai/gpt-4o"`); `apps/web/src/screens/setup/ThinkingCard.tsx:238`
  adds a preset with no model.
- What happens: the entry goes to `providers.json`, replaces the built-in OpenRouter, and every request carries
  `ignore: [..., "openai", "azure"]`. Both of `gpt-4o`'s endpoints are those, so every pick fails. Before 7c51159 Azure's
  answered. The same holds, with no test, for a `providers.json` already written with this model (by Setup, or by Docker's
  old default in `/data`, which is not rewritten) and for `CLIPKIT_OPENROUTER_MODEL=openai/...`.
- Fix: make the preset `anthropic/claude-sonnet-5.5`, as Docker's now is (and `apps/web/src/bridge/mock.ts:202` to match).
  Say in `retention.md` that an older entry with an OpenAI or Google model has to be changed.
- Test, failing until fixed: `the_openrouter_preset_names_a_model_that_can_answer_with_the_default_switches`.
