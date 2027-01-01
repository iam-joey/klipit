# Faceless videos made from scratch: what Klipit should build, and what the rules now are

Researched 2026-12-01. Nothing in the repo was changed except this file (not committed). No code was run; this is desk research.
How it was researched: the session's web-search tool was down, so every source below was reached by fetching the page directly
(official help centers, pricing pages, GitHub) plus a search-engine results page for leads. Anything I could not fetch today
and am stating from memory carries the label **[Unverified]**.

Evidence labels, following the house style of `instagram-posting-in-app.md`:
**[Official]** = the platform's own current policy/pricing page, read today. **[Vendor]** = a company selling a related product
wrote it; useful for landscape and prices, biased for quality claims. **[User reports]** = creators or press describing their
own experience. **[Inferred]** = my reading. **[Unverified]** = from memory, check before relying on it.

Words used once and explained: **faceless video** = a video with no person on camera; the voice and pictures carry it.
**Ken Burns** = the documentary trick of slowly zooming and panning a still photo so it feels alive. **Shorts / Reels** =
the vertical under-90-second feeds on YouTube, Instagram and TikTok. **Demonetized** = a channel is kicked out of the ad-money
program. **TTS** = text-to-speech, a computer voice reading a script. **BYO** = "bring your own", the user's own key or
subscription. **RPM** = revenue per thousand views. **AI slop** = mass-produced low-effort AI content that platforms are
now fighting. **C2PA / Content Credentials** = a hidden watermark inside media files that tells platforms it was AI-made.

---

## Plain summary (10 lines)

1. Faceless video is alive but the free lunch is over. YouTube's July 15, 2025 policy change (renamed "inauthentic content")
   demonetizes mass-produced template videos, Instagram made repost-only accounts unrecommendable platform-wide on
   April 30, 2026, and YouTube is now testing asking viewers to rate videos as "AI slop" [Official; User reports, 2026].
2. The formats that still get views are the ones with a human decision visible in them: a researched script, a distinct
   voice, a niche with a point of view. The formats that died are pure template spam: identical slideshows, scraped text
   read by a robot, unchanged reposts [Official; Vendor consensus 2026].
3. Best view-per-effort right now, from every 2026 source I read: short **stories and explainers over AI images with the
   Ken Burns move** (scary stories, history "what if", psychology facts, stoicism), **quiz/would-you-rather text formats**,
   and **stories over gameplay** for gaming audiences. Fully-AI-video formats get the biggest single-video spikes but cost
   real money per video and are the first in line for labeling fights.
4. Rules Klipit must design around: realistic AI video/audio must be labeled on all three platforms; **animated and clearly
   non-realistic visuals don't need a label on YouTube** [Official] — that is a structural advantage for the image-slideshow
   and animation formats and a reason to treat fully photoreal AI video as the premium, riskier tier.
5. Money reality: Shorts/Reels ad pay is cents per thousand views; the articles that share numbers say $90–400 per million
   [Vendor]. Faceless channels earn mostly through volume plus sponsors/affiliates, not ads. Klipit should promise posts,
   followers and consistency — not ad riches.
6. Cost per finished 30–60 s video: **$0.00** with local voice (Kokoro) + stock/free images + bundled tools; **$0.3–0.7**
   with a premium cloud voice and AI-generated images; **$3–5** with fully AI-generated video clips (Gemini Omni Flash at
   ~$0.07/second at 720p) plus voice and music. That last price is why "BYO Gemini key" must be an opt-in, not the default.
7. Klipit's existing parts cover the expensive back half of the pipeline for free: word-synced captions (33 styles), cover
   maker, post-caption writer, ffmpeg export and (in build) Instagram posting. The new parts needed are the front half:
   idea→script→voice→visuals→slideshow timeline.
8. The "bring your own AI" model covers the front half better than any competitor: the user's Claude Code or Codex
   subscription writes scripts, picks images per beat and writes the post caption at $0 marginal cost. What cannot be done
   by subscription and needs a paid key: premium voices (ElevenLabs), image generation (Nano Banana / GPT-Image / Seedream)
   and video-clip generation (Gemini Omni Flash). Local models (Kokoro voice, and slowly, FLUX images) cover the $0 tier.
9. Competitors are a sea of $15–30/month web tools with credit systems (InVideo, Fliki, OpusClip, AutoShorts, Faceless.video,
   ShortX, ShortAI, Kineclip, Eliro, ShortsFaceless…) plus one serious open-source project (MoneyPrinterTurbo, 147k stars,
   MIT, topic→video with BYO keys). All of them are cloud-rendered and credit-metered; none is self-contained on a Mac, and
   none has Klipit's caption engine. Their shared weakness, by their own admission, is sameness — exactly what the 2025–2026
   platform rules now punish.
10. Recommendation: build **v1 as "type an idea, get a finished 9:16 story video"** — script by subscription, voice local
    (Kokoro) with BYO cloud voice, visuals stock-or-AI-images with the Ken Burns move, captions/covers/post-text from the
    existing engine. Three formats first: scary/AI stories, history "what if", and facts/stoicism; the quiz format as a
    captions-only bonus; stories-over-gameplay as the bridge from Klipit's gaming core. Fully AI-video clips later, behind
    a BYO Gemini key and a labeling flow that is on by default.

---

## 1. Formats that work now (late 2025–2026)

Ground truth first, then the format list. Three pieces of context every format lives under:

- **The crackdown.** July 15, 2025: YouTube renamed "repetitious content" to **"inauthentic content"** and says monetization
  requires content that is original and authentic, "not mass-produced, generic, repetitive, or manipulative". Examples it
  lists as not monetizable: "image slideshows, templated storylines, or scrolling text with minimal or no narrative,
  commentary, or educational value" and "AI-generated content made with generic or unoriginal templates giving the
  impression of mass production" [Official: support.google.com/youtube/answer/1311392, read 2026-12-01].
- **The flood.** A Kapwing study found ~21% of the first 500 videos recommended to a new YouTube account were classifiable
  AI slop, and more than 40% of YouTube Shorts recommended to kids in a 15-minute session were low-quality AI content
  [User reports/press: Digital Trends via Yahoo Tech, June 18, 2026]. YouTube's response per the same reporting: testing a
  mobile pop-up asking viewers to rate how much a video feels like AI slop (March 2026), and tweaking ranking toward videos
  with real human faces — hurting even human-made faceless channels [User reports, June 2026].
- **Instagram's turn.** April 30, 2026: Adam Mosseri announced that accounts whose posts over the past month are mostly
  content they did not create or did not "meaningfully transform" are no longer shown to non-followers — platform-wide, not
  just Reels. Crediting the creator, watermarks and minor crops do not count as transformation [User reports/press:
  PetaPixel, Apr 30, 2026, quoting Mosseri; Tubefilter same day]. In practice this targets aggregators and reposters; an
  original faceless video you generated and narrated yourself is your own content, not a repost [Inferred].

So the question per format is no longer "can it be mass-produced?" but "does it clear the originality bar?" Below, each
format gets: what it is, example accounts, rough views, difficulty, and money.

### The format list

| Format | Example accounts | Rough view level (2026) | Effort to make | Can it earn? |
|---|---|---|---|---|
| **Reddit/AI stories over gameplay** | Archetype: TTS reads Reddit or AI-written revenge/AITA stories over GTA/Minecraft parkour/Satisfactory footage; thousands of these channels existed 2023–2025, e.g. the channels the r/youtubers demonetization threads are about. Specific channel names [Unverified] | Was one of the biggest formats on YouTube; in 2025–26 it is the format most demonetized under the new policy. A Minecraft gameplay channel (own recorded gameplay, own voice, 60+ days of appeals) posted publicly that it was removed from the Partner Program for "inauthentic content" (Nov 2026) [User reports: x.com/AbdulBa57758697; r/youtubers] | Very low with a tool; that is the problem | Yes historically (high watch time); now high-risk on YouTube. Safer as an Instagram/TikTok-only play with original stories [Inferred] |
| **Scary stories / urban legends (60-s horror)** | Archetype: dark AI images, slow deliberate narration, one twist per short. Vendor lists it as a still-working 2026 Shorts niche at $130–280 per 1M views [Vendor: eliro.pro, May 2026]. Named channels [Unverified] | Consistently high engagement on Shorts [Vendor] | Low–medium: tight scripts, atmosphere images | Yes; engagement-driven. Also sponsor-friendly to horror/game advertisers [Vendor] |
| **History / "what if" stories** | Big faceless channels like RealLifeLore (geography/history explainers, millions of subs) prove the ceiling; the Shorts version is narrated AI-image stories [Unverified for current view counts] | $120–250 per 1M views per vendor data; alternate-history hooks travel well [Vendor: eliro.pro, May 2026] | Medium: facts must be right; research is the creative input | Yes, long shelf life, good RPM |
| **Facts and top-10 lists** | The most saturated generic faceless format; every vendor guide says the generic version is dead and the specific version ("psychology of negotiation for introverts") still grows [Vendor: kineclip.com, Oct 2026; korpi.ai] | $150–350 per 1M for psychology facts [Vendor: eliro.pro] | Very low mechanically; the angle is everything | Yes if the niche is specific [Vendor] |
| **Motivational / stoicism over stock or AI footage** | Still working specifically for **stoic philosophy** with a quote→context→modern-application structure; generic motivation is saturated [Vendor: kineclip, eliro.pro] | $120–220 per 1M [Vendor: eliro.pro] | Very low | Yes; self-improvement advertisers pay [Vendor] |
| **Stick-figure / 2D animated explainers** | Long-running faceless format (whiteboard/animation explainers). Under YouTube's own examples, original animation with a real narrative is fine — "AI-generated or altered animation of a missile in a fully animated video" needs no label; template-animated sameness is what fails [Official: answer/14328491 + 1311392] | Solid, evergreen, slower to grow than shock formats [Inferred] | Medium–high; animation is the priciest tier of faceless unless templated (and templating is now punished) | Yes; strong for education/business RPM |
| **AI-image slideshows with voice-over (Ken Burns)** | The workhorse format of 2024–26 faceless channels; it is exactly what Faceless.video, AutoShorts, MoneyPrinterTurbo etc. ship by default [Vendor: shortsfaceless.com comparison, Feb 2026; MoneyPrinterTurbo README] | The single most common output of every tool below; works when narration and pacing are good, demonetized when it's 10 near-identical template videos in a row [Official policy + Vendor consensus] | Lowest of all — voice + images + Ken Burns | Yes with variation; this is the core of the market [Inferred] |
| **Fully AI-generated video clips (Veo/Omni/Sora/Kling/Hailuo/Runway)** | The 2026 hype tier: "AI ASMR glass fruit", "talking animals", cryptid vlogs, impossible-satisfying processes — Kineclip sells 40+ such viral templates by name [Vendor: kineclip.com]. Views can spike to 10–100M on satisfying-process videos [Vendor: eliro.pro] | Biggest single-video spikes; also the format the platforms label most aggressively (photorealistic = label required) [Official] | Low effort per video, high cost per second (see §5) | Yes, but disclosure is mandatory and the "AI slop" stigma is strongest here [Official + Inferred] |
| **"Would you rather" / quizzes** | Text-on-screen choice formats; a staple of TikTok/Reels engagement bait. Named big accounts [Unverified] | High comment/engagement rates; views depend on hook; very cheap to make [Inferred + Vendor category guides] | Trivially low — text + countdown + music | Weak for ads (low watch time per view), decent for follower growth [Inferred] |
| **Kids' animation** | AI-generated knock-off kids content boomed 2024–26; press found 40%+ of Shorts served to kids in a test were low-quality AI [User reports: Digital Trends via Yahoo, June 2026] | Views can be enormous (kids rewatch), but… | Low cost, high risk | **Danger zone**: YouTube has explicit quality principles for "made for kids" content and suspends channels with a "strong focus on low-quality" kids content from the Partner Program; low-quality kids videos get limited or no ad earnings [Official: answer/1311392 kids section]. Avoid in v1 [Inferred] |
| **Text-on-screen stories** (silent captions-only) | POV/status text stories with trending audio; TikTok-native | Good reach on TikTok specifically; weaker on YouTube where "scrolling text with minimal narrative" is named as non-monetizable [Official] | Lowest | On YouTube, named in the policy as a failing pattern when it has no narrative; keep it narrative-led [Official + Inferred] |
| **Finance and tech explainers** | Highest RPM faceless niches: finance $250–400 per 1M, tech/AI $180–320 [Vendor: eliro.pro, May 2026] | Strong, evergreen, advertiser-premium | Medium: accuracy and a real angle | Yes — the best-paid faceless RPMs, but note YouTube bans **AI personas giving financial/legal/health advice** [Official: AI Personas Related to Sensitive Topics] |
| **Meme compilations** | Aggregator-style by nature | Reachable but squarely in Instagram's aggregator crosshairs (Apr 2026) and YouTube's reused-content rules [Official/press] | Low | High risk on both platforms; only works with clear editorial framing/permissions [Inferred] |

One more 2026 note: YouTube Shorts monetization for new channels needs 1,000 subscribers + 10M Shorts views in 90 days
(the Shorts-only path, no long-form watch hours) [Vendor: eliro.pro — matches my memory of the program, but treat numbers
as indicative]. Several vendor guides report 6–12 months of steady posting to reach money, with early payouts in the tens
to low hundreds of dollars per month [Vendor: clipdocker.com, July 2026, citing creator roundups].

---

## 2. Platform rules (read on the platforms' own pages today)

### YouTube

1. **Inauthentic content** (the monetization gate). Update of July 15, 2025: "repetitious content" renamed and clarified to
   include "repetitive or mass-produced" content; "there is no change to our reused content policy which reviews content
   like commentary, clips, compilations, and reaction videos." What's allowed: same intro/outro with different bodies;
   similar series content with distinct storylines; AI tools used to deliver a unique, well-researched narrative ("using AI
   to visualize a unique character and narrative you invented"). What's not: interchangeable videos, templated storylines,
   image slideshows with minimal narrative, generic-template AI content, emotionally manipulative formula videos,
   unrelated stitched AI clips [Official: support.google.com/youtube/answer/1311392, read 2026-12-01].
2. **AI disclosure rules.** Creators must disclose GenAI content that "seems realistic": real people doing things they
   didn't, altered real events/places, realistic scenes that didn't occur, AI music as the main focus. **Not required for
   non-realistic content** ("someone riding a unicorn"), **gameplay footage**, caption creation, voice repair, beauty
   filters, backdrops, idea/script/thumbnail generation help. Labels: on the player for photorealistic or music content;
   in the expanded description for animated/non-photorealistic AI content. Automatic labeling happens for content with
   C2PA metadata or detected by YouTube's systems; disclosure itself "won't limit a video's audience or impact its
   eligibility to earn money"; repeated non-disclosure risks label application, removal, or Partner Program suspension
   [Official: support.google.com/youtube/answer/14328491, read 2026-12-01].
3. **AI personas on sensitive topics.** Channels using AI personas as fake experts on health, legal, finance or politics
   cannot monetize [Official: same policy page].
4. **Kids content.** Explicit "quality principles for kids and family content"; channels focused on low-quality kids
   content can be suspended from the program; individual videos get limited or no ad earnings [Official].
5. **What this means for Klipit** [Inferred]: scary stories and "what if" histories over stylized AI images are
   non-photorealistic narration formats — no label required, though a label option is still wise; fully AI **video** clips
   of realistic scenes need the label; the app should write distinct scripts per video (never one template spun 100 times),
   and should never let users generate an AI "expert" for finance/health advice.

### Instagram (Meta)

1. **Originality / aggregators.** April 30, 2026, Mosseri: accounts that mostly post others' untransformed content lose
   recommendation eligibility (Explore/Reels surfaces) — evaluated over the account's recent month, platform-wide (photos,
   carousels, Reels). "Simply crediting the original creator or adding superficial edits will not meet the threshold";
   watermark-level edits don't count. Remedy paths: remix/commentary, the repost button, collab posts. Account Status tool
   shows your standing with an appeal path [User reports/press: PetaPixel Apr 30, 2026; hisanali.com; coruzant.com summaries
   of the same announcement — the announcement itself is Mosseri's Instagram video].
2. **AI Info labels.** Meta labels AI-generated content with "AI Info" when it detects industry-standard AI indicators
   (C2PA) or when the uploader discloses it; labeling began May 2024; the policy page reports labeling at scale (e.g. 220M+
   Instagram reels with label views in an Oct 2024 sample period) [Official: transparency.meta.com
   "Labeling AI Content", updated Feb 19, 2025]. Meta's requirement focuses on photorealistic video and realistic-sounding
   audio [Vendor summary of Meta's rule: scenemixer.com, fetched via search; treat the exact trigger list as vendor
   paraphrase].
3. **What this means for Klipit** [Inferred]: videos the user generated and narrated themselves are original content, not
   reposts — Klipit's whole output model is on the right side of the April 2026 rule. The founder's existing gaming/podcast
   pages get repost-risk only if they fill up with other people's clips; the app could show a monthly "originality mix"
   hint. Klipit's Instagram posting API can already attach an AI-content label per `instagram-posting-in-app.md` §8.

### TikTok

TikTok requires creators to label AI-generated content that shows realistic people, scenes or voices (AIGC label at post
time), auto-detects synthetic media via Content Credentials (C2PA), and applies a penalty ladder (reduced reach → removal)
for undisclosed realistic synthetic media; text-only workflows like scriptwriting are exempt [Vendor: storrito.com, 2026;
auditsocials.com, 2026; blog.hootsuite.com — all consistent paraphrases of TikTok's published synthetic-media policy; the
official support.tiktok.com page did not load today, so treat the exact penalty tiers as vendor-reported, not official].
TikTok's Creativity Program pays only on **original** content over 1 minute [Unverified from memory; check before relying].

---

## 3. The pipeline, step by step, with options and prices

Prices below were read on the vendor's own pricing pages today (2026-12-01) unless labeled otherwise. "Per video" assumes
a 45-second script (~110 words, ~700–800 characters of speech).

### Step 1 — Idea
- What it is: pick a topic that is rising, not saturated. Sources: Reddit/rising topics, Google Trends, the user's own niche.
- **Subscription covers it.** Claude Code/Codex can search and propose topics with hooks. Zero extra cost.
- Vendors sell this as "trending topic" automation [Vendor: kineclip.com blog].

### Step 2 — Script
- **Subscription covers it.** This is the step where "bring your own AI" beats every $20/month competitor: the user's
  Claude Code or Codex subscription writes hooks, scripts and beat sheets at no marginal cost.
- Cloud LLM APIs for comparison: OpenAI GPT-5.4-mini $0.75/$4.50 per 1M tokens; a full script costs well under a cent
  [Official: platform.openai.com/docs/pricing, read today]. Gemini 3.5 Flash-Lite $0.30/$2.50 [Official:
  ai.google.dev/gemini-api/docs/pricing]. So even BYO-key scripting is ~$0.01/video if the subscription isn't used.
- The differentiator per all 2026 sources is a **specific angle**, not a template [Vendor consensus: kineclip, korpi, eliro].

### Step 3 — Voice-over
| Option | Price per 45-s script | Quality | Notes |
|---|---|---|---|
| **Kokoro-82M, local** (Apache-2.0, 82M params, 8 languages, 54 voices) | **$0.00** | Good; among the best open voices for short narration; 13.9M downloads/month on HF | Runs on Apple Silicon; served-over-API market rate is <$1 per 1M characters, so local is effectively free [Official: huggingface.co/hexgrad/Kokoro-82M, read today] |
| **Piper, local** (MIT) | $0.00 | Serviceable but noticeably robotic for hero narration [User reports/general reputation; Unverified on 2026 state] | Extremely fast even on old CPUs; fine for draft previews |
| **Edge TTS (Microsoft voices, unofficial free API)** | $0.00 | Good | Grey area: free consumer endpoint used by MoneyPrinterTurbo and many tools; no commercial license → **do not ship as Klipit's default** [Inferred from its use in github.com/harry0703/MoneyPrinterTurbo] |
| **OpenAI TTS API** (tts-1 / tts-1-hd; gpt-4o-mini-tts) | tts-1 $15 per 1M characters → **~$0.012** per script; gpt-4o-mini-tts ≈ text tokens $0.60/1M + audio out $12/1M → still ~1–3 cents | Good, natural, stable | BYO OpenAI key; cheap enough to be the "nice default" [Official: platform.openai.com/docs/pricing] |
| **ElevenLabs API** | Multilingual v2 ≈ 1 credit/char; Creator plan $22/mo ≈ 121k credits → **~$0.11–0.18** per script; extra minutes ~$0.17–0.20 | The premium standard; Eleven v4 is "most emotive" | BYO key; Flash/Turbo models cost half [Official: elevenlabs.io/pricing, read today — Black Friday prices shown; regular prices from the same page's FAQ] |
| **Fliki/InVideo bundled voices** | Inside subscription credits | Included with the tool | Only relevant as competitor comparison |

**Voice recommendation** [Inferred]: ship Kokoro locally as the free default, OpenAI TTS or ElevenLabs as the BYO upgrade,
Piper never heard by users except as instant draft.

### Step 4 — Visuals
| Option | Price for ~8–10 images (45 s at ~4–5 s per image) | Notes |
|---|---|---|
| **Stock photos/video (Pexels, Pixabay, Coverr)** | **$0.00** (free APIs) | What MoneyPrinterTurbo uses by default [Official repo README]; Storyblocks is the paid upgrade ($20–30/mo [Unverified from memory]) |
| **AI images, cloud** | Nano Banana / GPT-Image-2-class: **$0.03–0.08 per image → ~$0.30–0.70 per video** [Vendor: APIXO claims $0.014/image for Seedream via its platform; OpenAI gpt-image-2 output $30/1M tokens — a 1024px image is a few thousand output tokens → roughly $0.10–0.15; gpt-image-2.6 tiers similar [Official pricing page + Vendor sponsor claims]] | Best quality/consistency; BYO key. OpenAI's own calculator exists for exactly this [Official] |
| **AI images, local on Apple Silicon** (FLUX.1-dev / SDXL via Draw Things or mflux) | $0.00 | **Slow: tens of seconds to a few minutes per image** on M-series machines, model is multi-GB [User reports/general Mac-diffusion experience; Unverified on exact 2026 timings] — fine for a batch of 8 overnight, painful interactively |
| **AI video clips, cloud (Gemini Omni 1.2 Flash)** | 3–15 s clips with native audio; **~$0.07/second at 720p → 45 s ≈ $3.15; $0.023/s at 360p; $0.104/s at 1080p** | 9:16 supported directly, six reference images for character consistency, conversational editing/extension [Official: ai.google.dev pricing + omni docs, read today]. Veo 3.1 Preview in the Gemini API was **shut down October 22, 2026** — migrate to Omni Flash or the Enterprise path [Official deprecation note] |
| **AI video clips, cloud (others)** | MiniMax H3 ~¥0.09–0.15/second (~$0.01–0.02/s at 768p–2K) via sponsor platforms — suspiciously cheap [Vendor: sponsor blurbs on MoneyPrinterTurbo README]; Kling 3 / Seedance 2.5 / Runway available inside InVideo/Fliki credit systems [Official: their pricing pages] | The Chinese-model resellers are cheap but the licenses and stability are unvetted [Inferred] |
| **Sora 2 API** | Was $0.10/s (720p) to $0.30–0.70/s (Pro 1080p); **OpenAI shut the Sora API down September 24, 2026** (app earlier, April 2026) [Vendor consensus: costgoat.com, framesurfer.com, eesel.ai — consistent across four trackers] | Do not build on it |

### Step 5 — Captions
- **Already built and better than competitors**: `packages/captions` — 33 styles, 9 word animations, face-aware placement,
  hook titles, end cards, word-synced reveal/pop/light-up modes (read in the repo today). Zero marginal cost. This is
  Klipit's structural advantage over every web tool whose captions are one template family [Inferred].

### Step 6 — Music / sound
- Bundled is best: the repo already plans a CC0 kit (see `video-skills.md` §7: Barty-Bart's 103 CC0 sounds, ghost-editor's
  27 CC0 reaction sounds) — $0.00, clean licenses.
- Generative music: ElevenLabs Music ≈ 900 credits/minute (≈ $0.16/min at Creator rates) [Official: elevenlabs.io/pricing
  FAQ, read today]; Suno ~$10/mo Pro tier [Unverified from memory]. Suno-style tracks also raise the "AI music as main
  focus" disclosure case on YouTube [Official], so background-only use is the safe lane [Inferred].

### Step 7 — Assembly and export
- **Already built**: the Rust engine's ffmpeg export, effects (zoom, push-in, shake, flash, whip — the Ken Burns move is
  the same machinery), 9:16/1:1/4:5 sizes, looks, and QA. New need for faceless: a **slideshow timeline** (image beats +
  voice + music + captions), which is a new `Part`/timeline mode rather than a new renderer [Inferred from the repo's shape].

### Step 8 — Cover and post caption
- **Already built**: `cover.ts` (cover maker), the post-caption/hashtag writer, and Instagram posting (in build) with an
  AI-content label switch. The subscription writes the post text for free.

---

## 4. Competitors

Prices read on vendor pages today unless marked. Complaints are from reviews/Reddit knowledge unless marked [User reports].

**Cloud, credit-metered, topic→video:**
- **InVideo AI** (invideo.io/pricing, read today): Basic 190 credits/mo (≈76 Nano Banana Pro images or 7 Seedance 2 fast
  videos), Pro 1,000 credits/mo (400 images or 26 Seedance videos; Seedance 2.5 1080p + Seedance 2.0 4K access), Ultra
  3,000 ($80/mo renews). Ships frontier models (Seedance, MiniMax H3, Omni Flash, Veo 3.1, Kling 4, Wan 3) plus a real
  timeline editor. Complaints over the years: credits drain fast, unused credits don't roll over, generation inconsistency
  [User reports; their own FAQ confirms no rollover — Official].
- **Fliki** (fliki.ai/pricing, read today): Free 3 credits/mo, Standard 180 credits/mo (≈60 one-minute videos; 1080p), Premium
  600 credits/mo + API. ~0.5 credits/min with stock footage; AI video clips and avatars consume much more. 14M users claimed.
  Historically $28/mo Standard [Unverified]. Complaints: stock look, credit re-charging on edits [User reports; credit FAQ
  confirms re-charging on reprocessing — Official].
- **OpusClip** (opus.pro/pricing, read today): Free / Starter $15/mo / Pro $29/mo / Business custom. Not a faceless maker —
  a clipper — but it has crossed into this space: AI voice-over (20/day), **AI video B-roll "powered by Agent Opus"**,
  AI sound effects, dubbing, and a "23 faceless YouTube niches in 2026" playbook (opus.pro/blog). It posts to Shorts,
  TikTok, Reels, LinkedIn, X. This is the closest big competitor to Klipit's home turf, and it is expanding toward
  generation, not just clipping [Official pricing page + Vendor blog].
- **AutoShorts.ai**: fully automated series ("set and forget" daily posts to TikTok/YouTube); vendor comparisons say its
  weakness is minimal creative control, reused templates, generic pacing [Vendor: shortsfaceless.com comparison, Feb 2026].
  ~$15–39/mo tier range [Unverified from memory].
- **Faceless.video**: stock-based, Reddit-story and AI-story modes, integrated scheduling; same comparison calls it
  beginner-friendly but visually generic and mechanically paced [Vendor, Feb 2026]. ~$19–49/mo [Unverified].
- **ShortX, ShortAI, ShortsFaceless, Kineclip, Eliro, ClipDocker**: the 2026 wave of faceless SaaS, $19–30/mo-ish, all
  competing on retention-structured output rather than raw volume [Vendor blogs fetched today; their own pricing pages
  claim plans "from $19/mo" (Kineclip)].
- **Pictory, Creatify, Vidnoz, Hedra, CapCut**: Pictory = blog/long-text to video with stock (from ~$19/mo) [Unverified];
  Creatify = AI avatars/UGC-style ads (~$49/mo) [Unverified]; Vidnoz = free-tier avatar/TTS video (~$-cheap) [Unverified];
  Hedra = character/avator music-video style clips, strong at lip-synced characters [Unverified]; CapCut = free editor with
  AI caption/B-roll tools inside, template-driven [User reports]. None is self-contained, none is BYO-first, and CapCut is
  the free ceiling most casual creators compare against.

**Open source:**
- **MoneyPrinterTurbo** (github.com/harry0703/MoneyPrinterTurbo, read today): 147k stars, MIT, Python. Topic → script → TTS →
  stock or AI-video visuals → subtitles → music → ffmpeg render, with WebUI/API/CLI/desktop (has an Apple Silicon desktop
  build). BYO everything: OpenAI/Anthropic/Gemini/DeepSeek/… keys, Pexels/Pixabay stock, ElevenLabs **or free Edge TTS or
  local Kokoro**, local Whisper, Whisper word-timed subtitles, optional AI video via MiniMax H3/Seedance/Kling/useapi.net
  (including "use your own Google/Kling subscription" bridges), one-click posting to TikTok/Instagram/YouTube Shorts.
  This is the serious open-source competitor to a Klipit faceless feature, and it validates the BYO model. Its weaknesses
  vs Klipit: a generic Streamlit UI, generic caption animations, no moment-picking taste, cloud/Python stack rather than a
  polished Mac app, and quality-plateau output that the 2026 policies punish [Official README + Inferred].
- **ShortGPT** (github.com/RayVentura/ShortGPT): the 2023 pioneer of "money printer" scripts; largely inactive since
  ~2024 [Unverified from memory; check the repo before repeating].

**The gap Klipit can own** [Inferred]: every competitor is (a) cloud-rendered with credits, (b) template-y by construction,
(c) captioned with one look, (d) not on the Mac App Store, (e) not bundled/self-contained, and (f) none runs the user's own
AI subscription as the brain. MoneyPrinterTurbo has the BYO spirit but no product polish and no caption engine.

---

## 5. Cost per 30–60 s video (worked estimates)

Assumptions: 45 s runtime, ~700–800 characters of narration, 8–10 images for slideshow formats, 4×10 s clips for the video
format, music from the bundled CC0 kit unless noted. "Subscription" rows cost $0 marginal because the user already pays
for Claude Code/Codex.

| Pipeline | Voice | Visuals | Music | Cash per video | Quality tier |
|---|---|---|---|---|---|
| **A. Fully local/free** | Kokoro local ($0) | Stock (Pexels/Pixabay, $0) + Ken Burns (ffmpeg, $0) | Bundled CC0 | **$0.00** | Solid, "classic faceless" look; the volume tier |
| **B. Local voice + AI images** | Kokoro local ($0) | 8–10 AI images via BYO key ($0.30–0.70) | Bundled CC0 | **$0.30–0.70** | Distinct visuals per video; the recommended default |
| **C. Cloud voice + AI images + AI music** | OpenAI TTS ($0.01–0.03) or ElevenLabs ($0.11–0.18) | AI images ($0.30–0.70) | ElevenLabs Music ($0.16/min → ~$0.12) | **$0.4–1.0** (OpenAI voice) / **$0.6–1.3** (Eleven) | Premium-sounding, still cheap |
| **D. Fully AI video clips** | ElevenLabs ($0.11–0.18) | Gemini Omni Flash 720p: 45 s × $0.07 = $3.15 (360p: $1.04; 1080p: $4.68) | $0.12 | **$3.4–5.0** per video at 720p–1080p | The hype tier; required label on realistic output |

Comparators for the same video: one day of InVideo Pro is roughly 26 Seedance videos inside 1,000 credits ($29/mo → ~$1.1
per video-equivalent but capped monthly) [Official pricing page]; AutoShorts/Faceless.video-style subscriptions amortize
similarly [Vendor]. Klipit at tier B/C is cheaper per video than every subscription competitor and, unlike them, has no
monthly floor beyond what the user already pays [Inferred].

---

## 6. Fit with Klipit: what to build first

### Which formats, and why

Constraints from the product's shape: bring-your-own AI, self-contained (bundled binaries), open-source, Mac App Store,
and the already-built parts (captions, covers, post text, ffmpeg, Instagram posting, gaming/podcast moment-picking). The
founder also runs gaming and podcast pages and wants follower growth, not just AdSense.

**Format 1 — AI-image story videos (Ken Burns), in three flavors: scary/AI stories, history "what-if", facts/stoicism.**
- Why: cheapest quality tier that platforms reward (narrative + distinct visuals), no label required for stylized imagery
  [Official], the whole back half of the pipeline already exists, and the subscription writes the scripts. Vendor view-level
  data puts these niches at $120–350 per 1M views on Shorts [Vendor: eliro.pro] and every 2026 guide lists them as alive
  [Vendor: kineclip, korpi].
- Why it suits the founder's Instagram pages: a gaming page can run scary/AI stories between clips; a podcast page can run
  stoicism/psychology beats. Original-by-construction — safe under the April 2026 originality rule [Inferred].

**Format 2 — stories over gameplay.**
- Why: it is the bridge from what Klipit already knows (gaming footage, layouts, sounds) to faceless. Original stories
  (subscription-written, not scraped Reddit) over the user's own or licensed gameplay sidesteps both the reused-content and
  inauthentic-content traps that killed the scraped-reddit version [Official policy + Inferred]. Klipit's gaming frame
  layouts and sound kit apply directly.

**Format 3 — quiz / "would you rather" text formats.**
- Why: the cheapest thing Klipit could ever ship — it is almost pure captions: hook, countdown, choices, reveal, music.
  `packages/captions` alone can render it. Good follower-growth per minute of effort on TikTok/Reels [Inferred].

**Later — fully AI video clips (Gemini Omni Flash), behind a BYO Google key, off by default.** Highest wow, highest cost
($3–5/video), label required for realistic output, and the API landscape is unstable this year (Sora API shut down
September 2026; Veo 3.1 preview shut down October 2026) [Official/Vendor]. Build as a premium "visual tier" once v1
works [Inferred].

**Avoid for now** [Inferred]: kids' content (explicit quality-principle enforcement, worst risk on the list), AI finance
"expert" personas (named monetization ban), meme compilations (aggregator rules), scraped-Reddit stories (the exact
pattern the policy examples kill).

### Smallest first version (sketch)

The user experience:
1. New screen: "Make a faceless video". The user types an idea or a topic ("a scary story about a night-shift job",
   "what if Rome never fell", "3 psychology facts about procrastination") and picks a flavor (Scary / History / Facts /
   Stoic / Quiz) and a length (30/45/60 s).
2. Klipit (through the user's Claude Code or Codex subscription) proposes a **beat sheet**: hook line, 6–10 beats, each
   beat with its narration text, an image prompt, and an on-screen keyword. The user edits any beat's text, or rerolls.
   A "taste memory" of their edits feeds the next plan (the repo's own `video-skills.md` §5 idea).
3. Voice: pick from bundled local Kokoro voices (free) or a BYO key (OpenAI/ElevenLabs) in Settings. Draft renders in
   seconds locally.
4. Visuals: bundled stock search (Pexels/Pixabay) or BYO image key; every image gets the Ken Burns move with Klipit's
   existing zoom/easing machinery; a light grade from the existing looks.
5. Captions/style: the existing Style Studio catalog — same 33 caption styles, hook headline, end card, cover, and
   post-caption writer. A new "Faceless" template family in `catalog.json` presets the frame/background/animation choices.
6. Output: the usual finished clip (9:16 MP4, burned captions, cover image, post caption + hashtags) → Export, or the
   in-build Instagram posting flow, with the AI-content label offered where the content is photorealistic.

What is new vs reused:
- **New**: idea→beat-sheet planner prompts (script+taste); TTS integration (local Kokoro runtime + two BYO cloud voices,
  with word timings for caption sync); image sourcing (stock search + BYO image generation, batch + cache); a slideshow
  timeline mode in the engine (image beats + pan/zoom + audio mix); a Faceless template family in the catalog; a
  disclosure helper (suggests the AI label per platform rules).
- **Reused unchanged**: `packages/captions` (all 33 styles), cover maker, post-caption writer, ffmpeg export + effects
  (zoom/push-in/shake/flash = Ken Burns and beyond), looks, QA, Style Studio UI, Instagram posting (`crates/autopilot`),
  the bundled-tools pattern (Kokoro is an 82M-parameter model — small enough to bundle; ~100–300 MB, the same order as
  the ffmpeg/Chrome-type payloads the repo already debates) [Inferred size].

What the subscription does vs what needs paid keys:
- **Subscription (Claude Code/Codex)**: topic ideas with a specific angle, full script and beat sheet, image prompts per
  beat, style/keyword choices, post captions and hashtags, reviewing generated images against the beat (vision), and —
  for the adventurous — writing custom easing/animation snippets against `packages/captions`' JSON style format.
  Marginal cost $0.
- **Needs paid APIs (all optional, all BYO)**: premium TTS (ElevenLabs/OpenAI — cents per video), image generation
  (Nano Banana/GPT-Image/Seedream — $0.30–0.70/video), video-clip generation (Gemini Omni Flash — $3–5/video), generative
  music (~$0.10/video). Every one is optional: tiers A and B are $0.00 and $0.30–0.70 with everything else local/free.

### Build order (my recommendation)

| # | Step | Why first/next |
|---|---|---|
| 1 | Slideshow timeline + Kokoro local voice + stock images + Ken Burns, in 2 caption styles and 1 template | Proves the whole pipeline end-to-end at $0/video; everything downstream already works |
| 2 | Subscription-written beat sheets + BYO image keys (Nano Banana / GPT-Image) + faceless template family | This is the "distinct per video" quality jump that keeps content on the right side of the 2025–2026 rules |
| 3 | Quiz format (pure captions) + scary/history/stoic flavor presets | Cheapest growth add-on; flavor presets make one engine serve many niches |
| 4 | Stories-over-gameplay mode (original stories, user's own footage) | Bridge to the founder's gaming pages; reuses gaming layouts |
| 5 | Omni Flash video-clip tier behind BYO Google key, label flow on by default, 360p/720p default | Premium tier only after v1 quality is trusted; cheapest acceptable resolution by default ($1.04/45 s at 360p) |

---

## 7. Risks and things to know

- **Policy drift is fast.** Three of the biggest facts here (YouTube inauthenticity, Instagram originality, the Sora/Veo API
  shutdowns) all happened within the last 17 months, and YouTube's "AI slop" feedback experiment (March 2026) suggests
  more ranking changes are coming. Re-check §2 before any launch [Inferred].
- **Faceless is under ranking pressure specifically.** Digital Trends' June 2026 reporting says YouTube is favoring faces
  on camera; some faceless creators are hiring cheap on-camera hosts. Klipit's answer should be quality + narration
  distinctiveness, not panic [User reports].
- **API instability.** OpenAI shut the Sora API (Sept 24, 2026); Google shut the Veo 3.1 preview (Oct 22, 2026). Treat any
  video-generation integration as a swappable adapter, never a core dependency [Official/Vendor].
- **Licences.** Kokoro is Apache-2.0 (safe to bundle — it was trained only on permissive/public-domain audio, a nice legal
  property). Edge TTS is not licensed for this — don't make it the default. Stock from Pexels/Pixabay is fine; YouTube-ripped
  meme clips are not (see the repo's own `video-skills.md` warnings). Music: bundle CC0 only.
- **Unverified prices in this file**: AutoShorts/Faceless.video/ShortX monthly tiers, Pictory/Creatify/Vidnoz/Hedra pricing,
  Suno pricing, Storyblocks pricing, TikTok Creativity Program rules, Piper's current quality, local FLUX speeds on
  current M-series. Each is marked where used. Everything else was read on its official page today, 2026-12-01.
- **Sources I could not reach today**: Meta's exact AI-label trigger list (page 404'd; used a vendor paraphrase), TikTok's
  official policy page (transport error; used three consistent vendor summaries). If a decision will be made on either,
  fetch the official text first.

## Files left behind

- This report: `docs/research/faceless-videos.md`
- Founder's summary page: `work/faceless-research/index.html`
