# How other agent apps are built, and what "Clipkit chat mode" should be

Research date: 2026-11-26. Research only: no product code was changed.

Builds on [ai-harness-study.md](./ai-harness-study.md), [subscription-chat-harnesses.md](./subscription-chat-harnesses.md), [t3code-deep-dive.md](./t3code-deep-dive.md) and [../chat-spike.md](../chat-spike.md). Those are not repeated here. (The second and third are in the main checkout but were not yet committed when this was written, so the links resolve once they are.)

How to read the evidence marks:

- **Verified** means I read it in source code or official docs, and the file or URL is cited.
- **Vendor claim** means a company's own marketing page. I read it but did not test it.
- **Unverified** means I could not check it. Treat as a question, not a fact.

---

## 1. The one-page summary (for the founder)

### What I looked at

Two popular "personal AI agent" apps the founder named, plus a few comparisons:

- **OpenClaw** (open source, MIT, formerly Clawdbot then Moltbot). A program that runs on your computer all day and lets you talk to an AI from WhatsApp, Telegram, Slack and about 20 other chat apps. It can run commands, browse, remember things, and do scheduled jobs.
- **Hermes Agent** (open source, MIT, by Nous Research). The same idea, built in Python, with a strong "it learns from experience" story: it writes itself notes and reusable how-to files.
- **T3 Code, Goose, OpenCode, and Anthropic's own agent products** for comparison.

### What they all have in common

Underneath the branding, they are the same machine with the same seven parts:

1. **A loop.** Ask the AI, it asks to use a tool, the app runs the tool, tell the AI what happened, repeat until done.
2. **A model adapter.** One plug per AI company (Claude, ChatGPT/Codex, local models), so the rest of the app does not care which one is used.
3. **A tool shelf.** The things the AI is allowed to do. The shared standard for this shelf is called MCP.
4. **A notebook.** Plain text files for what the AI should remember about you, loaded at the start of each chat.
5. **A clock and a doorbell.** A scheduler for "every morning" jobs, and a way to wake the AI when a long job finishes.
6. **A bouncer.** Rules for what needs your approval before it happens.
7. **A screen.** A stream of small updates (words typing, "Cut 3.1 to 3.5s", a preview) sent to whatever UI you are looking at.

### How Clipkit is different

OpenClaw and Hermes are **general assistants**. They give the AI a shell, files and a browser, so most of their engineering is about keeping that safe. Clipkit is a **video product**. Our AI gets a few dozen narrow editing and library tools and nothing else, so it cannot wreck your computer. Our hard problems are different: jobs that take minutes, previews you have to look at, a taste that is partly visual, and making clips and posting them while you are away.

### What I recommend

Build **one Clipkit tool shelf** inside the app, and open it three ways. No new AI plumbing is needed; most of it exists already.

```mermaid
flowchart LR
    subgraph Door1["Door 1: inside the app"]
        You["You in Clipkit"] --> Ask["Ask Clipkit chat panel"]
        Ask --> Claude["Your own Claude Code sign-in<br/>(or Codex later)"]
    end
    subgraph Door2["Door 2: from outside"]
        Ext["Claude Code, Claude Desktop, Codex,<br/>OpenClaw, Hermes"] --> Bridge["clipkit mcp<br/>(small bridge)"]
    end
    subgraph Door3["Door 3: while you sleep"]
        Clock["Autopilot schedule"] --> Recipe["Saved recipe:<br/>find, make, caption, queue"]
    end

    Claude --> Shelf
    Bridge --> Shelf
    Recipe --> Shelf

    subgraph Shelf["Clipkit tool shelf (inside the app)"]
        Tools["Library tools, job tools, clip editing tools,<br/>taste tools, posting tools"]
        Gate{"Approval gate:<br/>heavy, destructive, or public?"}
        Tools --> Gate
    end

    Gate --> Engine["Clipkit engine:<br/>library, job lines, clip files with undo"]
    Taste[("Your taste file:<br/>liked songs, styles, rules")] --> Tools
    Engine -. "job finished" .-> Doorbell["Doorbell: UI note, next-message note,<br/>or wake the AI"]
    Doorbell -.-> Ask
    Gate -- "needs a yes" --> Inbox["Approval card in the app<br/>(only you can click it)"]
    Engine --> Post["Posting helper (e.g. Postiz)"]
```

In plain words:

- **Door 1, "Ask Clipkit."** A chat over the whole app (videos, clips, edits, exports), using the Claude Code you already signed into. This is today's clip chat, widened.
- **Door 2, "Clipkit as a plug-in for other AIs."** A tiny `clipkit mcp` command so Claude Desktop, Claude Code, Codex, OpenClaw or Hermes can drive Clipkit with their own logins. Clipkit never touches their sign-in.
- **Door 3, autopilot.** A scheduler runs a saved recipe on the same tools. The recipe is mostly fixed code; the AI is asked only where judgment is needed (which moments, what caption). Anything public (posting) waits in an approval inbox until you allow it, or until you grant a limited standing permission such as "up to 2 posts a day, to this account."
- **Long jobs** (minutes) never block the chat. The AI gets a job number, the screen shows progress, and when the job ends a note appears. The AI is only woken up if you asked for that, because waking it spends your plan.
- **Taste** lives in a Clipkit-owned file, not inside the AI's memory. A short digest of it goes in at the start of every chat, and rules like "no blur" are enforced by the tools themselves, not just asked politely.

### The three things to decide or check first

1. **Anthropic's rules moved five times this year** (sections 3.1 and 6.7). Spawning your own unmodified `claude` is the position everyone safe is standing on. Autopilot is the riskiest part, because "an AI running unattended all day" is exactly what Anthropic restricted in April. Keep autopilot lean (few model calls, mostly code) and get Anthropic's written confirmation before shipping it.
2. **Prove two small technical bets before building** (section 9): that we can switch the clip tools on mid-chat, and that a finished job can wake a sleeping chat cheaply.
3. **Hermes is a warning on one point.** Its Claude route reads Claude Code's saved login files ([security.md](../../work/research-src/hermes-agent/website/docs/user-guide/security.md), "Borrowed CLI logins"). That is the thing we must never do. OpenClaw's Claude route is the opposite: it launches the user's own `claude` (the same method as ours).

---

## 2. Words to know

Each line: meaning, then a phrase to type into YouTube or a search engine.

| Word | One-line meaning | Search phrase |
|---|---|---|
| **LLM / model** | The AI brain (Claude, GPT, etc.) that reads text and writes text. | `what is a large language model explained simply` |
| **Token** | The chunk of text an AI reads or writes (about three quarters of a word); plans and prices are counted in tokens. | `what are tokens in LLMs` |
| **Context window** | How much text the AI can hold in its head at once; when it fills up, older things are summarized or forgotten. | `LLM context window explained` |
| **System prompt** | Standing instructions given to the AI before every chat ("you only edit clips"). | `what is a system prompt LLM` |
| **Agent** | An AI that can take actions with tools instead of only answering. | `what is an AI agent explained` |
| **Agent loop** | The repeat cycle: AI thinks, calls a tool, sees the result, thinks again, until finished. | `AI agent loop tool use explained` |
| **Harness** | The program around the AI (loop, tools, memory, permissions); Claude Code, Codex, OpenClaw and Hermes are all harnesses. | `agent harness explained claude code codex` |
| **Tool / function calling** | The AI writes a structured request ("cut 3.1 to 3.5s"), the app does it and returns the result. | `LLM function calling explained` |
| **MCP (Model Context Protocol)** | A shared plug standard so any AI app can use any tool shelf; our editing tools are an MCP server. | `model context protocol explained for beginners` |
| **MCP server / client** | The server offers tools; the client (Claude, Codex) uses them. Clipkit is the server. | `build an MCP server tutorial` |
| **stdio vs HTTP transport** | Two ways to connect to an MCP server: a program talking through its input/output pipes, or a web address on your own machine. | `MCP stdio vs streamable HTTP transport` |
| **MCP Tasks** | An MCP add-on for long jobs: the server returns a ticket number and the client checks back (still experimental). | `MCP tasks long running operations` |
| **MCP Apps** | An MCP add-on that lets a tool show a small interactive panel inside the chat window. | `MCP apps interactive UI claude desktop` |
| **Elicitation** | A tool pausing to ask the user a structured question mid-task. | `MCP elicitation explained` |
| **Skill (SKILL.md)** | A text file of how-to instructions an agent loads only when relevant; an open format shared by several agents. | `agent skills SKILL.md agentskills.io` |
| **Subagent** | A helper agent started by the main one for a side job, with its own separate context. | `AI subagents explained claude code` |
| **Memory (agent)** | Notes saved to disk and fed back into later chats, since the model itself remembers nothing between chats. | `AI agent memory architecture` |
| **Compaction** | Summarizing a long chat so it fits the context window again. | `LLM context compaction summarization` |
| **Prompt caching** | The AI company reuses the unchanged start of a prompt cheaply; changing it mid-chat makes it expensive again. | `prompt caching anthropic explained` |
| **Headless mode** | Running a program with no screen, driven by another program (`claude -p`). | `claude code headless mode print flag` |
| **stream-json** | The line-by-line JSON message format Claude Code speaks in headless mode; how our app hears the AI typing. | `claude code stream-json output format` |
| **JSON-RPC** | A simple "request, response, notification" message style used by MCP, Codex's app-server and ACP. | `JSON-RPC 2.0 explained` |
| **ACP (Agent Client Protocol)** | A shared standard for editors and apps to drive coding agents (Zed started it). | `agent client protocol zed ACP` |
| **Gateway / daemon** | A background program that is always running so jobs and chats keep going without a window open (OpenClaw's core). | `what is a daemon process launchd` |
| **Cron / scheduler** | Running something at set times ("every day at 9"). | `cron jobs explained` |
| **Webhook** | A web address another service calls when something happens, to wake your program. | `what is a webhook explained` |
| **Sandbox** | A fenced area where a program can only touch what it is given. | `what is a sandbox security explained` |
| **Prompt injection** | Hidden instructions inside content (like a video transcript) that try to take over the AI. | `prompt injection attacks explained` |
| **Human in the loop** | A person has to approve certain actions. | `human in the loop AI agents approval` |
| **OAuth** | The "Sign in with X" system; the app gets a limited key instead of your password. | `OAuth 2.0 explained simply` |
| **Evals** | Repeatable tests that check an AI feature still behaves, run on real models. | `LLM evals explained` |
| **Recipe** | A saved, shareable description of a multi-step job (Goose's term; ours would be an autopilot job). | `goose recipes ai agent` |

---

## 3. What I studied

Source snapshots (shallow clones in `/Users/joey/clipkit/work/research-src/`, which is gitignored). I read files only; I installed and ran nothing.

| Project | Licence | Commit read | Path |
|---|---|---|---|
| OpenClaw | MIT (OpenClaw Foundation) | `442845be` (2026-11-25) | `work/research-src/openclaw` |
| Hermes Agent | MIT (Nous Research) | `33522e6d` (2026-11-25) | `work/research-src/hermes-agent` |
| Goose | Apache-2.0 | `8256b9ac` (2026-11-25) | `work/research-src/goose` |
| T3 Code | MIT | `8d9b39ed` (see [t3code-deep-dive.md](./t3code-deep-dive.md)) | `work/research-src/t3code` |

Paths below are relative to that project's repo root unless a URL is given.

### 3.1 OpenClaw

**What it is.** "An open-source AI assistant that runs on your own computer and meets you in the channels you already use" ([README.md](../../work/research-src/openclaw/README.md)). Names: Warelay, Clawdbot, Moltbot, OpenClaw ([VISION.md](../../work/research-src/openclaw/VISION.md)). Written in TypeScript on Node. About 200 folders under `extensions/`: nearly everything (channels, model providers, memory, voice) is a plugin. Run by an independent foundation; the creator joined OpenAI in February ([TNW](https://thenextweb.com/news/anthropic-openclaw-claude-subscription-ban-cost/), April 4 2026), and the README lists OpenAI as a donor. Verified.

**Architecture** ([docs/concepts/architecture.md](../../work/research-src/openclaw/docs/concepts/architecture.md)):

- **One long-lived Gateway process owns everything**: the chat channels (WhatsApp, Telegram, Slack...), sessions, tools and the scheduler. It listens on `127.0.0.1:18789` over WebSocket. The CLI, the web Control UI, the Mac app and phone apps are all just clients of the Gateway. It is installed as a launchd or systemd service so it keeps running (`openclaw onboard --install-daemon`). Verified.
- **Typed protocol**: requests, responses and pushed events as JSON frames; the schemas are generated from TypeBox definitions. A device must "pair" and sign a challenge before it is trusted; local loopback connects are auto-approved. Verified.
- **Nodes**: phones and other machines connect to the same Gateway as `role: node` and expose device actions (camera, screen, location). Verified.

**The agent loop** ([docs/concepts/agent-loop.md](../../work/research-src/openclaw/docs/concepts/agent-loop.md)): a message becomes a run with an id; the loop assembles context, calls the model, runs tools, streams events (`assistant`, `tool`, `lifecycle`) and persists the transcript. Runs are **serialized per session** (a "session controller mailbox"), with parallelism only across sessions. Messages that arrive mid-run follow a queue mode: `steer` (inject into the running turn, the default), `followup`, `collect`, or `interrupt` ([docs/concepts/queue.md](../../work/research-src/openclaw/docs/concepts/queue.md)). Plugins can hook before and after each tool call and can block a call (`before_tool_call`). Verified.

**Connecting to Claude and ChatGPT subscriptions.** Two routes, side by side ([docs/providers/anthropic.md](../../work/research-src/openclaw/docs/providers/anthropic.md), [docs/gateway/cli-backends.md](../../work/research-src/openclaw/docs/gateway/cli-backends.md)):

- **API key**: normal pay-per-use.
- **Claude CLI**: "reuse an existing Claude Code login through the installed executable on the same host." OpenClaw launches the user's own `claude` as a child process with `--print --input-format stream-json --output-format stream-json --verbose --include-partial-messages --replay-user-messages --permission-prompt-tool stdio --setting-sources ...` ([extensions/anthropic/cli-runtime-args.ts](../../work/research-src/openclaw/extensions/anthropic/cli-runtime-args.ts)). Its docs say OpenClaw "never reads, persists, refreshes, selects, or forwards the native login tokens"; it checks login with `claude auth status --json`. It keeps the process warm across turns, loads no Claude settings, hooks, skills or plugins ("managed isolation"), and gives Claude its own tools through a **loopback MCP bridge**. **This is nearly identical to what Clipkit's chat already does.** The code also stores "the Claude Code version Anthropic last required for OAuth requests" so an out-of-date `claude` is caught before it fails ([claude-code-version-requirement.ts](../../work/research-src/openclaw/extensions/anthropic/claude-code-version-requirement.ts)): Anthropic's servers reject old Claude Code builds. Verified.
- **ChatGPT/Codex**: a plugin that drives Codex's own `app-server` and bridges OpenClaw tools into Codex turns ([docs/plugins/codex-harness.md](../../work/research-src/openclaw/docs/plugins/codex-harness.md), [why-openclaw.md](../../work/research-src/openclaw/docs/start/why-openclaw.md)). Verified from docs.

**Anthropic policy history around OpenClaw (2026).** Combined with [subscription-chat-harnesses.md §3](./subscription-chat-harnesses.md):

| Date | Event | Source |
|---|---|---|
| Feb 20 | Anthropic clarifies that third-party harnesses may not use Free/Pro/Max logins | [The Register](https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access) |
| Apr 4 | Pro/Max plan limits stop covering third-party frameworks, "starting with OpenClaw"; they must use "extra usage" billing. Reason given: agent frameworks use far more than chat. | [TNW](https://thenextweb.com/news/anthropic-openclaw-claude-subscription-ban-cost/) (read) |
| ~May 13 | Reported reinstatement with a separate credit for "programmatic" use | [VentureBeat](https://venturebeat.com/ai/anthropic-reinstates-openclaw-and-third-party-agent-usage-on-claude-subscriptions-with-a-catch/) (not re-read) |
| Jun 15 | Announced Agent SDK changes paused: SDK, `claude -p` and third-party apps "still draw from your subscription limits" | [Anthropic support](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan) (read) |
| Oct 7 | Max/Ultra/Team get monthly API credits for API-key use of the SDK and `claude -p`; "when you're signed in with your Claude plan... still draw from your subscription limits" | same page (read 2026-11-26) |
| now | OpenClaw's own docs: "Anthropic staff told us this usage [Claude CLI reuse and `claude -p`] is allowed again... unless Anthropic publishes a new policy. For Anthropic in production, API key auth is still the safer recommended path." | [docs/concepts/oauth.md](../../work/research-src/openclaw/docs/concepts/oauth.md) |

Reading: the current written position is "signed in with your plan means plan limits," and OpenClaw's route is the user's own `claude`. The OpenClaw line is a maintainer's account of a conversation, not an Anthropic document. Treat as supportive, not as permission.

**Tools and skills.** Core tools are few and the vision doc says why: "each core tool, prompt line, and config key reaches every operator on every model request" ([VISION.md](../../work/research-src/openclaw/VISION.md)). Everything else is a plugin, a skill, or an MCP server. Skills are `SKILL.md` folders in the open AgentSkills format, loaded by precedence (workspace first). A registry, ClawHub, distributes community skills. In early 2026 it had a serious supply-chain problem: Koi Security flagged 341 of 2,857 skills as malicious ([Unit 42](https://unit42.paloaltonetworks.com/openclaw-ai-supply-chain-risk/), [SC World](https://scworld.com/brief/massive-openclaw-supply-chain-attack-floods-openclaw-with-malicious-skills); larger totals are reported elsewhere and I could not verify them). Lesson: an open skill marketplace for an agent that can run commands is a malware channel. Verified (incident reports are secondary sources).

**Memory** ([docs/concepts/memory.md](../../work/research-src/openclaw/docs/concepts/memory.md), [memory-architecture.md](../../work/research-src/openclaw/docs/concepts/memory-architecture.md)). "No hidden state": memory is plain Markdown files in the agent workspace.

- `USER.md`: stable preferences, written as directives, small budget, loaded at the start of a session.
- `MEMORY.md`: curated long-term facts, loaded at the start.
- `memory/YYYY-MM-DD.md`: daily notes, searched on demand, not always loaded.
- A background "dreaming" pass distils daily notes into `MEMORY.md`.
- **Provenance is the security boundary.** Every memory entry records where it came from (`owner`, or untrusted content such as a web page), stored in SQLite columns the model cannot write by prose. Untrusted-origin entries cannot be promoted into the always-loaded files. Their design rule: "Content-level scanning of memory cannot catch poisoned facts reliably, so OpenClaw enforces provenance at write time." Verified.

**Scheduling and standing orders** ([docs/automation/](../../work/research-src/openclaw/docs/automation/)). One persistent scheduler ("Automations", alias `cron`) handles one-shots (`--at`), intervals and cron expressions, with a run history per job and optional delivery to a chat or webhook. Heartbeats (periodic "anything to do?" wakeups) were **retired and folded into ordinary jobs** in 2026 ([heartbeat.md](../../work/research-src/openclaw/docs/gateway/heartbeat.md)). **Standing orders** give "permanent operating authority for defined programs": each lists scope, trigger, **approval gate** and escalation rules. Their own content-posting example says "All posts require owner review for first 30 days, then standing approval" ([standing-orders.md](../../work/research-src/openclaw/docs/automation/standing-orders.md)). That is the closest published design to the founder's autopilot. Verified.

**Long jobs and wake-ups** ([docs/gateway/background-process.md](../../work/research-src/openclaw/docs/gateway/background-process.md), [tools/video-generation.md](../../work/research-src/openclaw/docs/tools/video-generation.md)). This is the most relevant mechanism for Clipkit:

- A long command or a slow generation returns immediately with a **handle** (`sessionId`, or a task id for video generation with states `queued`, `running`, `succeeded`, `failed`).
- When it finishes, the Gateway **wakes the same conversation** with an internal completion event ("completion wake"). The completion carries exit code, duration and the last 2,000 characters of output. The agent is told to report only what the user still needs and to stay silent on routine results; "a silent completion turn is valid."
- Several completions that arrive close together are batched into one turn (cap about 8,000 characters).
- Cancelled jobs do not wake the agent. A restart before the wake does not lose it: the saved completion runs afterward.
- Don't poll: "Don't emulate saved reminders... with `sleep` loops or repeated polling."
- With the Claude CLI backend, the agent can call `sessions_yield`: the Claude process is closed after the tool result and resumed with `--resume` in a new process when the wake arrives ([cli-backends.md](../../work/research-src/openclaw/docs/gateway/cli-backends.md)). So no tokens or process sit idle while waiting.
Verified.

**Sessions.** Keyed per conversation; transcripts in SQLite with a "writer claim" so a stale run cannot overwrite a newer one; "main session" vs isolated sessions for cron runs; `/goal` keeps one objective visible across turns; `ask_user` pauses for a structured human answer ([tools/ask-user.md](../../work/research-src/openclaw/docs/tools/ask-user.md)); sub-agents run in their own sessions and announce results back. Verified.

**Permissions and sandboxing.** Four session modes: `read-only`, `guarded` ("Ask me"), `workspace` ("Auto-review", where a second model reviews risky commands), `full` ([permission-modes.md](../../work/research-src/openclaw/docs/gateway/permission-modes.md)). **Sandboxing is off by default** ([sandboxing.md](../../work/research-src/openclaw/docs/gateway/sandboxing.md)). Inbound messages from strangers are held until the owner approves a pairing code. Its trust model: a gateway is for people who trust each other; "Anyone who can operate an agent can make it do anything that agent can do" ([SECURITY.md](../../work/research-src/openclaw/SECURITY.md)). Verified.

**As an MCP server.** `openclaw mcp serve` starts a **stdio MCP server that the client launches**, which connects to the running Gateway over WebSocket and exposes conversations (`conversations_list`, `messages_read`, `events_poll`, `events_wait`, `messages_send`, `permissions_list_open`, `permissions_respond`) ([cli/mcp/serve.md](../../work/research-src/openclaw/docs/cli/mcp/serve.md)). It also pushes events into Claude Code via the Claude "channel" mechanism. **That is the exact shape I recommend for `clipkit mcp`: a thin stdio bridge to the running app.** Verified.

### 3.2 Hermes Agent

**What it is.** "The self-improving AI agent built by Nous Research"; one agent core across a CLI, terminal UI, Electron desktop app, web dashboard, editors (ACP) and a messaging gateway with 25+ platform plugins ([README.md](../../work/research-src/hermes-agent/README.md), [AGENTS.md](../../work/research-src/hermes-agent/AGENTS.md)). Python. Two stated invariants: prompt caching is sacred (never change the system prompt or tool list mid-conversation), and "the core is a narrow waist; capability lives at the edges." Verified.

**Agent loop** ([agent/AGENTS.md](../../work/research-src/hermes-agent/agent/AGENTS.md)): a plain synchronous loop (call the model with the tool list; run any tool calls; repeat), with interrupt checks, an iteration budget (default 500, shared with subagents) and a one-turn grace call at the limit. The loop is split into about 25 files, one per phase (preflight, request, error recovery, overflow, compaction, tool round, stop gates...). Messages stay in OpenAI format; providers are adapters (`agent/anthropic_adapter.py`, Bedrock, Codex responses). A `/steer` message lands as a user row after a tool result. Verified.

**Tools.** A registry where each tool file registers itself; each tool has a `check_fn` (is it reachable or opted in); toolsets decide which tools a given platform sees. Their rule: new capability should go **CLI command + skill, then a gated tool, then a plugin, then an MCP server, and a new core tool only as a last resort**, because "every model tool is sent on every API call" ([tools/AGENTS.md](../../work/research-src/hermes-agent/tools/AGENTS.md)). A CI test fails if the stock system prompt or tool list changes without an approved snapshot. Verified. (T3 does the same with a size test; section 3.3.)

**Memory** ([website/docs/user-guide/features/memory.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/memory.md)): two tiny files, `MEMORY.md` (2,200 characters) and `USER.md` (1,375 characters), injected into the system prompt as a **frozen snapshot at session start** (so the cache is not broken mid-chat). The agent edits them with a `memory` tool; when full, it must consolidate. Plus full-text search over past sessions with summarization, and optional outside memory providers (Honcho and others, now moved to a plugin catalog). Their own docs warn that memory only works across session boundaries, so a chat that never resets neither learns nor recalls. Verified.

**Skills and the "learning loop".** Skills are `SKILL.md` files (same agentskills.io standard). The agent can create and improve skills after complex tasks, and a "curator" tidies them ([skills.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/skills.md)). Self-written skills are a quality and safety risk we do not want (section 5). Verified.

**Providers and subscriptions** ([website/docs/integrations/providers.md](../../work/research-src/hermes-agent/website/docs/integrations/providers.md), [security.md](../../work/research-src/hermes-agent/website/docs/user-guide/security.md)):

- Anthropic: Hermes "routes as Claude Code against your Anthropic account," works "only on a Claude Max plan with purchased extra usage credits," and not on Pro. By default it **reads Claude Code's own credential file `~/.claude/.credentials.json` (or the Keychain entry) and refreshes it itself**, and the docs warn this can log the user out of Claude Code (rotating refresh tokens). There is an `auth.adopt_external_logins: false` switch. Verified in docs.
- ChatGPT/Codex: its own device-code login, can import `~/.codex/auth.json`; also an **opt-in mode that hands the whole turn to `codex app-server`** (Codex's loop, sandbox and tools; Hermes memory and skills are added via an MCP callback) ([codex-app-server-runtime.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/codex-app-server-runtime.md)). Verified.
- Also a "subscription proxy" that lets other apps use a Hermes-held OAuth login as an OpenAI-compatible endpoint. Only Nous Portal and xAI are shipped ([subscription-proxy.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/subscription-proxy.md)).
- **For Clipkit this is the key contrast.** What Hermes does with Claude is the credential handling that Anthropic's [legal page](https://code.claude.com/docs/en/legal-and-compliance) prohibits for developers ("may not collect, store, or intermediate Claude.ai credentials or session tokens"). Hermes is open-source software the user runs themselves, so the policy burden sits with that user; a commercial Clipkit shipping the same thing would own the problem. **Never copy it.**

**Scheduling** ([features/cron.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/cron.md)): one `cronjob_manage` tool for create/pause/edit/run/stop; jobs can attach skills, be pinned to a model and a reasoning level (those pins are deliberately **user-only**; the agent cannot change which model a job uses); results are delivered to a chat or file. Important details for autopilot:

- **No-agent mode:** a script on a schedule whose output is delivered verbatim with no model call.
- **Event-triggered jobs:** a webhook can fire a job the moment something happens.
- **Cron jobs cannot create cron jobs** (runaway-loop guard).
- **Unattended safety defaults to deny:** `cron_mode: deny`, `unattended_mode: deny` (what a headless run does when it hits a dangerous action) ([security.md](../../work/research-src/hermes-agent/website/docs/user-guide/security.md)).
- Each fire has an identity; a result that is known is handed to delivery without re-running the agent after a crash; an interrupted run stays paused for the operator ("admission recovery").
Verified.

**Kanban.** A durable SQLite task board that multiple Hermes profiles (separate agents) share, with a dispatcher that starts each worker as its own OS process, a progress heartbeat, a budget warning, and a "circuit breaker" after repeated failures ([features/kanban.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/kanban.md)). This is the closest thing to Clipkit's job lines in either project. Verified.

**MCP.** An MCP client: `mcp_servers:` in `config.yaml`, tools appear as `mcp_<server>_<tool>`, per-server tool filters ([features/mcp.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/mcp.md)). The old `hermes mcp serve` command was moved out of core into a plugin (`hermes mcp-serve`); I did not read that plugin ([plugins/AGENTS.md](../../work/research-src/hermes-agent/plugins/AGENTS.md)). Hermes also serves its own agent as an OpenAI-compatible HTTP API ([api-server.md](../../work/research-src/hermes-agent/website/docs/user-guide/features/api-server.md)). Verified, except the MCP-server plugin.

**Plugin packaging and trust.** A plugin catalog entry such as [`plugin-catalog/flipletters.yaml`](../../work/research-src/hermes-agent/plugin-catalog/flipletters.yaml) describes a "Portable Agent Plugins v1" package: `plugin.json` + `mcp.json` + `skills/`. Its text says the package "marks the server untrusted, so Hermes asks before write-capable tools and refuses them in unattended runs." (That sample is a vendor entry for a video-rendering service that also posts through Postiz.) Verified. OpenClaw says it also auto-detects Agent Plugins, Codex, Claude and Cursor bundle layouts ([why-openclaw.md](../../work/research-src/openclaw/docs/start/why-openclaw.md)), so **one bundle can serve all of them**.

**How Postiz plugs into Hermes** ([postiz.com/hermes-agent](https://postiz.com/hermes-agent), vendor claim, read 2026-11-26). Two routes, both given by Postiz:

1. **Skill + CLI:** `npm install -g postiz`, then `npx skills add gitroomhq/postiz-agent`; Hermes loads the `SKILL.md` from `~/.hermes/skills` and runs `postiz` commands in its terminal tool; authentication by `POSTIZ_API_KEY` or `postiz auth:login`. "Best for cron jobs, headless servers."
2. **MCP:** add `https://mcp.postiz.com/mcp-oauth-dynamic` to `mcp_servers` with `auth: oauth`; tools appear as `mcp_postiz_<tool>`; includes upload tools plus AI image/video generation and "YouTube clipping tools."

Both give: discover channels, upload media, schedule or draft posts, read analytics, 30+ platforms. The page says "make sure there is always a human in the loop." The pattern to note: **a product integrates with an agent harness by publishing a skill (how to use us) plus an MCP server (what we can do), not by writing a harness-specific plugin.** Postiz also lists Claude Code, Codex, OpenClaw and others with the same offer. Also note Postiz markets clipping, so it is both a posting rail for us and a possible competitor.

### 3.3 T3 Code (only what is needed to compare)

Already studied in depth. The comparison facts: one local MCP server with per-thread tokens serving both Claude and Codex; about 95 tools and 61 KB of tool text under a **test that fails if it grows**; deferred tools behind a search tool; native provider permission modes; the CLI owns the loop; and a normalized event union stored in SQLite. See [t3code-deep-dive.md](./t3code-deep-dive.md).

### 3.4 Others, kept short

- **Goose** (Apache-2.0, Rust; the closest language match to our engine). It has four features worth copying in idea: **recipes** (shareable YAML task definitions with parameters; `workflow_recipes/`, [docs](../../work/research-src/goose/documentation/docs/guides/recipes/)); a **scheduler** that runs recipes on cron (`crates/goose/src/scheduler/`); a **Telegram gateway with pairing** (`crates/goose/src/gateway/`); and **MCP elicitation** forms ([mcp-elicitation.md](../../work/research-src/goose/documentation/docs/guides/mcp-elicitation.md)). Verified by listing the files and reading the docs; I did not read the Rust.
- **OpenCode** (MIT). Own loop, headless server mode, layered permission policy; **removed Claude Pro/Max login in 1.3.0 after Anthropic legal requests** ([subscription-chat-harnesses.md §5.12](./subscription-chat-harnesses.md)). A warning, not a model.
- **Claude's own platform.**
  - **Claude Agent SDK / `claude -p`**: the loop we already use via the CLI.
  - **Claude Managed Agents** (public beta since April 8 2026, per press): Anthropic-hosted agents with their own harness, sandbox, memory and scheduled execution, using MCP for tools; May additions include "MCP tunnels" to private networks ([claude.com/blog/claude-managed-agents](https://claude.com/blog/claude-managed-agents), only search snippets read). It runs on Anthropic's servers and bills to the API, so it does not fit a local, plan-based Clipkit; it matters only because it shows where Anthropic wants always-on agents to live. Partly verified.
  - **MCP Apps**: an MCP extension that lets a tool return a small HTML panel rendered inside Claude Desktop's chat in a sandboxed frame ([modelcontextprotocol.io/extensions/apps](https://modelcontextprotocol.io/extensions/apps/overview)). It would let Clipkit show a preview or an "approve this post" card inside Claude Desktop. Optional later.
  - **Claude Code Channels** (research preview): an MCP server can push events into a running Claude Code session; needs a claude.ai login, an allowlist, and a `--channels` flag ([code.claude.com/docs/en/channels](https://code.claude.com/docs/en/channels)). A possible "job finished" doorbell for Claude Code users, but too unstable to depend on.
  - **MCP Tasks** (experimental, now an extension `io.modelcontextprotocol/tasks`): a server returns a durable task handle; the client polls `tasks/get`; a task can pause as `input_required` ([overview](https://modelcontextprotocol.io/extensions/tasks/overview.md)). The right shape for minutes-long tools, but client support is the question (unverified for Claude Desktop, Codex, OpenClaw and Hermes).

---

## 4. The common patterns, side by side

| Concern | OpenClaw | Hermes | T3 Code | Goose | What Clipkit has today |
|---|---|---|---|---|---|
| **Agent loop** | Own embedded loop; or the vendor's loop (Claude CLI, Codex app-server) as a "runtime" | Own synchronous loop; optional Codex runtime | The CLI's loop | Own loop (Rust) | The user's `claude` runs the loop ([chat/claude.rs](../../crates/engine/src/chat/claude.rs)) |
| **Provider adapter** | Plugin per provider; runtime choice per model | `ProviderProfile` registry + adapters | One adapter per provider, one event union | `providers/` incl. CLI and ACP | One backend (Claude); `AgentBackend` idea written, Codex later |
| **Tool layer** | Few core tools + plugins + skills + MCP | Registry + toolsets + plugins + skills + MCP | One local MCP server, 95 tools | Extensions = MCP | Own MCP server in the binary (HTTP loopback + stdio) |
| **Tool-list discipline** | "Per-call tax" rule; plugin slots | Footprint ladder + CI snapshot | Size test + deferred tools | n/a | Size tests (6.5 KB tools, 3.6 KB state) |
| **Context** | Bootstrap files (`AGENTS.md`, `SOUL.md`, `USER.md`, `MEMORY.md`) | Frozen memory snapshot in system prompt | Keyed notes sent when changed | Per-turn context block | Per-turn state note |
| **Memory** | Markdown files + provenance + dreaming | Two small files + session search | None of its own | Files/recipes | Settings, votes, music tags (no unified "taste") |
| **Long jobs** | Handle, then completion wake | Background `process` tool; kanban workers | Provider-native | Scheduler | Durable job runner with 3 lanes and an `Event` stream ([runner.rs](../../crates/engine/src/runner.rs)); not yet exposed to the chat |
| **Scheduling** | One scheduler; heartbeats retired | Cron + no-agent mode + webhooks | Via provider | Cron over recipes | None (autopilot is future) |
| **Permissions** | 4 modes, exec approvals, sandbox off by default | Smart/manual/off approvals; unattended = deny | Native provider modes | Allow/Deny/Ask inspectors | Auto-apply edits; `request_export` asks; no other tier yet |
| **UI streaming** | Typed WS events | Gateway streaming, TUI RPC | WebSocket events | ACP/HTTP | Tauri `chat` events |
| **Multi-provider** | Yes, many | Yes, 300+ via portal/router | Claude, Codex, others | Yes | Claude now |
| **External door** | `openclaw mcp serve` (stdio to Gateway), OpenAI-style HTTP | API server; MCP-serve plugin | MCP only for its own agents | ACP | `clipkit mcp` (stdio, **its own engine copy**) |

Three patterns appear in every row where a serious product exists:

1. **One long-lived local core, many thin front doors** (OpenClaw Gateway; Hermes gateway; our Tauri app). The state has one owner.
2. **The tool list and the system prompt are budgeted and tested**, because they are charged on every model call.
3. **Autonomy is bounded by a permission class, not by trusting the model**, and **unattended runs default to "deny" for anything risky** (Hermes) or need a pre-written standing approval (OpenClaw).

---

## 5. How Clipkit differs, and what to copy or avoid

### 5.1 The differences that matter

1. **Our AI has no shell, files or browser.** OpenClaw and Hermes exist to run arbitrary commands, so their hardest engineering (exec approvals, sandboxes, containers, allowlists) is about containing that power. Ours is contained by what we never offer. This is our biggest advantage and should stay: **never add a generic shell, file or web tool to the in-app chat.**
2. **The product is the screen.** In a chat assistant, the text reply is the product. Here the product is a preview video the user has to *watch*, so the chat is a lens over a UI that owns the state.
3. **Heavy local jobs take minutes.** A find is download, transcribe, pick, layout, captions, render. We already have a durable runner with three lines (`Fetch`, `Pick`, `Make`), saved jobs that resume after a quit, progress steps, and an event stream ([runner.rs](../../crates/engine/src/runner.rs)). OpenClaw and Hermes bolt this on as "background process" handles; ours is a first-class system.
4. **The state is a versioned document with undo**, not a transcript. This is why we can auto-apply edits.
5. **Taste is partly visual and partly learned from votes.** Text memory files are a poor fit for "this song works, that one does not." Our liked songs, music folder and style choices are already structured data.
6. **Users are creators, not developers.** No config files, no terminal setup, no choosing among 25 channels. OpenClaw and Hermes assume terminal comfort.
7. **We are a bundled commercial app with a self-contained rule** (memory: nothing from the user's Mac except Claude Code and keys). We cannot bundle OpenClaw (Node 24) or Hermes (Python). They can only be **external** clients of Clipkit.
8. **Subscription cost is our users' cost.** Anthropic restricted exactly the "always-on agent" pattern. A design that burns plan tokens in the background is a product and policy risk.

### 5.2 Copy

- **Core + thin front doors, with a stdio bridge** (OpenClaw `mcp serve`): the external door talks to the running app, never to a second engine.
- **Completion wake, opt-in, batched, silent-allowed** (OpenClaw background process): the model is told when work finishes only if it asked, and may reply with nothing.
- **Handle-returning tools plus a bounded wait** (OpenClaw video generation; MCP Tasks): never block a turn for minutes.
- **Standing orders with an approval gate** (OpenClaw) and **unattended = deny** (Hermes): the shape of autopilot permissions.
- **No-agent mode** (Hermes cron): most of autopilot should be plain code, not an AI loop.
- **Model pins and effort are user-owned, not agent-settable** (Hermes cron): the agent cannot give itself a pricier model.
- **Memory with provenance and a frozen start-of-session snapshot** (OpenClaw, Hermes): who said a rule matters; loading it once keeps the prompt cache.
- **`ask_user` structured questions** (OpenClaw, Goose elicitation).
- **Recipes as shareable files** (Goose) for autopilot jobs.
- **Skill + MCP bundle** for outside agents (Postiz, Hermes catalog, OpenClaw bundles).
- **Probe and doctor** commands: a one-screen "what is broken" (OpenClaw `doctor`, Hermes `doctor`). We have a self-check; extend it.
- **Tool-list and prompt size tests** (T3, Hermes CI snapshot, our existing tests).

### 5.3 Avoid

- **Credential reading or token sinks** (Hermes' Claude route; also OpenClaw's separate "OpenClaw-managed" Anthropic credentials). Our rule stays: spawn the user's own binary, never touch tokens.
- **A generic shell/file/browser tool** for the in-app agent.
- **Self-writing skills and self-curated memory that the agent can promote on its own** (Hermes' learning loop, OpenClaw's skill workshop). For a taste profile that shapes every export, silent drift is a bug. Learned observations must be proposed and confirmed.
- **An open skill/plugin marketplace.** ClawHub's malware problem is the warning. Ship our own skill file with the app and sign it.
- **A channel zoo** (WhatsApp, Slack, 25 more). Maybe one phone-friendly approval channel much later. It is not v1.
- **A 24/7 reasoning loop.** Heartbeats are gone from OpenClaw and Hermes lets each cron job pin its own cheaper model; Anthropic's April cutoff was justified by the cost of this pattern.
- **Letting the agent approve its own actions.** In OpenClaw, `permissions_respond` exists for external clients; for Clipkit approval for heavy, destructive or public actions must be clickable only by the person, in the app.
- **Mixing the user's other MCP servers, skills or CLAUDE.md into our chat** (we already isolate with `--strict-mcp-config` and `--setting-sources ""`; OpenClaw does the same "managed isolation").

---

## 6. Recommended architecture: "Clipkit chat mode"

### 6.1 The shape

```
                         Clipkit app (Tauri) — the only writer of state
   ┌────────────────────────────────────────────────────────────────────┐
   │  Engine (Rust): library (SQLite), job runner (3 lanes), clip files   │
   │  Taste store (taste.json)   Settings   Approval inbox   Scheduler    │
   │                                                                      │
   │  ┌──────────────────  Tool Core (one registry)  ─────────────────┐   │
   │  │ scopes:  app tools ── always                                  │   │
   │  │          clip tools ─ when a clip is "focused"                │   │
   │  │ every tool has a class: read | edit | heavy | destructive |   │   │
   │  │                         outward (public)                      │   │
   │  │ every call goes through ONE policy check (Approval gate)      │   │
   │  └──────────────────────────────────────────────────────────────┘   │
   │        ▲                    ▲                          ▲            │
   │  loopback MCP (HTTP,   unix-socket / 127.0.0.1    in-process calls  │
   │  per-chat token)       (token file, mode 0600)    (no model at all) │
   └────────┼────────────────────┼──────────────────────────┼────────────┘
            │                    │                          │
   Door 1: Ask Clipkit    Door 2: `clipkit mcp`      Door 3: Autopilot
   spawns user's own      (stdio bridge, launched    scheduler runs recipes;
   `claude` (Codex later) by Claude Desktop/Code/    asks the model only for
                          Codex/OpenClaw/Hermes)     judgment steps
```

Design rules:

1. **One registry, one gate.** Every tool is defined once with a class. The approval decision is made in the Tool Core, never in a provider's permission system (agrees with [ai-harness-study.md §3.4](./ai-harness-study.md)). The same call from Door 1, 2 or 3 meets the same rules; only the caller's standing permissions differ.
2. **The app is the only writer.** `clipkit mcp` is a bridge, like `openclaw mcp serve`. It finds the running app (a token and socket path in the app's support folder), forwards calls, and if the app is not running, either launches it or says so plainly. (The spike's stdio carrier started a second engine with its own copy of the clip, which is why the chat uses HTTP; the bridge fixes that for external clients.)
3. **Keep the in-app AI boxed in.** Door 1 keeps today's flags: `--tools ""`, `--strict-mcp-config`, `--setting-sources ""`, `--disable-slash-commands`, our own system prompt, API-key env vars stripped, secret in a 0600 file, off-topic guard. Widening the *scope* of tools does not widen the *kind* of tools.

### 6.2 (a) In-app "Ask Clipkit" over the whole app

- **Two scopes in one chat.** Ask Clipkit always has the app tools (library, jobs, taste). When the user says "tighten the hook on the second clip", the AI calls `focus_clip`, and the clip tools (today's 16 plus music and post tools) become available, bound to the *same* `ClipChat` and undo ledger that the clip panel uses, so one undo stack serves both. Per-clip chat in the panel stays and is the same thing with the focus already set.
- **How the clip tools appear.** The cleanest way is for the server to send MCP's `tools/list_changed` notification when focus changes. **Unverified** whether the Claude CLI re-reads the tool list mid-session in stream-json mode; prototype it (section 9). Fallback: list all clip tools always, each with an optional `clip` argument that defaults to the focused clip. The fallback costs about 6 KB of tool text per call. T3's answer to the same problem is a search tool that loads rarely used groups on demand ([t3code-deep-dive.md §3.5](./t3code-deep-dive.md)).
- **Context.** Keep the system prompt small and fixed (about 2 KB). Per turn, replace (not append) a `<clipkit_state>` block: the three job lines (what is running or waiting), the focused video and clip, which jobs finished since the last message, the usage meter, a one-line taste digest hash, and whether setup is healthy (music folder set? Claude signed in?). Goose's turn block and T3's keyed notes are the pattern ([ai-harness-study.md §3.5](./ai-harness-study.md)). Never put whole transcripts in context; the existing `get_transcript` slices and a new `search_transcript` fetch what is needed.
- **Scope guard.** The off-topic guard widens from "this clip" to "Clipkit": it should still refuse homework and code, but let library, queue, taste and posting questions through. Keep the cheap local check before any model call.
- **Which model.** Keep the user's chosen chat model (Sonnet default). For "what's in the queue?" style read questions a cheaper model is enough; consider Haiku for app-level read-only turns. Model choice stays a user setting, never an agent tool.
- **Provider interface.** Keep the `AgentBackend`/`AgentSession` shape from [subscription-chat-harnesses.md §7.1](./subscription-chat-harnesses.md). Claude first; Codex second; an API-key backend as the policy fallback. ACP later if the Claude control protocol breaks.

### 6.3 (b) The external MCP door

- **`clipkit mcp` (stdio) first.** Every client can launch a stdio server from a config entry: Claude Desktop, Claude Code (`claude mcp add`), Codex (`[mcp_servers.clipkit]`), Hermes (`mcp_servers:`), OpenClaw (`openclaw mcp add`). It is a tiny bridge to the running app (section 6.1). **Local HTTP** (`http://127.0.0.1:<port>/mcp` with a bearer token) is the same server on a second carrier; offer it as an option for clients that prefer URLs. The HTTP guard from the spike (bearer secret, `Host` check, refuse any `Origin`) carries over.
- **Auth for outside callers.** A random token created when the user switches on "Let other AI apps use Clipkit" in Settings (off by default), stored in a 0600 file the bridge reads. The user can see which clients connected and revoke. Prompt-injection note: an outside agent may also be reading untrusted web content, so **outside callers get the same approval gate and never self-approve.**
- **Capability profile per door.** External callers start with `read` + `edit` + `heavy` (queue work) enabled, and `outward` tools **disabled until the user turns them on**. Destructive and outward calls always return `needs_confirmation` with a plain sentence and open a card in the app.
- **Ship a skill with it.** One `SKILL.md` ("how to drive Clipkit: check taste first, queue a find, wait on the job, ask before exporting, never post without approval"), plus an `mcp.json`, in the Agent Plugin layout that OpenClaw and Hermes both read. This is the Postiz pattern and costs almost nothing. Ship the skill inside the app; do not host a public marketplace.
- **Names and descriptions.** Keep descriptions one or two sentences; add a unit test on total size as for the clip tools. Expect clients to prefix names (`mcp__clipkit__x` in Claude, `mcp_clipkit_x` in Hermes).
- **Optional later:** MCP Apps so Claude Desktop can show a preview or approval card inline; MCP Tasks once clients support it.

### 6.4 (c) Long jobs and telling the agent they finished

What exists: a runner with durable jobs, three lines, saved queue, `JobView` with steps and `waiting`, and an `Event::Job` stream already used by the UI. What is missing is the tool surface and the doorbell.

**Tool contract.** Any heavy tool (`add_video`, `make_more_clips`, `restyle`, `set_camera`, `export_clips`) returns at once: `{job, state, eta, lane, position, message}`. The AI is told in the tool description and system prompt: "this is a job; do not wait for it; tell the person it started."

**Three ways the finish reaches the AI**, cheapest first:

1. **Next-message note (default, free).** When a job ends, the app posts a UI note ("Found 8 clips in *Episode 12*") and adds one line to the next `<clipkit_state>` block. No tokens are spent until the user speaks. (This is what [subscription-chat-harnesses.md §7.4](./subscription-chat-harnesses.md) already proposed.)
2. **Opt-in wake.** If the user said "tell me when it's done" or "then make captions", the tool call sets `notify_when_done`. When the job ends, the app sends a synthetic user message into the idle long-lived `claude` process, the OpenClaw completion-wake pattern: it carries job id, result summary and failures, is batched with other finishes within a few seconds, and the AI is allowed to reply with nothing. If the process was released after idle time, resume it with `--resume` (about 2 s, measured earlier). A chat the user has closed gets a Mac notification instead (`notify.rs` exists).
3. **Bounded wait for outside callers.** An external agent with no push channel calls `wait_for_job {job, max_seconds ≤ 25}`, which returns progress or the result. Under the 30 s limits clients commonly apply, and with `get_job` for polling, it works with every client today. When clients support MCP Tasks, the same tools can return task handles. Claude Code Channels could push a doorbell to Claude Code users but is a research preview behind an allowlist; do not depend on it.

**Never**: hold a model call open for minutes, poll in a loop from the model, or auto-wake on routine events. Cancelling a job does not wake anyone (OpenClaw rule). A job interrupted by quitting the app stays resumable (already built); the agent is told "resumed after restart" on the next note.

### 6.5 (d) Memory of the user's taste

**Owner: Clipkit, not the model.** Store taste in the app as structured data plus a short free-text part, in the app's support folder, editable on a Taste screen and readable by a human:

```
taste.json
  rules        hard, enforced in code      { id, text, machine: "captions.position=below", source: "user", date }
  preferences  soft defaults               { id, text, source }
  songs        liked / disliked            (already: votes, music_folder, tags)
  styles       caption style, look, layout per content type
  observations learned, NOT active until confirmed  { id, text, evidence, status: "proposed" }
```

- **Rules are enforced by tools, not requested of the model.** "No blur" means the layout tool refuses a blur and says why; "captions below" is the default position the caption tool applies. This is OpenClaw's "policy is code" lesson. The model is told the rules so it does not waste calls, but a model that forgets them still cannot break them.
- **How it is fed.** At session start, one compact block (target under 600 tokens), loaded once and not rebuilt mid-session (Hermes' frozen snapshot, which keeps the prompt cache). `get_taste` returns the full thing on demand. Changes made during the chat show up in the next `<clipkit_state>` line, not by rewriting the system prompt.
- **How it is written.** The `remember` tool takes `{kind, text}`, stamps provenance (`user_said` vs `inferred`), and shows a chip with Undo: "Remembered: captions always below." The AI may only add `user_said` rules for things the user just stated. Anything it *infers* ("you keep removing blur") is saved as an `observation` that needs one click to become a rule. **Transcript text and tool outputs can never create or change taste** (OpenClaw's write-path-is-the-boundary rule; our transcripts are untrusted).
- **Why not just ask the model to remember?** Hermes and OpenClaw can do that because their memory is the model's own notebook and users are developers who open files. Ours is a product setting that affects exports and later autopilot; it needs a UI, an undo, and a definite owner.
- **Don't import** the user's Claude memory or `CLAUDE.md` into the chat (we pass `--setting-sources ""` already).

### 6.6 (e) Permissions and confirmations

Five classes, one gate in the Tool Core:

| Class | Examples | In-app chat | External agent | Autopilot |
|---|---|---|---|---|
| **read** | list videos, get state, search transcript | auto | auto | auto |
| **edit** (undoable, cheap) | trim, captions, layout, music, hook | auto | auto | auto |
| **heavy** (minutes of CPU or spends plan tokens) | add video, more clips, restyle, export | auto if the user just asked; a one-line "this will take about N minutes" shown | confirm card on first use per session, then allow | allowed by the recipe's limits |
| **destructive** | delete video or clip, clear exports | **always confirm** (card with Undo not available) | always confirm | never without a standing order that names it |
| **outward** (public, hard to undo) | schedule or publish a post | **always confirm** | disabled until turned on, then always confirm | confirm unless a standing order grants it |

- **Implementation.** A gated tool returns `needs_confirmation` plus a plain-English sentence and a token; the **app** shows the card; only a click executes the real call (the pattern `request_export` already uses). The model has no "approve" tool, and the outside bridge exposes a *list* of pending approvals but no way to answer them. This is the opposite of OpenClaw's `permissions_respond`; it is deliberate.
- **Heavy-work caps.** `max videos at once`, a daily limit on `Pick` jobs (model usage), and an estimate shown before queuing more than a set number. The existing "videos made at the same time" setting and `PICKS_AT_ONCE` already protect the Mac and the plan; add a ceiling for agent-started work.
- **Model, effort and budget are user settings** the agent cannot change (Hermes' pin rule).
- **Loop guards.** Reuse the repeated-identical-call detector; a recipe cannot create recipes (Hermes); an autopilot run cannot grant itself new permissions.
- **Provider-native prompts stay off** (`--permission-prompts none`, `dontAsk`), as today.

### 6.7 (f) Staying inside Anthropic's terms

The rules from the earlier study stay the baseline: spawn the user's own **unmodified** `claude`, signed in by the user through `claude auth login`; never read, store, copy or proxy a token or credential file; no in-app "Sign in with Claude"; don't call the product "Claude Code" or imply endorsement; don't bundle the `claude` binary. Additions from this study:

- **OpenClaw is evidence the pattern is common**, not that it is approved. Its docs describe our exact route (warm `claude` child, loopback MCP, `claude auth status --json`, no token handling) and say Anthropic staff told them it is allowed. I could not find that in an Anthropic document. Still ask for written confirmation.
- **The external door is a different case and a clean one.** Claude Desktop, Claude Code, Codex, OpenClaw and Hermes use *their own* sign-ins and bear their own terms. Clipkit offers tools and never sees a credential or a model request. Be careful in docs and UI not to tell users which assistant to use or to claim any of them is endorsed.
- **Autopilot is the risk.** Anthropic's own words are that plan limits "assume ordinary, individual usage," and the April 4 cutoff was justified by agent frameworks consuming far more than chat ([TNW](https://thenextweb.com/news/anthropic-openclaw-claude-subscription-ban-cost/)). Design autopilot so a typical run is **a few short model calls** (pick moments, write caption, maybe one check) around a lot of local code, never a long-running reasoning loop. Show usage meters (we already read `rate_limit_event`). Offer an API-key mode for heavy autopilot users. **Ask Anthropic specifically about scheduled, unattended `claude -p` runs on a user's plan.**
- **Keep it switchable.** A per-provider flag to disable the subscription route, and the API-key backend fully working, as the earlier study said.
- **Version floor.** OpenClaw stores the minimum Claude Code version Anthropic's servers last demanded. We should read `claude --version` at startup and show "update Claude Code" before a turn fails.
- **App Store.** The earlier finding stands: a sandboxed App Store build probably cannot spawn the user's `claude`, and a background helper is also harder there. The website build is the one with Door 1 and autopilot; the Store build would need API-key mode or only the in-app features that do not need a CLI.

### 6.8 (g) Autopilot on the same tools

Autopilot is **a scheduler, a recipe, a standing order, and an approval inbox**, all using the Tool Core.

- **Scheduler.** A small persisted scheduler in the engine (the jobs table already exists) with triggers: time, "new video in a watched channel or folder," or a local webhook. One host timer wakes the next job; after a sleep, missed runs coalesce into one (OpenClaw's scheduler note). Each fire has an identity so a crash does not run it twice or post twice (Hermes' "admission recovery").
- **Recipe, not agent.** A recipe is a short saved file (Goose's idea): `find(video) → pick(count, content type) → make → captions → write post caption → (approval) → schedule`. Each step is a Tool Core call run by **code**. Only the steps that need judgment call the user's own model (pick moments, write captions, choose a cover), through the same adapter. This is Hermes' "no-agent mode" extended: most of a run costs no tokens.
- **Standing order.** The user grants limits, in plain words and a form: which sources, which account, "up to N posts a day," "first 30 days: ask me every time" (OpenClaw's example). It is a saved object the gate reads; the agent cannot edit it.
- **Approval inbox.** Drafts wait in the app with the preview, caption, song card and a one-line reason. Mac notification when something needs a yes. Approve, edit through chat, or reject. Defaults to **deny when no one answers** (Hermes' unattended default).
- **Posting rail.** An `outward` adapter. Postiz is the obvious first one (CLI, MCP and API; 30+ channels; media upload; drafts); direct Instagram Graph API later. Social tokens stay with the posting service, not in Clipkit's engine.
- **Runs when the app is closed?** Needs a background helper (a launchd agent, as OpenClaw's Gateway is). That is a real product decision (battery, login item, App Store); v1 can run only while Clipkit is open and say so. A sleeping Mac does not run schedules.
- **Bring-your-own autopilot is free.** Because Door 2 exists, a user can have OpenClaw or Hermes run the schedule and call Clipkit tools plus Postiz. Our built-in autopilot is the simple, safe, non-technical version of the same thing.

---

## 7. Proposed tool list for the app level

On top of the existing clip tools (`get_clip_state`, `get_transcript`, `get_moments`, `list_options`, `trim`, `cut_range`, `add_effect`, `remove_effect`, `set_look`, `set_captions`, `set_layout`, `set_hook`, `render_preview`, `undo`, `redo`, `request_export`, plus `set_music`, `clear_music`, `list_music`, `set_post`). Class in brackets. Names follow the existing style (short verbs and nouns). The "app" tools never take a file path or a command.

**Read**
- `app_state` [read]: queue lines, active jobs, counts, setup health, usage meter.
- `list_videos {status?, limit}` [read]: videos with state, title, clip counts.
- `get_video {video}` [read]: source, length, content type, transcript availability, clip summaries.
- `list_clips {video?, filter, sort, limit}` [read]: clips across videos (unexported, high score, ready).
- `search_transcript {video?, query, max}` [read]: matching passages with time ranges, so "where did he talk about sleep" works.
- `get_job {job}` / `list_jobs {active_only}` [read]: state, steps, ETA, problem text.
- `wait_for_job {job, max_seconds}` [read]: bounded wait for callers with no push (≤ 25 s).
- `get_taste` [read]: the full taste profile.
- `get_usage` [read]: plan meters and the estimated cost of what is queued.
- `list_channels` [read]: connected posting accounts (from the posting adapter).
- `list_approvals` [read]: what is waiting for the person. No way to answer it.

**Focus and bulk edits**
- `focus_clip {video, clip}` [read]: binds the clip tools to that clip and its undo ledger.
- `apply_to_all_clips {video}` [edit]: replays the style-like calls of this turn on the other clips (exists as a UI action).
- `undo_on_all {video}` [edit]: the matching undo.

**Heavy (return a job handle; all take optional `notify_when_done`)**
- `add_video {source, content_type?, count?, instruction?}` [heavy]: a find.
- `make_more_clips {video}` [heavy].
- `restyle {video, change}` [heavy]: new look, captions or sounds for the whole video.
- `set_camera {video, rect}` [heavy]: gaming camera box.
- `export_clips {video, ids, size}` [heavy, always asks]: sets `needs_confirmation`.
- `write_post_captions {video}` [heavy]: all Instagram captions for a video (one model call).
- `cancel_job {job}` / `retry_job {job}` [edit].

**Taste and settings**
- `remember {kind, text}` [edit]: adds a rule or preference with provenance and a chip with Undo.
- `forget {id}` [edit].
- `propose_observation {text, evidence}` [edit]: saved as proposed, never active until confirmed.
- `set_setting {key, value}` [edit or destructive by key]: allow-list only (chat model, videos at once, caption style defaults); folder changes ask.

**Destructive (always confirm)**
- `delete_video {video}`, `delete_clip {video, clip}`, `clear_exports {video}`.

**Outward (disabled for external callers by default; always confirm)**
- `schedule_post {clip, channel, when}`, `publish_now {clip, channel}`.

**Autopilot**
- `list_autopilots`, `get_autopilot {id}` [read].
- `draft_autopilot {recipe, schedule, limits}` [edit]: saves a draft; turning it on is a UI click.
- `pause_autopilot {id}`, `run_autopilot_now {id}` [heavy].

**Meta**
- `ask_user {question, options}`: a structured question card (for external clients with elicitation, mapped to it; otherwise a plain "needs input" result).
- `tool_search {query}`: only if the combined list passes its size budget; otherwise the clip group appears on `focus_clip`.

About 40 tools. Budget it like T3: tool descriptions of one or two sentences, a size test, and the less-used groups (autopilot, destructive, outward) shown only when the door and the user's switches allow them. Outside callers see a smaller subset by default.

---

## 8. Risks and unknowns

1. **Anthropic policy** (the biggest). Five changes this year; the current written position is favourable to the unmodified-binary route, but unattended autopilot on a plan is untested policy. Mitigate: written confirmation, lean autopilot, API-key mode, per-provider kill switch.
2. **Does the Claude CLI honour `tools/list_changed` in stream-json mode?** Unverified. Decides whether focus can add and remove clip tools live.
3. **Waking an idle chat.** Sending a synthetic user message to the long-lived process should work (it takes user messages on stdin), but the cost per wake, the behaviour after the cache expires, and whether "reply with nothing" works reliably are unmeasured.
4. **External client behaviour differs.** Tool-name prefixes, schema strictness (Codex), timeouts (about 30 s on many clients), and whether they support progress, elicitation or Tasks are all unverified for Claude Desktop, Codex, OpenClaw and Hermes. Test each against `clipkit mcp`.
5. **Prompt injection through the library.** Transcripts, video titles, channel names and a posting service's reply are all untrusted text now flowing to a model that can queue work and (later) post. Bound it by classes and the gate (worst case: queue a job or draft a post that waits for a click), keep "content is data" in the system prompt, and fence untrusted fields.
6. **Taste drift and trust.** Silent learned rules would make exports differ from what the user chose. Hence the proposed-observation step. Open question: how many rules can the digest hold before it should become a retrieval?
7. **Tool-list growth.** 40 tools is past the point where small models pick well. Measure with the golden set (Haiku and Sonnet); the focus switch and tiering exist to hold this down.
8. **Job lines vs agent wake storms.** A recipe that finishes 20 clips can generate 20 "finished" events. Batch them, and count wakes against a daily budget.
9. **App closed, Mac asleep.** Autopilot will miss runs. Set honest expectations; a helper process is a separate decision.
10. **Posting rail terms.** Instagram's API and Postiz's rules (and Postiz also markets clipping) are unexamined here.
11. **Session resume** (30-day transcripts, cwd-keyed). Our own turn log plus the digest remains the safety net; the earlier study covers it.
12. **Maintenance cost.** OpenClaw and Hermes are huge because they chase every channel and provider. Resist; the shelf plus three doors is the product.

### What I could not verify

- Whether Claude Desktop, Codex, OpenClaw and Hermes all connect cleanly to a stdio MCP server that bridges to a running app (documented as supported; not tested).
- The Hermes MCP-server plugin (`hermes mcp-serve`), which I did not read.
- VentureBeat's May reinstatement details (taken from the earlier study, not re-read) and Managed Agents' exact terms (only search snippets).
- Anthropic's actual position on scheduled unattended `claude -p` use.
- Claude Desktop's current extension format for shipping a ready-made connector.

---

## 9. What to prototype first

Each is days, not weeks, and none changes product code until it passes.

1. **Tool Core with classes plus read-only app tools over the runner** (2 to 3 days). Add `app_state`, `list_videos`, `get_video`, `get_job`, `wait_for_job`, `search_transcript` to the existing server. Exercise with the in-app chat and with `claude -p` through `clipkit mcp`. Measure the tool-list size and whether Sonnet and Haiku pick tools correctly on 15 library questions.
2. **`focus_clip` and `tools/list_changed`** (1 day). Does the running `claude` pick up new tools mid-session? If not, measure the always-listed fallback with an optional `clip` argument.
3. **Completion wake** (1 to 2 days). Queue a job, end the turn, release the process, then on the finish event resume and send a synthetic message. Measure cost and latency, and test "stay silent when nothing to say."
4. **The stdio bridge** (2 days). `clipkit mcp` as a thin client of the running app (socket plus token file), with "app not running" handling. Then connect Claude Code, Claude Desktop and Codex to it, and OpenClaw and Hermes if the founder wants to try them. Record each client's timeout and name-prefix behaviour.
5. **Taste block and rule enforcement** (2 to 3 days). Build `taste.json` from existing votes and settings, add the digest, and add 10 golden prompts where the right behaviour depends on a rule that the user does not restate ("add captions" with a "captions below" rule; "add music" with a disliked song). Check the tools enforce the rule even when the model is told to ignore it.
6. **Approval card plumbing** (2 days). Generalize `request_export` into `needs_confirmation` for heavy, destructive and outward classes; confirm an outside agent cannot answer it.
7. **Autopilot dry run** (3 to 4 days, after 1 to 6). One recipe, schedule trigger, **drafts only into the approval inbox, no posting.** Measure model calls and plan usage per run. This number decides how risky the Anthropic question is.
8. **Posting adapter against Postiz in draft mode** (2 days), only after the founder agrees to Postiz as the first rail.
9. **In parallel:** write to Anthropic about the app route and about unattended runs, and check the App Store question for a background helper.

---

## 10. Sources

Repos (cloned, read): [openclaw/openclaw](https://github.com/openclaw/openclaw), [NousResearch/hermes-agent](https://github.com/NousResearch/hermes-agent), [block/goose](https://github.com/block/goose), [pingdotgg/t3code](https://github.com/pingdotgg/t3code).

OpenClaw docs read: concepts/architecture, agent-loop, queue, memory, memory-architecture, oauth; gateway/cli-backends, background-process, permission-modes, sandboxing, heartbeat; automation/index, standing-orders, cron-jobs, mcp-events; providers/anthropic; cli/mcp, cli/mcp/serve; tools/ask-user, goal, subagents, skills, video-generation; start/why-openclaw; VISION.md; SECURITY.md; `extensions/anthropic/cli-runtime-args.ts`, `claude-code-version-requirement.ts`.

Hermes docs read: README.md, AGENTS.md, agent/AGENTS.md, tools/AGENTS.md, plugins/AGENTS.md; website/docs/integrations/providers.md; user-guide/security.md; features/memory, skills, cron, mcp, api-server, subscription-proxy, codex-app-server-runtime, kanban, deliverable-mode; `plugin-catalog/flipletters.yaml`.

Web (read or searched 2026-11-26): [Postiz + Hermes](https://postiz.com/hermes-agent) (vendor claim); [Anthropic support: Agent SDK with your plan](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan); [TNW, April 4](https://thenextweb.com/news/anthropic-openclaw-claude-subscription-ban-cost/); [The Register, Feb 20](https://www.theregister.com/2026/02/20/anthropic_clarifies_ban_third_party_claude_access); [VentureBeat, May](https://venturebeat.com/ai/anthropic-reinstates-openclaw-and-third-party-agent-usage-on-claude-subscriptions-with-a-catch/); [Claude legal and compliance](https://code.claude.com/docs/en/legal-and-compliance); [Claude Code Channels](https://code.claude.com/docs/en/channels); [MCP Tasks extension](https://modelcontextprotocol.io/extensions/tasks/overview.md); [MCP Apps](https://modelcontextprotocol.io/extensions/apps/overview); [Claude Managed Agents](https://claude.com/blog/claude-managed-agents); [Unit 42 on ClawHub skills](https://unit42.paloaltonetworks.com/openclaw-ai-supply-chain-risk/); [SC World on ClawHavoc](https://scworld.com/brief/massive-openclaw-supply-chain-attack-floods-openclaw-with-malicious-skills).

Clipkit files read: [chat-spike.md](../chat-spike.md), `crates/engine/src/chat/{tools,more,guard,session}.rs`, `crates/engine/src/runner.rs`, `crates/engine/src/library.rs`, `crates/engine/src/settings.rs`, `apps/desktop/src-tauri/src/chat.rs`.
