# Chat editors that run on a user's own Claude or ChatGPT/Codex subscription

Research date: 2026-11-24. Scope: only apps that wrap an existing subscription (no API key) in a chat or GUI. This builds on [ai-harness-study.md](./ai-harness-study.md) and does not repeat it.

Method: I cloned and read the source of 17 repos (shallow clones, latest `main` as of 2026-11-23/24), fetched the current Anthropic and OpenAI pages, and ran one live experiment against the Claude Code installed on this Mac (haiku, no tools, a few cents of subscription quota). I did **not** have `codex` installed, so every Codex claim comes from reading the Codex source and docs, not from a live run. Anything I could not verify is marked as such.

---

## 1. Bottom line

1. **Use our own thin Rust "agent session" layer with two direct backends**, not ACP and not the Agent SDK:
   - Claude: one long-lived `claude -p --input-format stream-json --output-format stream-json ...` process per open chat.
   - Codex: one `codex app-server` process (JSON-RPC over stdio) holding one thread per chat.
2. **Our editing tools are one MCP server running inside the Tauri app** (HTTP on `127.0.0.1`, random port, per-chat bearer token). Both Claude and Codex are pointed at it. T3 Code does exactly this for both providers.
3. **Chat history is ours.** We store the visible transcript, the provider session id, and a "turn to document version" ledger on disk. Provider sessions (`--resume`, `thread/resume`) are a convenience for context, never the source of truth. Claude deletes its own transcripts after 30 days, so we must survive losing them.
4. **The legal position is only clean if we spawn the user's own, unmodified `claude` / `codex` binary that the user logged in themselves.** We never read, copy or store their tokens. Anthropic's pages are explicit about what is forbidden and about the one thing that is allowed. Get written confirmation from Anthropic before shipping the Claude path (section 3).
5. **ACP (Agent Client Protocol) is a good second choice and a cheap later add-on**, because our internal trait mirrors it. It is not the first choice because the adapters are Node programs built on Anthropic's proprietary Agent SDK, which is the exact thing Anthropic's "use an API key" language is aimed at.

---

## 2. What I measured on this Mac (live)

Claude Code 2.1.330, logged in with a claude.ai subscription, model `haiku`, `--tools ""`, no MCP, `--no-session-persistence`, one process, two user messages sent on stdin:

| Step | Time since spawn |
|---|---|
| `system/init` event arrives | 1.9 s |
| `rate_limit_event` (five_hour window, status `allowed`) | 2.6 s |
| first `text_delta` of turn 1 | 2.9 s |
| `result` of turn 1 (`total_cost_usd` 0.00146) | 2.9 s |
| first `text_delta` of turn 2 (same process) | **0.7 s after sending** |
| `result` of turn 2 (`total_cost_usd` 0.00226) | 3.65 s |

What this proves:
- A **long-lived process accepts many user messages** via `{"type":"user","session_id":"","message":{"role":"user","content":"..."},"parent_tool_use_id":null}` on stdin. Cold start is about 2 s, a warm follow-up about 0.7 s to first token. Per-message spawning (what opcode and Sculptor do) pays the 2 s every time.
- `system/init` reported `apiKeySource: "none"`, which is how we confirm the run is on the subscription and not an API key.
- `rate_limit_event.rate_limit_info` carries `status`, `resetsAt`, `rateLimitType: "five_hour"`, `overageStatus`, `isUsingOverage` and a `unifiedWindows` object. That is our subscription meter for free.
- `claude auth status` returns JSON (`loggedIn`, `authMethod: "claude.ai"`, `loginExpiresAt`, `configDirectory`) in **0.14 s**, so login detection never needs us to touch credentials.
- Not measured: cold start with our MCP server attached (Claude waits for it, up to 30 s by default; a local HTTP server should be instant), a larger model, and anything on Codex.

---

## 3. What the terms say (quoted; pages fetched 2026-11-24)

### Anthropic

Source: [Claude Code, Legal and compliance](https://code.claude.com/docs/en/legal-and-compliance). The page carries no date of its own.

**Forbidden:**
> "Anthropic does not permit third-party developers to offer Claude.ai login into their own applications, or to route requests through Free, Pro, Max, or Ultra plan credentials on behalf of their users. Moreover, developers may not collect, store, or intermediate Claude.ai credentials or session tokens — sign-in to a Claude account must complete through Anthropic's own flow."

**Allowed:**
> "Nor does it prevent an end user from signing in to the unmodified Claude Code binary with their own Claude subscription, including where a platform hosts Claude Code…"

**Conditions for putting Claude Code inside a product** (same page, "Can customers offer Claude Code in their products?"):
> "preinstalling or running Claude Code in your products or services … requires agreeing to our Commercial Terms of Service and complying with the conditions below: **The Claude Code binary must not be modified** … Customers may not pay for, resell, or intermediate Claude usage on their end users' behalf. Each end user must authenticate with their own Anthropic API key, Claude subscription plan credentials, or 3P inference provider credential."

**Naming:** "you can't use the Claude Code or Anthropic names or logos as part of your own product, feature, or company name … or in a way that suggests Anthropic built, endorses, or is partnered with your product."

**The sentence that creates risk** is on the [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview):
> "Unless previously approved, Anthropic does not allow third party developers to offer claude.ai login or rate limits for their products, including agents built on the Claude Agent SDK."

The legal page also says developers "including those using the Agent SDK, should use API key authentication", and "Advertised usage limits for Pro, Max, and Ultra plans assume ordinary, individual usage of Claude Code and the Agent SDK."

**Billing state** ([support article](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan)):
- **Oct 7, 2026:** Max, Ultra and Team plans got monthly API credits that cover the Agent SDK and `claude -p` *when you use an API key from a linked Console org*. "If you're signed in with your Claude plan, the Agent SDK and `claude -p` still draw from your subscription limits."
- **Jun 15, 2026:** planned Agent SDK usage changes "have been paused"; "Claude Agent SDK, `claude -p`, and third-party app usage still count against your subscription limits."
- History: a May 13, 2026 [VentureBeat](https://venturebeat.com/ai/anthropic-reinstates-openclaw-and-third-party-agent-usage-on-claude-subscriptions-with-a-catch/) piece described a separate fixed credit for "programmatic" use (`claude -p`, Conductor, Zed). That plan was later paused per the support page. The rules moved at least five times in 2026, so re-check before each release.

**Enforcement example:** [The Register, Feb 20 2026](https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access). OpenCode removed Claude Pro/Max login after "anthropic legal requests". Its own docs now say "There are plugins that allow you to use your Claude Pro/Max models with OpenCode. Anthropic explicitly prohibits this. Previous versions of OpenCode came bundled with these plugins but that is no longer the case as of 1.3.0" ([providers.mdx](https://github.com/sst/opencode/blob/dev/services/site/src/docs/v1/content/providers.mdx)). The same docs say ChatGPT Plus/Pro login works in OpenCode, so OpenAI's stance is different (below).

**How I read it for Clipkit.**
- Fine: spawn the user's own installed `claude` binary, unmodified, logged in by the user through `claude auth login`. We pass prompts and tool servers, never tokens.
- Not fine: read `~/.claude/.credentials.json` or the Keychain item, use `CLAUDE_CODE_OAUTH_TOKEN` minted for our use, put our own "Sign in with Claude" screen in the app, or run the Claude path on a server for users.
- Grey: the Agent SDK "rate limits" sentence. The Agent SDK is a library that runs the same `claude` binary, so the practical behaviour is the same, but the written warning names the SDK. Using the CLI directly sits under the "Can customers offer Claude Code in their products?" paragraph, which explicitly allows subscription credentials. **Action: email Anthropic and ask for written confirmation of this exact setup before launch** ("Unless previously approved" means approval exists as a concept). Also decide whether Clipkit the company accepts the Commercial Terms, since that paragraph says running Claude Code in a product requires it.
- Do not bundle the `claude` binary in the DMG. The user installs it (we detect it and offer the official installer). Bundling pulls us into the Commercial Terms conditions for no gain.
- The Claude adapter releases from the ACP project do bundle a `claude` binary next to the adapter ([README](https://github.com/agentclientprotocol/claude-agent-acp)). That is their choice; it does not change our position.

### OpenAI

- [Codex authentication](https://learn.chatgpt.com/docs/auth) (no date): "Codex supports two ways for a person to sign in … Sign in with ChatGPT for subscription access … Sign in with an API key for usage-based access." Credentials are cached in `~/.codex/auth.json` or the OS credential store; "Treat `~/.codex/auth.json` like a password". It recommends API keys for CI and says nothing for or against a third-party GUI that launches the user's own Codex.
- [Codex App Server blog, Feb 4 2026](https://openai.com/index/unlocking-the-codex-harness/): app-server is "a client-friendly, bidirectional JSON-RPC API" and "will be the first-class integration method we maintain moving forward"; JetBrains and Xcode use it. It lists "'Sign in with ChatGPT,' including credential state" as something the harness handles for integrating clients.
- OpenAI has an official program for apps that use a user's plan directly: [ChatGPT plan usage for open-source and locally hosted apps](https://developers.openai.com/siwc/token-sharing-open-source) ("available to open-source projects, personal projects that run locally, and selected private apps"; "If you're building a paid or remotely hosted app, join the waitlist to request access before offering it to users"). The app registers dynamically, gets a token with the `chatgpt.tokens.use.direct` scope, and passes it to its own `codex app-server` child as `ACCESS_TOKEN` ([guide](https://developers.openai.com/siwc/token-sharing-open-source/codex-app-server)). No pages carry a date.
- **How I read it:** spawning the user's own logged-in `codex app-server` and letting Codex handle login (`account/login/start`) is the lowest-risk path and looks like what Zed, JetBrains and T3 Code do. The "ChatGPT plan usage" program is the sanctioned route if we ever want to hold tokens ourselves, but a closed-source commercial app is outside its stated scope (it points paid apps to a waitlist). Do not copy Goose's approach (see below).
- Codex is Apache-2.0, so unlike Claude Code we **may bundle the Codex binary** (with NOTICE). The user still logs in themselves.

---

## 4. The two protocols we would speak

### 4.1 Claude: `claude -p` with stream-json both ways

Public, documented flags ([CLI reference](https://code.claude.com/docs/en/cli-reference), [headless](https://code.claude.com/docs/en/headless)): `--input-format stream-json`, `--output-format stream-json`, `--verbose`, `--include-partial-messages`, `--replay-user-messages`, `--session-id <uuid>`, `--resume <id>`, `--fork-session`, `--mcp-config`, `--strict-mcp-config`, `--tools ""`, `--allowedTools`, `--permission-prompts none`, `--effort`, `--model`, `--append-system-prompt`, `--max-turns`, `--max-budget-usd`, `--no-session-persistence`.

Events out (one JSON per line): `system/init` (session_id, model, tools, `mcp_servers` with status, `apiKeySource`, `capabilities`), `stream_event` (token deltas with `--include-partial-messages`), `assistant` / `user` (tool_use and tool_result blocks), `rate_limit_event`, `system/api_retry` (error kinds include `authentication_failed`, `billing_error`, `rate_limit`, `overloaded`), and `result` (subtype, `session_id`, `total_cost_usd`, `modelUsage`, `permission_denials`). I saw `init`, `rate_limit_event` and `result` per turn live; init repeats every turn.

Control channel on the same pipes (not formally documented, but it is what the SDK speaks and three open-source apps implement it): we send `{"type":"control_request","request_id":"..","request":{"subtype":"initialize"|"interrupt"|"set_model"|"set_permission_mode"}}`; Claude sends `control_request` with subtype `can_use_tool` (answer `{behavior:"allow",updatedInput,toolUseID}` or `{behavior:"deny",message}`), `hook_callback`, and `mcp_message` (for in-process `type:"sdk"` MCP servers); we answer with `control_response`. Rust reference code: [vibe-kanban protocol.rs](https://github.com/BloopAI/vibe-kanban/blob/main/crates/executors/src/executors/claude/protocol.rs) and [Goose claude_code.rs](https://github.com/block/goose/blob/main/crates/goose/src/providers/claude_code.rs), both Apache-2.0. `--resume-session-at <uuid>` (rewind to a message) exists but is hidden from `--help`, so treat it as unstable.

The `initialize` control response is how T3 learns the account (`email`, `subscriptionType`, `tokenSource`, `apiKeySource`), the model list and slash commands ([ClaudeProvider.ts](https://github.com/pingdotgg/t3code/blob/main/apps/server/src/provider/ClaudeProvider.ts)). A separate (marked experimental) usage request returns five-hour and weekly utilisation percentages, used by T3 and by [emdash usage.ts](https://github.com/generalaction/emdash/blob/main/packages/plugins/src/agents/impl/claude/usage.ts). I have not captured the exact wire subtype for that; verify with a protocol capture.

### 4.2 Codex: `codex app-server`

JSON-RPC 2.0 without the `jsonrpc` field, newline-delimited over stdio ([docs](https://learn.chatgpt.com/docs/app-server); schema is generated per version with `codex app-server generate-json-schema`; WebSocket mode is "experimental and unsupported"). One process serves many threads. Source: [protocol crate](https://github.com/openai/codex/tree/main/codex-rs/app-server-protocol/src/protocol/v2). A Rust client can depend on the Apache-2.0 `codex-app-server-protocol` crate as vibe-kanban does (pinned git tag), so we get typed messages for free.

- Handshake: `initialize {clientInfo:{name,title,version}}` then `initialized`. Needed for experimental fields: `capabilities.experimentalApi`.
- Login: `account/read` returns `{account: {type:"chatgpt", email, planType} | {type:"apiKey"} | null, requiresOpenaiAuth}`; `account/login/start` begins the ChatGPT browser flow; `account/login/completed` and `account/updated` notify.
- Models: `model/list` returns `id, displayName, supportedReasoningEfforts[], defaultReasoningEffort, serviceTiers, isDefault`. Effort values: none, minimal, low, medium, high, xhigh, max, ultra.
- Conversation: `thread/start {cwd, model, config:{...overrides, e.g. mcp_servers.clipkit}, approvalPolicy, sandbox, baseInstructions, developerInstructions, dynamicTools (experimental)}`; `turn/start {threadId, input:[...], model, effort, approvalPolicy, outputSchema, additionalContext (experimental)}`; `turn/steer`; `turn/interrupt {threadId, turnId}`; `thread/resume {threadId}`; `thread/fork`; `thread/revert {threadId, beforeTurnId}` (rewrites saved conversation only; the source comment says it "does not revert local file changes"); `thread/list`, `thread/read`, `thread/turns/list`, `thread/compact/start`.
- Notifications: `turn/started`, `item/started`, `item/agentMessage/delta`, `item/mcpToolCall/progress`, `item/completed`, `thread/tokenUsage/updated` (`total`, `last`, `modelContextWindow`), `account/rateLimits/updated` (`primary`/`secondary` windows with `usedPercent`, `windowDurationMins`, `resetsAt`, plus `planType`, `credits`, `rateLimitReachedType`), `turn/completed` (status completed, failed or interrupted; errors carry `codexErrorInfo` such as `usageLimitExceeded`, `rateLimitExceeded`, `contextWindowExceeded`).
- Server-to-client requests (we must answer): `item/commandExecution/requestApproval`, `item/fileChange/requestApproval`, `item/permissions/requestApproval`, `item/tool/requestUserInput`, `mcpServer/elicitation/request`, and `item/tool/call` for client-provided dynamic tools.
- Gotcha: `codex mcp-server` does **not** exist in current `main` (the `mcp` subcommand now only manages external servers), so app-server is the only rich surface besides `codex exec --json`.
- Restricting built-ins: Codex has no `--tools ""`. Config exposes `features.shell_tool` (boolean) and `web_search`; use `sandbox: read-only`, `approvalPolicy: never`, and an empty per-chat `cwd` as belt and braces. Unverified in practice; prototype.

---

## 5. Apps studied

All claims below were checked in source unless marked. "Last commit" is the clone date's `main`.

### 5.1 T3 Code (MIT, active 2026-11-23)
[pingdotgg/t3code](https://github.com/pingdotgg/t3code)
- **Claude:** the Agent SDK `query()` with `pathToClaudeCodeExecutable` pointing at the user's own `claude`, streaming input via an async iterable fed from a queue, so **one long-lived process per thread** ([ClaudeAdapterV2.ts](https://github.com/pingdotgg/t3code/blob/main/apps/server/src/orchestration-v2/Adapters/ClaudeAdapterV2.ts), `promptQueue`, `includePartialMessages: true`, `sessionId`/`resume`, `canUseTool`, `setModel`, `applyFlagSettings`, `interrupt`). It notes SDK boot "takes about a minute on a host" in bad cases, so it bounds it.
- **Codex:** one shared `codex app-server` per provider instance serving every thread; `thread/start`, `thread/resume`, `turn/start`, `turn/interrupt`, `thread/revert`, approvals via `item/*/requestApproval` ([CodexAdapterV2.ts](https://github.com/pingdotgg/t3code/blob/main/apps/server/src/orchestration-v2/Adapters/CodexAdapterV2.ts)). Hung app-server gets a deadline and is replaced on the next turn.
- **Resume:** stores the provider's native thread id; Claude `resume` vs `sessionId`; handles "No conversation found with session ID" by telling the user the next message starts a new Claude session with the thread's history; detects missed messages when someone ran `claude --resume` in a terminal; Codex handles archived and closing threads. Idle compaction and a "Compact" chip when the prompt cache (about an hour on a subscription) has expired ([providers-claude.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/providers-claude.md)).
- **Streaming/steering:** typed event union; text-delta coalescer ([ProviderTextDeltaCoalescer.ts](https://github.com/pingdotgg/t3code/blob/main/apps/server/src/orchestration-v2/Adapters/ProviderTextDeltaCoalescer.ts)); steer messages wait for the current tool calls then join the same turn.
- **Tools:** HTTP MCP server with bearer header for both providers (Claude `mcpServers: {"t3-code": {type:"http", url, headers}}` + `allowedTools`; Codex `thread/start.config.mcp_servers.t3-code = {url, http_headers}`).
- **Permissions:** native to each provider (Supervised / Auto-accept edits / Auto / Full access); `canUseTool` installed in every mode.
- **Models/usage/auth:** capability probe reads `init.account`, `init.models`, `usage` and decides `authenticated` from `tokenSource`; reads `rate_limit_event` (blocked when `status === "rejected"` and no overage), `authentication_failed` → "signed out" message; Codex `account/read`, `account/rateLimits/read` + `updated`. Usage page reads Claude/Codex session files and prices them as "API-equivalent ... not your subscription bill" ([usage.md](https://github.com/pingdotgg/t3code/blob/main/docs/user/usage.md)); notes Claude deletes its own transcripts after 30 days.
- **Reuse:** MIT, but TypeScript/Effect. Reuse the ideas; the code is too large (the two adapters are about 25,000 lines) to port.

### 5.2 Zed and the Agent Client Protocol
[Zed external agents](https://zed.dev/docs/ai/external-agents), [ACP repo](https://github.com/agentclientprotocol/agent-client-protocol) (Apache-2.0), [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp) v0.110 (Apache-2.0, formerly `zed-industries/claude-code-acp`), [codex-acp](https://github.com/agentclientprotocol/codex-acp) (Apache-2.0; the older `zed-industries/codex-acp` says "Development has moved" to this one), [Rust SDK](https://github.com/agentclientprotocol/rust-sdk) (`agent-client-protocol` crate, Apache-2.0).
- **Wire:** JSON-RPC over stdio. v1 is stable; v2 is "Preview". Methods: `initialize`, `session/new`, `session/load` (replays history), `session/resume` (no replay), `session/prompt`, `session/cancel`, `session/list`, session config options (model, effort, mode), `session/request_permission` (allow_once, allow_always, reject_once, reject_always), `usage_update` (context window and cumulative cost), MCP servers passed in `session/new` (stdio, HTTP, or MCP-over-ACP) ([docs](https://github.com/agentclientprotocol/agent-client-protocol/tree/main/docs/protocol/v1)).
- **Claude adapter:** wraps the Agent SDK; the SDK runs a `claude` binary: the release archive ships its own, or `CLAUDE_CODE_EXECUTABLE` points to the user's. Sessions are Claude's own `~/.claude/projects/.../<id>.jsonl`. Login is delegated to `claude auth login --claudeai` ([auth-methods.ts](https://github.com/agentclientprotocol/claude-agent-acp/blob/main/src/auth-methods.ts)). Usage as `_meta.quota` and `usage_update`.
- **Codex adapter:** starts `codex app-server` and translates; ChatGPT login via Codex's flow; `CODEX_PATH` to use the user's binary; npm package bundles `@openai/codex`; standalone binaries via `npm run bundle:all`.
- **Zed's own words:** "Claude Agent owns its own authentication and billing"; "Codex owns its own authentication and billing"; "Billing, legal terms, retention, and data handling are between you and the agent provider." Imported threads "restore it and continue where you left off."
- **Cost for us:** two extra Node/Bun processes per chat, about 20,000 lines of adapter code we do not control, coding-oriented behaviours (diffs, terminals) we do not need, and the SDK-in-the-chain legal question. **Benefit:** one protocol and model/effort/usage/resume come standardised. Emdash and Goose both use these adapters.

### 5.3 Emdash (Apache-2.0, active 2026-11-23)
[generalaction/emdash](https://github.com/generalaction/emdash). Electron. Runs Claude and Codex through the two ACP adapters bundled as assets ([adapter.ts](https://github.com/generalaction/emdash/blob/main/packages/plugins/src/agents/impl/claude/adapter.ts) points at `@agentclientprotocol/claude-agent-acp`; same for codex-acp). Connects with `@agentclientprotocol/sdk` `ClientSideConnection` over the child's stdio. Usage meters via the Agent SDK `usage` call (five_hour, seven_day, per-model weekly). Strongest evidence that "ACP for both" works in production.

### 5.4 Goose (Apache-2.0, Rust, active 2026-11-24)
[block/goose](https://github.com/block/goose)
- **Claude:** two providers. `claude-code` in [claude_code.rs](https://github.com/block/goose/blob/main/crates/goose/src/providers/claude_code.rs) spawns `claude --input-format stream-json --output-format stream-json --verbose --include-partial-messages --mcp-config <tempfile> --strict-mcp-config --system-prompt-file ... --model ... --permission-prompt-tool stdio` (or `--dangerously-skip-permissions` in auto mode) and keeps it in a `OnceCell` (**one long-lived process**); sends only the last user message because "The CLI maintains conversation context internally per session_id"; answers `can_use_tool` via the control protocol; `set_model` control request. Also `claude-acp` through the ACP adapter.
- **Codex:** `codex` CLI provider and `codex-acp`. **And** [chatgpt_codex.rs](https://github.com/block/goose/blob/main/crates/goose/src/providers/chatgpt_codex.rs) runs its own OAuth against `auth.openai.com` with Codex's public client id and calls `chatgpt.com/backend-api/codex` directly. That is token handling; **do not copy**.
- Best Rust code to read for the Claude protocol.

### 5.5 Vibe Kanban (Apache-2.0, Rust; "is sunsetting", last commit 2026-11-15)
[BloopAI/vibe-kanban](https://github.com/BloopAI/vibe-kanban), README: "Vibe Kanban is sunsetting."
- **Claude** ([claude.rs](https://github.com/BloopAI/vibe-kanban/blob/main/crates/executors/src/executors/claude.rs)): `npx -y @anthropic-ai/claude-code@2.1.119` (needs Node; downloads) with `--permission-prompt-tool=stdio --permission-mode=... --verbose --output-format=stream-json --input-format=stream-json --include-partial-messages --replay-user-messages`, `--effort`, `--model`, `--resume <id>` and `--resume-session-at`. **One process per run**: the reader loop ends on the `result` message, the next prompt re-spawns with `--resume`. Graceful stop sends the `interrupt` control request. `can_use_tool` is bridged to a UI approval service.
- **Codex:** `npx -y @openai/codex@0.132.0 app-server`; a typed Rust JSON-RPC client using the `codex-app-server-protocol` crate ([client.rs](https://github.com/BloopAI/vibe-kanban/blob/main/crates/executors/src/executors/codex/client.rs)): `initialize`, `thread/start`, `thread/fork`, `turn/start`, `account/read`, `account/rateLimits/read`, `thread/compact/start`; token usage surfaced from `thread/tokenUsage/updated`.
- Also an ACP harness for other agents.

### 5.6 CodexMonitor (MIT, Tauri + Rust + React; last commit 2026-03-26, so quiet)
[Dimillian/CodexMonitor](https://github.com/Dimillian/CodexMonitor). **Closest stack match to Clipkit.**
- Spawns **one `codex app-server` per workspace, long-lived** ([app_server.rs](https://github.com/Dimillian/CodexMonitor/blob/main/src-tauri/src/backend/app_server.rs): `initialize` then `initialized`), resumes threads with `thread/resume`, sends `turn/start`, `turn/steer`, `turn/interrupt`, `model/list`, `account/read`, `account/rateLimits/read` ([codex_core.rs](https://github.com/Dimillian/CodexMonitor/blob/main/src-tauri/src/shared/codex_core.rs)).
- Streams to React with `app.emit("app-server-event", event)` ([event_sink.rs](https://github.com/Dimillian/CodexMonitor/blob/main/src-tauri/src/event_sink.rs)); approvals answered through `respond_to_server_request_core`; "Queue vs Steer" follow-up setting; model picker, effort, access mode, context ring, and a sidebar meter for account rate limits.

### 5.7 Sculptor (Imbue, MIT, active 2026-11-23)
[imbue-ai/sculptor](https://github.com/imbue-ai/sculptor). Python backend, Electron, runs agents in containers.
- Claude: raw CLI `claude --dangerously-skip-permissions --permission-prompt-tool stdio --output-format=stream-json --verbose --input-format stream-json --include-hook-events --include-partial-messages --resume <id> --model --effort ...` ([process_manager_utils.py](https://github.com/imbue-ai/sculptor/blob/main/sculptor/sculptor/agents/default/claude_code_sdk/process_manager_utils.py)). **One process per message** (re-spawn with `--resume`), prompt written to stdin as JSON.
- **In-process MCP:** `--mcp-config '{"mcpServers":{"sculptor":{"type":"sdk","name":"sculptor"}}}'`. Claude then sends `control_request` subtype `mcp_message` for every `tools/call`; Sculptor answers with `{"mcp_response":{jsonrpc,id,result}}` ([mcp_server.py](https://github.com/imbue-ai/sculptor/blob/main/sculptor/sculptor/agents/default/claude_code_sdk/mcp_server.py)). No extra process or port.
- **Session safety:** it validates a session id against the on-disk transcript before resuming, and rolls back to "the last valid session id" with a warning if the newest one is invalid. Good pattern for us.
- Sends an `initialize` control request registering a `PreCompact` hook so the UI can show "Compacting...".

### 5.8 Claude Code UI / CloudCLI (AGPL-3.0, active 2026-11-19)
[siteboon/claudecodeui](https://github.com/siteboon/claudecodeui). Node server + web UI.
- Claude via the Agent SDK with `pathToClaudeCodeExecutable`, `resume`, `resumeSessionAt` (edit-and-rewind), `canUseTool` bridged to a `permission_request` message and pending-approval list, `settingSources`, abort and interrupt ([claude-runtime.provider.ts](https://github.com/siteboon/claudecodeui/blob/main/server/modules/providers/list/claude/claude-runtime.provider.ts)).
- Codex: JSON-RPC client for `codex app-server` that **spawns a fresh process per operation** because "the handshake costs a fraction of a second" ([codex-app-server.client.ts](https://github.com/siteboon/claudecodeui/blob/main/server/modules/providers/list/codex/codex-app-server.client.ts)); chat turns appear to use the Codex SDK exec path (not fully traced), with `approvalPolicy`/`sandboxMode` mapped from a permission mode.
- **Auth:** [claude-auth.provider.ts](https://github.com/siteboon/claudecodeui/blob/main/server/modules/providers/list/claude/claude-auth.provider.ts) reads `~/.claude/.credentials.json` itself to show an email. That is credential reading; we would use `claude auth status` instead.
- AGPL: cannot reuse code in a closed app.

### 5.9 opcode (AGPL-3.0, Tauri + Rust, last commit 2026-11-06)
[winfunc/opcode](https://github.com/winfunc/opcode), formerly Claudia. Same stack as Clipkit.
- Spawns `claude -p <prompt> --model <m> --output-format stream-json --verbose --dangerously-skip-permissions` per message, with `-c` or `--resume <id>` for follow-ups ([claude.rs](https://github.com/winfunc/opcode/blob/main/src-tauri/src/commands/claude.rs)). **One process per message**; each stdout line is emitted to React as a Tauri event `claude-output:{session_id}`, plus `claude-complete`, `claude-error`, `claude-cancelled`. Cancel kills the process via a registry. No permission bridging (skips permissions). History is read back from `~/.claude/projects/*.jsonl`.
- Binary discovery ([claude_binary.rs](https://github.com/winfunc/opcode/blob/main/src-tauri/src/claude_binary.rs)) checks a stored path, then common install locations. Needed because a GUI app does not inherit the shell PATH.
- AGPL: learn only.

### 5.10 Crystal (MIT; deprecated Feb 2026, now Nimbalyst)
[stravu/crystal](https://github.com/stravu/crystal). README: "Crystal … has been deprecated and replaced by Nimbalyst." Older code in `main/src/services/panels/claude/claudeCodeManager.ts.backup` shows `claude --verbose --output-format stream-json --resume <session_id> --mcp-config <file> --permission-prompt-tool mcp__crystal-permissions__approve_permission --allowedTools mcp__crystal-permissions__approve_permission`, i.e. the **MCP-tool permission bridge** (our approvals could use this instead of the stdio control protocol). It refuses to resume without a stored Claude `session_id` and emits an error instead of guessing.

### 5.11 Happy (MIT, active 2026-11-22)
[slopus/happy](https://github.com/slopus/happy). CLI wrapper plus phone/web app with end-to-end encryption through a relay. Uses the official Agent SDK `query()` ([sdk/query.ts](https://github.com/slopus/happy/blob/main/packages/happy-cli/src/claude/sdk/query.ts)) with local (TUI) and remote (SDK) modes. README: "Reuse your subscriptions. Sign in with the Claude, Codex, and Grok subscriptions you already pay for." It is a remote-control product, not an embedded chat; relevant only for the relay idea.

### 5.12 OpenCode (MIT, active 2026-11-23)
[sst/opencode](https://github.com/sst/opencode). Own agent loop; `opencode serve` is a headless HTTP/OpenAPI server with a JS SDK, and `opencode acp` exists ([server.mdx](https://github.com/sst/opencode/blob/dev/services/site/src/docs/v1/content/server.mdx)). Claude Pro/Max login was removed in 1.3.0 after Anthropic legal requests (quoted above). ChatGPT Plus/Pro login is supported by its own OAuth. Useful as a warning and as a server-mode example, not as a harness for our agent.

### 5.13 Omnara, Conductor, JetBrains, Anthropic's own surfaces
- **Omnara** ([omnara-ai/omnara](https://github.com/omnara-ai/omnara), Apache-2.0) has pivoted to a self-hostable "managed agent platform" on API models. Not a subscription wrapper any more. Skipped.
- **Conductor** (Mac app, closed source). Its [docs](https://www.conductor.build/docs/) say it runs "Claude Code, Codex, Cursor, and OpenCode" in isolated workspaces; launch listings say it reuses your existing Claude Code login. I could not verify the mechanism (CLI vs SDK) because the source is closed. Treat as unverified.
- **JetBrains** AI Assistant offers Claude Agent and Codex through ACP and its own subscription; the 2026.1 docs allow provider-account OAuth for Codex, while I found no clear statement that a personal Claude Pro/Max login works in the Claude Agent chat ([docs](https://www.jetbrains.com/help/ai-assistant/activate-agents.html)). Partially verified.
- **Claude Agent SDK** ([TypeScript repo](https://github.com/anthropics/claude-agent-sdk-typescript)): the repo holds only README and changelog; licence is "© Anthropic PBC. All rights reserved. Use is subject to Anthropic's Commercial Terms". It needs Node. `canUseTool`, `createSdkMcpServer` (the `type:"sdk"` servers above), sessions (`resume`, fork, `~/.claude/projects/<encoded-cwd>/*.jsonl`), `listSessions()`. Not open source, so there is nothing to reuse.
- **Codex SDK** ([openai/codex sdk/typescript](https://github.com/openai/codex/tree/main/sdk/typescript)) wraps `codex exec --experimental-json` per turn; OpenAI's docs say to use app-server for rich clients and the SDK for CI.

---

## 6. Comparison

### 6.1 How each talks to the subscription

| App | Licence | State | Claude path | Codex path | Spawns user's own binary? |
|---|---|---|---|---|---|
| T3 Code | MIT | active | Agent SDK + user's `claude` | `codex app-server` | yes (binary path setting) |
| Zed / ACP adapters | Apache-2.0 | active | claude-agent-acp (SDK) | codex-acp (app-server) | adapter ships its own; env var overrides |
| Emdash | Apache-2.0 | active | claude-agent-acp | codex-acp | via adapters |
| Goose | Apache-2.0 | active | raw stream-json (Rust) and ACP | CLI, ACP, **own OAuth (avoid)** | yes |
| Vibe Kanban | Apache-2.0 | sunsetting | raw stream-json (Rust, via `npx`) | `app-server` (Rust, via `npx`) | no, downloads via npx |
| CodexMonitor | MIT | quiet since Mar 2026 | n/a | `app-server` (Rust, Tauri) | yes |
| Sculptor | MIT | active | raw stream-json | not examined | yes |
| Claude Code UI | AGPL-3.0 | active | Agent SDK | `app-server`, Codex SDK | yes (reads credentials file) |
| opcode | AGPL-3.0 | active | raw `claude -p` stream-json | none | yes |
| Crystal | MIT | deprecated | raw stream-json + MCP permission tool | none | yes |
| Happy | MIT | active | Agent SDK | listed in README, not examined | yes |
| OpenCode | MIT | active | removed (legal) | own OAuth | n/a |
| Conductor | closed | active | unverified | unverified | claims existing login |

### 6.2 Long-lived sessions and resume (the founder's requirement)

| App | Process lifetime | Resume mechanism | Notes |
|---|---|---|---|
| T3 Code | one per thread (Claude), one shared app-server (Codex) | stores native id; `resume` / `thread/resume` | handles missing session, archived threads, terminal-appended messages, cache expiry compaction |
| CodexMonitor | one app-server per workspace, long-lived | `thread/resume` | queue vs steer while running |
| Goose | one Claude process, long-lived | session_id in each stdin message | sends only the last user message |
| Vibe Kanban | per run (ends on `result`) | `--resume <id>` (+ `--resume-session-at`), Codex `thread/fork` | |
| Sculptor | per message | `--resume <id>`, validated against on-disk transcript, rolls back to last valid id | |
| opcode | per message | `--resume <id>` or `-c` | reads jsonl for history |
| Claude Code UI | SDK query per run; Codex process per operation | `resume`, `resumeSessionAt` | edit earlier prompt and replay |
| Crystal | per message | `--resume`, refuses if id missing | |
| ACP adapters | adapter process per client connection | `session/load` (replay) or `session/resume` | session = Claude jsonl / Codex thread |

**Take-away:** the two apps with the smoothest chat feel (T3, CodexMonitor) keep processes alive; the per-message apps pay about 2 s every send (measured) and cannot stream a "steer" into a running turn.

### 6.3 Everything else, in one grid

| App | Streaming | Permissions | Custom tools | Model/effort | Usage shown | Login/limit handling |
|---|---|---|---|---|---|---|
| T3 Code | typed events, coalesced deltas | native modes, `canUseTool` | HTTP MCP both providers | from `init.models`, `model/list` | tokens, API-equivalent cost, rate limits | `tokenSource` probe, `authentication_failed`, `rejected` limit |
| CodexMonitor | `app-server-event` | `requestApproval` replies | n/a | model, effort, access mode | context ring, account meter | `account/read` |
| Vibe Kanban | normalised log entries | `can_use_tool` to approval UI | MCP config | `--model`, `--effort` | token usage entry | basic |
| Sculptor | stream-json to UI | auto-approve + `ask_user_question` MCP | in-process `type:"sdk"` MCP | `--model`, `--effort`, fast mode | per turn | warning events |
| Goose | stream-json parsed | control protocol, modes | temp `--mcp-config` + strict | `set_model` | usage tokens | provider errors |
| ACP | `session/update` | `request_permission` | per-session MCP list | config options | `usage_update`, `_meta.quota` | auth methods, status query |

---

## 7. Recommended architecture for Clipkit

### 7.1 One abstraction: `AgentSession` in Rust

```
trait AgentBackend {
  async fn probe() -> Probe;                  // installed? version? logged in? plan? models? efforts? limits
  async fn open(cfg: SessionConfig) -> Box<dyn AgentSession>;   // new or resume (provider_session_id optional)
}
trait AgentSession {
  fn send(&self, msg: UserTurn);              // msg includes the state-digest block; queues if a turn is running
  fn steer(&self, msg: UserTurn);             // only if capabilities.steer
  fn interrupt(&self);
  fn set_model(&self, m: &str); fn set_effort(&self, e: &str);
  fn answer_approval(&self, id: &str, allow: bool);
  fn events(&self) -> Stream<AgentEvent>;
  fn close(&self);
}
enum AgentEvent {
  Ready { provider_session_id, model, account },
  TextDelta { turn_id, text }, ToolStarted { id, name, input }, ToolFinished { id, ok, summary },
  Approval { id, what }, Usage { turn_tokens, context_pct, est_cost }, Limits { windows },
  TurnDone { turn_id, status }, Error { kind, message, resets_at }, ProcessExited,
}
```
`Error.kind` is our own enum: `NotInstalled, TooOld, NotLoggedIn, UsageLimit, ContextFull, Overloaded, ProtocolDrift, Crashed`. Capability flags (steer, rewind, reports_cost, reports_limits) are declared honestly per backend, as T3 does.

Backends for v1: `ClaudeCli`, `CodexAppServer`. Later, if useful: `Acp` (any agent in the ACP registry, using the Rust SDK) and `ApiKeyLoop` (the fallback from the first study). Because the trait is shaped like ACP's `session/prompt`, `session/cancel`, `request_permission`, config options and `usage_update`, adding ACP is a small job.

**Why not ACP first:** it would give us one protocol and standard model/usage/resume, but (a) the Claude adapter is built on the Agent SDK, the specific thing Anthropic's warning names, (b) we would ship or require a Node/Bun runtime plus two adapters, (c) adapters add a hop and about 20,000 lines we cannot fix, (d) their tool-call model is built around file diffs and terminals. **When I would flip:** if the undocumented Claude control protocol breaks more than twice in a quarter, move the Claude backend to `claude-agent-acp` with `CLAUDE_CODE_EXECUTABLE` pointing at the user's binary.

### 7.2 Exact launch commands

**Claude** (one per open chat; cwd is a dedicated empty folder per chat, e.g. `~/Library/Application Support/Clipkit/agent-cwd/<chat_id>`, so Claude never reads a user project's `CLAUDE.md` and session files stay under one stable `~/.claude/projects/<encoded-cwd>/`):

```
claude -p \
  --input-format stream-json --output-format stream-json --verbose --include-partial-messages \
  --session-id <uuid we generate>            # first launch;  --resume <uuid>  on later launches
  --model <alias> --effort <level> \
  --tools "" \
  --mcp-config '{"mcpServers":{"clipkit":{"type":"http","url":"http://127.0.0.1:<port>/mcp","headers":{"Authorization":"Bearer <token>"},"alwaysLoad":true}}}' \
  --strict-mcp-config \
  --allowedTools "mcp__clipkit__*" \
  --permission-prompts none \
  --disable-slash-commands \
  --append-system-prompt-file <our <2 KB prompt> \
  --settings '{"cleanupPeriodDays": 365}'     # verify key name; stops 30-day transcript deletion
```
Environment: inherit the user's, but **remove `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_USE_BEDROCK/VERTEX/FOUNDRY`** unless the user chose API mode. Claude Code's documented precedence puts those above the subscription login ([authentication](https://code.claude.com/docs/en/authentication)), so a stray key silently moves billing to the API. Confirm `apiKeySource: "none"` in `system/init`. Do **not** use `--bare` (never reads OAuth credentials). `alwaysLoad: true` keeps our few tools out of tool-search deferral, which saves a round trip; verify the config key against `/mcp` output.

Startup handshake: send `control_request initialize` (optional), read `system/init`, check `mcp_servers[clipkit].status == "connected"` and `mcp_server_errors`, then send the first user message.

**Codex** (one `app-server` process for the whole app, one thread per chat):

```
codex app-server                                  # stdio JSONL
→ initialize {clientInfo:{name:"clipkit",title:"Clipkit",version}, capabilities:{experimentalApi:true}}
→ initialized
→ account/read ; model/list ; account/rateLimits/read
→ thread/start {
    cwd: <per-chat empty dir>, model, approvalPolicy: "never", sandbox: "read-only",
    developerInstructions: <our prompt>, serviceName: "clipkit",
    config: { "mcp_servers.clipkit": {url, http_headers:{Authorization:"Bearer .."}},
              "features.shell_tool": false, "web_search": "disabled" } }
→ turn/start {threadId, input:[{type:"text",text:<digest + user message>}], effort}
```
Resume: `thread/resume {threadId}` (then re-send `config` overrides if resume discards them; T3 notes "resume discards its pinned request effort", so pass effort on every `turn/start`). Prefer the non-prompting MCP tool approval mode for our server; confirm the exact value in a prototype.

### 7.3 How our editing tools plug in

- **One MCP server inside the Tauri process**, built on `rmcp`, streamable HTTP on `127.0.0.1:<random port>`. Per-chat bearer token; reject any request without it or with a non-loopback `Origin`/`Host`. The tools call straight into the engine's in-memory clip document and the render queue, with no second process or IPC.
- Same endpoint for Claude (`--mcp-config`) and Codex (`thread/start.config`). This is T3's pattern for both providers.
- Alternatives considered: (a) Claude `type:"sdk"` in-process servers over the control channel (Sculptor): no port, but only Claude; (b) Codex `dynamicTools` + `item/tool/call`: experimental; (c) stdio subcommand `clipkit mcp --clip <id>` from the first study: keep it as the fallback when no app is running. The tool set itself stays as in the first study (about 12 tools, strict schemas), with two additions for chat: relative operations and a `history` tool (below).
- Built-in tools: Claude `--tools ""`; Codex shell and web search off, read-only sandbox, `approvalPolicy: never`, and still implement the three `requestApproval` handlers to answer "decline" as a safety net.

### 7.4 A real conversation, not one-shot commands (founder's requirement)

**Storage (ours, on disk, per clip and per video).** A `chats` table (SQLite, next to the project) with: `chat_id`, `scope` (clip_id or video_id), `provider`, `provider_session_id`, `model`, `effort`, `cwd`, `created_at`. A `turns` table: `turn_id`, `chat_id`, `user_text`, `assistant_text`, `tool_calls` (JSON), `doc_version_before`, `doc_version_after`, `preview_version_seen`, `render_job_ids`, `usage`. The UI renders from this store, never from the provider's files. One chat per clip plus one per video (the video chat can open clips and hand work to clip chats later; out of scope here).

**Resume after app restart.**
1. On chat open, run `probe()` (login, version), then `open(resume = provider_session_id)`. Claude: `--resume <uuid>` (we chose the uuid with `--session-id` at creation so we always know it). Codex: `thread/resume {threadId}`.
2. Cost: about 2 s to a ready Claude process (measured), then 0.7 s per turn. Keep the process alive while the chat panel is open and for about 10 minutes after; close idle ones. A prompt cache lasts about an hour on a subscription, so a resume after a long gap re-reads the history at full price; with our tiny prompts and short clips that is acceptable.
3. **Fallback when the provider session is gone** (Claude deletes transcripts after 30 days; "No conversation found with session ID"; Codex thread archived or deleted): start a fresh session and inject a compact summary built from *our* turn log plus the current state digest. This is the T3 behaviour. Sculptor's pre-resume validation (check the session id exists on disk before launching, else fall back to the last valid id) is worth copying.
4. Never auto-resend: if the process died mid-turn, mark the turn "interrupted" in the UI and let the user re-send.

**The agent always knows the current clip state.** Prepend a block to every user message and treat only the latest as true (Goose's per-turn context pattern, from the first study):
```
<clipkit_state>
version: 14 (preview rendered for v14: yes, 14:02:11)   last_seen_by_user: v13 at playhead 00:12.4
changed_since_last_message: [user manually moved caption box (v14)]
last_ops: [t12: captions.size 48→64 (+16), t12: hook_title.text "…"→"Wait for it"]
doc: <compact JSON of the current version>
</clipkit_state>
```
Codex can carry this in `turn/start.additionalContext` (experimental, keyed and replaced per key). Claude has no equivalent, so it travels in the message text, and the system prompt says "ignore older state blocks". The model can also call `get_clip_state` and `history`.

**"A bit more / less" works off the last change.** Two ingredients: (1) the `last_ops` ledger above, with before/after values and the step size, so the model sees "size 48→64, the user said 'bigger'" and can choose +8 or +16 for "a bit more"; (2) tools accept relative ops (`delta`, `scale`, `step`) as well as absolutes and return `{before, after, version}`. Clamping happens in the tool and is reported back, as the first study recommends.

**Undo/redo tied to chat turns.** Every chat turn that changed the document records `doc_version_before/after`. The UI shows "Undo this turn" on each assistant message and a global undo/redo; both are pure pointer moves on the document (instant, zero tokens, no model call). A typed "undo that" maps to the same `undo_turn` operation via the `undo` tool (or a local shortcut for exact phrases like "undo", "redo", "undo that"). A new edit after an undo discards the redo branch like a text editor. After any undo or redo the next message's state block says what happened ("user undid turn 12; now at v13"). We do not rewind the provider conversation: it is cheaper and the agent *should* remember what the user rejected. Rewind exists if wanted (Codex `thread/revert {beforeTurnId}`; Claude `--resume-session-at`, hidden and unstable), and T3 refuses a revert the provider cannot do.

**Background renders while chat stays responsive.** Edit tools return immediately with the new version and `preview: "queued"`; the render runs as an engine job. Tauri events carry progress to the preview pane. The agent turn ends as soon as edits are applied, so the chat is free. When the render finishes we post a UI-only "Preview ready (v15)" note and put it in the *next* state block; we never auto-prompt the model, so no tokens are spent unprompted. If the user sends another message mid-render, the edit lands on the document, the older render is cancelled (latest document hash wins), and the digest carries on. If the user sends while the agent is mid-turn, default to **queue** (and offer **steer** where supported: Claude via a second stdin user message, Codex `turn/steer`, as T3 and CodexMonitor do). `interrupt` is always available: Claude `control_request interrupt`, Codex `turn/interrupt`. If the agent needs to look, `render_preview(version)` returns a single frame and waits only for that frame.

### 7.5 Streaming to React via Tauri

- Rust: one task per session reads child stdout lines, maps provider events into `AgentEvent`, **coalesces text deltas** (about 30-50 ms, per T3's `ProviderTextDeltaCoalescer`), appends to the turn log, and sends to the UI.
- Transport: a Tauri v2 `Channel<AgentEvent>` per open chat gives ordered streaming; plain `app.emit("chat:event", {chat_id, seq, event})` is what opcode and CodexMonitor use and is enough if we number events with `seq`. Commands: `chat_open`, `chat_send`, `chat_steer`, `chat_interrupt`, `chat_set_model`, `chat_answer_approval`, `chat_undo_turn`, `agent_probe`.
- React: a store keyed by `chat_id`, rebuilt from the turn log after a reload, with a `seq` gap check that re-fetches missed events.
- Show tool calls as human chips ("Trimmed 0-3 s", "Captions: yellow"), not raw JSON, as the first study suggests.

### 7.6 Approvals

Auto-approve our own tools; deny everything else.
- Claude: `--tools ""` removes built-ins; `--allowedTools mcp__clipkit__*` pre-approves ours; `--permission-prompts none` auto-denies any other prompt (flag present in 2.1.330). No bridge to maintain.
- Codex: `approvalPolicy: "never"`, read-only sandbox, shell off, plus decline handlers.
- Gate export and money-spending actions in **our own tool** (`needs_confirmation`), identical on both providers, as in the first study.
- If we later want real provider-native prompts (for user-added MCP servers), the two existing patterns are Claude `can_use_tool` over the stdio control channel (Rust code in Goose and vibe-kanban) and Crystal's `--permission-prompt-tool mcp__...` MCP tool; Codex uses `item/*/requestApproval`.

### 7.7 Model and effort picker

- Claude: models from the `initialize` control response (`models`), falling back to the documented aliases (`sonnet`, `opus`, `haiku`, `fable`). Effort `low|medium|high|xhigh|max` via `--effort`, availability per model. Changing model mid-chat: `set_model` control request (used by Goose); changing effort: restart the process with `--resume` (about 2 s) unless a capture shows a control request or `/effort` works in stream-json mode (docs say `/model` and `/effort` accept arguments in `-p`; unverified for stdin).
- Codex: `model/list` gives models and `supportedReasoningEfforts`; send `model` and `effort` on each `turn/start`.
- Default: a Sonnet-class model at medium effort for editing (as the first study found SupoClip does), with a cheaper model for trivial commands.

### 7.8 Usage display

- Claude, per turn: `result.total_cost_usd` and `modelUsage` are client-side estimates (the headless docs: "can differ from your actual bill"), and I saw `total_cost_usd` grow across turns in one process (0.0015 then 0.0023), so treat it as cumulative per session and diff it. For subscription users show tokens and an "API-equivalent" label, not dollars.
- Claude, account-level: `rate_limit_event` on every turn (`status`, `resetsAt`, `rateLimitType` five_hour or seven_day, overage fields) plus the experimental usage request for utilisation percentages. Draw two small meters: "5-hour window" and "Weekly".
- Codex: `thread/tokenUsage/updated` for tokens and context window; `account/rateLimits/read` + `account/rateLimits/updated` for the primary and secondary windows and plan type.
- Honesty rule: label everything "estimate"; both vendors say these are not billing.

### 7.9 Login detection and errors

| Situation | Claude | Codex |
|---|---|---|
| Installed? | probe known paths (`~/.local/bin/claude`, `/opt/homebrew/bin`, `/usr/local/bin`, npm globals, a user-set path); a GUI app does not inherit the shell PATH (opcode's `claude_binary.rs` is the model). `claude --version` for a minimum version. | bundle our own copy (Apache-2.0) or detect `codex`; `codex --version` |
| Logged in? | `claude auth status` (exit 0 if logged in; JSON `loggedIn`, `authMethod` is `claude.ai`, `api_key`, `third_party`...; 0.14 s). Never read credential files. | `account/read` → `account` null + `requiresOpenaiAuth`; `codex login status` |
| Log in | run `claude auth login --claudeai` as a child (the browser flow completes in Anthropic's own UI) or tell the user to run it in Terminal | `account/login/start {type:"chatgpt"}` → open `authUrl` → `account/login/completed`; device-code fallback `codex login --device-auth` |
| Wrong billing path | `authMethod: api_key` or `apiKeySource != none` → banner "this chat is billed to an API key" | `account.type == "apiKey"` |
| Signed out mid-chat | assistant error `authentication_failed`, `system/api_retry` error `authentication_failed`, or `oauth_org_not_allowed`/`account_on_hold` | `turn/completed` failed with an auth error; `account/updated` |
| Usage limit | `rate_limit_event.status == "rejected"` (and no allowed overage). Claude Code then **holds the turn until the window reopens** (T3 docs), so show "limit reached, resets at X: Stop or wait" | `codexErrorInfo: usageLimitExceeded` or `account/rateLimits.rateLimitReachedType` |
| Server trouble | `api_retry` with `overloaded`, `server_error` | `serverOverloaded`, `httpConnectionFailed` |
| Our MCP not up | `init.mcp_servers[clipkit].status != connected` or `mcp_server_errors` non-empty → "tools unavailable", do not send | tool listing via `mcpServerStatus/list` |
| Process died | exit code, stderr tail, one automatic reopen with `--resume`, then surface | app-server restart; deadlines on `initialize`/`turn/start` (T3: a hung app-server never answers) |

### 7.10 Risks

1. **Anthropic policy.** The written SDK warning and the history of enforcement (OpenCode, Jan-Apr 2026) mean this can change without notice, and the "unmodified binary, user's own login" carve-out is the only thing we stand on. Mitigation: written confirmation from Anthropic, a feature flag per provider, the API-key backend ready, no credential handling anywhere, no "Claude Code" in our name or UI copy (the branding rules; "Claude" in an agent menu is allowed).
2. **Undocumented control protocol** (`can_use_tool`, `mcp_message`, `initialize`, usage request). Mitigation: v1 needs none of them (`--permission-prompts none`, HTTP MCP). Only `interrupt` and `initialize` are optional; SIGINT is a documented fallback. Pin a minimum CLI version and read `capabilities` from `system/init`. Keep recorded real streams as replay tests.
3. **CLI drift.** Flags changed repeatedly this year (`--permission-prompts` needs 2.1.259, `--bare` becoming default for `-p`). Run a probe at startup and a nightly golden-command test against the latest Claude and Codex.
4. **Codex untested here.** Prototype before committing: MCP over HTTP with `http_headers`, tool approval mode, `features.shell_tool=false`, resume after app restart, `additionalContext`.
5. **Resume fragility.** Claude transcripts expire after 30 days and are keyed by cwd; Codex threads can be archived. Our own turn log plus digest is the safety net; test the "session gone" path.
6. **Binary not installed / version too old.** First-run setup screen that checks both CLIs and links the official installers; Codex can be bundled.
7. **Quota surprise.** A chat can use a lot of a subscriber's 5-hour window. Mitigation: show the meters, `--max-turns` per message, tiny prompts, no unprompted turns.
8. **App Store review.** A Mac App Store build is sandboxed and cannot spawn arbitrary user binaries or read `~/.claude` (resume files, Keychain-backed login). Likely only the website build can offer the subscription backends, and the Store build would need API-key mode. Verify in phase 13.
9. **Licence hygiene.** Copy no code from opcode or Claude Code UI (AGPL). Safe to adapt with attribution: Goose, vibe-kanban, Codex (Apache-2.0), CodexMonitor, T3, Sculptor, Happy (MIT).

### 7.11 Suggested build order

1. 2-day spike: standalone Rust binary that spawns `claude` per section 7.2, talks to a stub HTTP MCP server, prints events, resumes after a kill. Measure cold start with MCP attached.
2. Same for `codex app-server` (needs Codex installed) including the five open questions in risk 4.
3. Freeze the `AgentEvent` enum and the chat/turn tables; wire to Tauri with a fake backend that replays recorded streams.
4. Real tools against the engine, state digest, undo-by-turn, background renders.
5. Login, probe and meter UI. Golden-command tests per provider. Then the Anthropic confirmation and an App Store check.

---

## 8. Open questions I could not settle

- Whether Anthropic will confirm in writing that a desktop app launching the user's own `claude` is "previously approved" for the Agent SDK sentence. (Ask.)
- Wire name of Claude's usage control request, and whether `set_model` / effort changes work live over stdin. (Capture.)
- Exact Codex per-server tool approval value for "never prompt" and whether `features.shell_tool=false` is honoured by app-server threads. (Prototype.)
- Cold start with our MCP attached, and Codex cold start. (Measure.)
- Conductor's mechanism (closed source), and which JetBrains product allows a personal Claude plan.
- Whether OpenAI would accept a closed-source app under its "ChatGPT plan usage" program (the docs point commercial apps to a waitlist).
