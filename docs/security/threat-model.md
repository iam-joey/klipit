# Threat model: Clipkit Cloud, Phase 1

Written 2026-12-31 from `../phase1-plan.md` (the design; the code is being written in parallel). Re-read it when the chat
editor, Instagram posting or payments are added, and once after the lanes are merged. Requirement ids point into
`phase1-requirements.md`.

## What we protect (most important first)

| Asset | Where | Harm if lost |
|---|---|---|
| People's uploads, clips, transcripts (often unreleased material) | R2 `u/<userId>/`, D1 | privacy breach; the end of trust |
| Accounts: emails, password hashes, sessions | D1 | account takeover, reuse of passwords elsewhere |
| Our money: AI, speech, Modal, R2; users' credits | provider accounts, D1 ledger | a large bill overnight; stolen service |
| Keys: Cloudflare, Modal token, R2, Groq, Deepgram, OpenRouter, HMAC, Dodo, email | Workers/Modal secrets, founder's machines | everything above |
| The code (closed source) and deploy rights | GitHub, Cloudflare, Modal | malicious release to every user |
| Availability and the sending/YouTube reputation | all | product down; blocked IPs or domain |

## Who attacks

1. **A signed-up user**, curious or hostile: reads others' work by changing ids and keys; uploads hostile files; farms free
   credits. The most likely attacker.
2. **Anyone on the internet:** credential stuffing, sign-up bots, scanning, denial of service.
3. **A hostile video or link:** a file built to exploit ffmpeg; a title or transcript that instructs the model.
4. **A supply-chain attacker:** a poisoned npm, cargo or pip package, or a yt-dlp release.
5. **Whoever steals the founder's laptop or an admin login** (or a key pasted into a chat, log or commit).

## Where they get in

Browser to Worker (`/api/*`); anyone to `/internal/jobs/:id/events`; anyone to Modal's `start_job`; anyone holding a
presigned URL to R2; files and YouTube content into the engine; transcript text into the models; email links; admin
dashboards; the build (dependencies, images, CI).

Trust boundaries: browser | Worker | D1 and R2 | Modal orchestrator | **the machine parsing a stranger's media** (assume it
can be taken over) | outside AI services.

## Top risks and fixes

Likelihood and impact: H, M, L. In order of what to fix first.

| # | Risk | L | I | Fix | Ids |
|---|---|---|---|---|---|
| R1 | Cross-user access: a job made with another person's upload key; an endpoint that forgets `user_id`. | H | H | ownership lookup in the database, 404 for foreign rows, one data-access module, the isolation suite in CI | X2, I1-I8 |
| R2 | A hostile file takes over an ffmpeg/yt-dlp machine that holds bucket-wide keys, AI keys and the events secret. | M | H | no secrets and no network on parsing steps, one container per job, presigned or prefix-scoped access, probe first | X4, E1-E6, U4 |
| R3 | Events forged or replayed: signature covers no job id or time; one secret for all jobs. Gives false "done", charges to others, free refunds. | M | H | sign job id and time, state machine, idempotency, bounded values; keep the secret only in the orchestrator | X1, H1-H5 |
| R4 | Free work: cancel after clips arrive; a long video declared as short; parallel job starts that all pass the balance check; repeated `done`. | H | M | charge what was used once a clip is delivered; the engine refuses more than was paid for; one-statement holds; unique ledger keys | X3, X6, M1-M5, M8 |
| R5 | Bill shock: sign-up farming, huge or looping jobs, a stolen AI key. | H | M | verify before credits, Turnstile, limits, per-job and daily caps, provider spend limits, kill switch | A8, A11-A12, M6, AI3, S4 |
| R6 | Weak password storage: PBKDF2 at the Workers cap, or a setting that only works locally. | M | H | scrypt or argon2id with OWASP settings; try on a deployed preview | A1 |
| R7 | SSRF or local file read through a "video link" or a playlist file. | M | H | YouTube ids only, canonical URL, yt-dlp extractor limit, ffmpeg protocol and format whitelist | U7, U4, E4, E5 |
| R8 | Account takeover: stuffing, reset-token leak, session theft, XSS, CSRF. | M | H | rate limits, Turnstile, token rules, cookie flags, one origin, CSP, Origin check | A2-A11, W1-W6, X5 |
| R9 | Leaked secret: commit, log, bundle, error message, screenshot. | M | H | secrets stores only, scanner, separate keys per environment, rotation plan | S1-S5, L1 |
| R10 | Stolen admin login: full access to data, code and money. | L | H | 2FA everywhere, registrar lock, few tokens, narrow scopes | A13, DEP3 |
| R11 | Test hooks or the dummy Turnstile token reach production. | L | H | gated twice (flag and localhost), a production check | T1 |
| R12 | Prompt injection: transcript makes the model produce wrong or hostile titles now; with chat tools later, actions. | H | L now, H later | no tools when picking, schema and bounds, text never becomes a command; per-user tools with confirmation later | AI1-AI4, W5 |
| R13 | Data kept or lost: deleted accounts keep files; a database restore brings them back; no R2 versioning. | M | M | deletion queue and retention rules; deletion list re-applied after a restore; exports and bucket locks | DEL1, U6, `server-hardening.md` |
| R14 | Poisoned dependency or tool release. | L | H | lockfiles, pinned hashes, audit, few dependencies, update yt-dlp by a reviewed image build | DEP1-DEP3, E6 |
| R15 | Denial of service or one user taking the whole queue. | M | M | per-user running and queued caps, global cap, Cloudflare WAF, fair admission | U5, CF2, load test |
| R16 | Abuse of the service: others' or illegal content uploaded. | M | M | terms, private links only, a takedown contact, delete and disable on report | DEL2 |

## Accepted for Phase 1 (write down, revisit)

- Presigned URLs cannot be revoked: whoever is sent one can use it until it expires (at most 1 h).
- ffmpeg is a large C program; we limit what a break-in there can reach rather than trust it.
- Audio and transcripts go to Groq, Deepgram and OpenRouter's model providers.
- No per-object encryption beyond Cloudflare's at rest: a stolen Cloudflare admin login reads everything.
- The beta is invite-only; several risks (R5, R16) grow the day sign-up opens.

## Already in the current code (`main`), for reference

The self-hosted gateway (`crates/cloud`) hashes with argon2id, stores only session hashes, keeps each person in their own
worker process and refuses private addresses for links; `docs/SECURITY-REVIEW.md` covers the engine's handling of hostile
files and model text. Keep those protections when the engine is split into `clipkit-step`: the ffmpeg protocol whitelist,
`ensure_link` and `--` before the URL, key confinement, and the secret scrub before starting programs.
