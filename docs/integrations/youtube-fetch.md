# Fetching YouTube videos from a server

Checked 2027-01-01. YouTube changes often: re-check before relying on a detail.

## Recommendation

1. **Upload is the dependable way in; a YouTube link is best effort.** Nothing below makes links certain to work.
2. **Fetch YouTube through a proxy, cheapest first:** static ISP addresses (flat price), with rotating residential (per
   GB) as the fallback. Run the probe from Modal before buying more than the smallest plan. Which one YouTube accepts
   from us is **not known yet**.
3. **No cookies, no signed-in account, ever.**
4. **Leave the PO-token provider off** until the probe shows it helps, and until a lawyer has seen the point under
   "Legal".
5. **Make the person confirm they have the rights** to the video, set a monthly proxy spending cap, and get legal advice
   before a public launch with links.

## The problem

- YouTube answers data-centre addresses (Modal, AWS, Cloudflare) with "Sign in to confirm you're not a bot", 403s, or a
  page with no video formats. The same command works from a home connection
  ([developer report, 2026-12-24](https://dev.to/yyildiz/yt-dlp-says-sign-in-to-confirm-youre-not-a-bot-on-my-server-but-not-my-laptop-1p0i)).
  Changing cloud or region does not help much: it is still a data-centre range. These are community reports, not a
  statement from YouTube.
- [Modal's static-IP proxies](https://modal.com/docs/guide/proxy-ips) (beta, Team plan) are for allow-listing. Nothing
  says their addresses are anything but data-centre ones, so do not count on them.

## State of yt-dlp

| Topic | Now | Source |
|---|---|---|
| Version | 2026.12.12 (2026-12-13) | [releases](https://github.com/yt-dlp/yt-dlp/releases) |
| Default player clients | `tv_samsung,visionos`; they have changed more than once recently, so keep yt-dlp current | [README, extractor arguments](https://github.com/yt-dlp/yt-dlp#youtube) |
| JavaScript runtime | Required (Node 22+ or Deno). We pass the app's Node | [EJS wiki](https://github.com/yt-dlp/yt-dlp/wiki/EJS) |
| PO tokens | Some clients need one for media (`mweb`, `web`, `android`, `ios`); `tv`, `android_vr`, `web_embedded` are listed as not needing one. The wiki recommends a provider plugin with `mweb` | [PO Token Guide](https://github.com/yt-dlp/yt-dlp/wiki/PO-Token-Guide) |
| Provider plugin | [bgutil-ytdlp-pot-provider](https://github.com/Brainicism/bgutil-ytdlp-pot-provider) 2.0.2 (2026-10-07), GPL-3.0, a small Node server on port 4416. Its own README: a PO token **does not guarantee** getting past 403s or bot checks, and does not lift an IP-based block | as linked |
| Guest rate limit | About 300 videos an hour per guest session; wait 5 to 10 s between downloads | [Extractors wiki](https://github.com/yt-dlp/yt-dlp/wiki/Extractors) |

**Cookies: do not.** The [yt-dlp wiki](https://github.com/yt-dlp/yt-dlp/wiki/Extractors) warns that using an account can
get it banned, temporarily or for good, and cookies rotate and have to be exported again. On a server it would put every
user's downloads on one person's account, against [YouTube's terms](https://www.youtube.com/t/terms), and leave a login
on a machine that opens strangers' files. `docs/security/phase1-requirements.md` (E4) already forbids it.

## What Opus Clip and similar services do

- They do not publish how they fetch. Do not assume they have solved it.
- [OpusClip's status page](https://status.opus.pro/history/1) shows "issues with importing YouTube links" on 2026-10-28,
  twice on 2026-11-20, and a delayed YouTube auto-import on 2026-12-24. Links break for them too.
- They put the rights on the user: [OpusClip's terms](https://www.opus.pro/terms-of-service) have the user warrant they
  have all necessary rights, and its [copyright policy](https://help.opus.pro/docs/article/copyright-content-policy) says
  to upload only what you may use.

## Legal and terms (not legal advice)

The risk is real and it is ours, not only the user's.

- **YouTube's terms** ([effective 2022-01-05](https://www.youtube.com/t/terms)) forbid downloading except as the service
  allows, automated access, and circumventing its protections. A user saying "it is my video" does not change what we do
  to YouTube.
- **US, DMCA section 1201.** On 2026-10-02, in
  [Ted Entertainment v. ByteDance](https://trademarklawyermagazine.com/bytedance-must-face-youtubers-ai-training-suit-over-alleged-youtube-scraping/)
  (N.D. Cal. 3:25-cv-10933), a court refused to dismiss a claim that downloading with yt-dlp got round YouTube's access
  controls, naming proof-of-origin tokens as a plausible control. It is an early ruling on allegations, not a finding of
  liability, in an AI-training case. It is still the reason to be careful with a PO-token provider. Similar claims against
  [Runway were also let through](https://openclassactions.com/lawsuits/runway-ai-youtube-video-scraping-dmca-class-action-lawsuit.php)
  (secondary source).
- **Germany.** In 2024 the Hamburg appeal court
  [held youtube-dl's host liable](https://torrentfreak.com/court-rejects-appeal-of-youtube-dl-hosting-provider-uberspace-241127/),
  treating YouTube's protection as an effective technical measure.
- **The video's copyright** is separate: require a rights confirmation, take down on request, and register a DMCA agent.
- **Proxy supply.** Some residential networks are built from devices whose owners never agreed
  ([Google's action against IPIDEA, 2026-01-29](https://thehackernews.com/2026/01/google-disrupts-ipidea-one-of-worlds.html)).
  Buy only from a provider that documents opt-in sourcing.

## Proxies and prices

List prices read on 2027-01-01, before tax and coupons.

| Provider | Residential, per GB | Notes |
|---|---|---|
| [Decodo](https://decodo.com/proxies/residential-proxies/pricing) | $4 pay as you go; $3.50 (10 GB), $2.75 (100 GB), $2.50 (250 GB), $2.00 (1 TB) | monthly plans lapse |
| [Webshare](https://www.webshare.io/pricing) | from $3.50 (1 GB) down to about $1.40 (3 TB) | monthly |
| [IPRoyal](https://iproyal.com/pricing/residential-proxies/) | $7.35 (1 GB), $5.51 (10 GB), $1.84 (10 TB) | traffic never expires |
| [Oxylabs](https://oxylabs.io/pricing/residential-proxy-pool) | $5 (3 GB), $4, $3.50, $2 (1.25 TB+) | restricts "some Google domains" and "streaming": ask before buying |
| [Bright Data](https://brightdata.com/pricing/proxy-network/residential-proxies) | $8 list, $4 with a three-month code | requires a KYC check |

**Static ISP:** [Webshare](https://www.webshare.io/static-residential-proxy) sells 20 shared addresses for $6 a month,
bandwidth under an undefined fair-use policy. Far cheaper if YouTube accepts them; shared addresses may already be
blocked. No independent test found.

Check each provider's acceptable-use policy for YouTube before paying. None that was read names it as forbidden, which is
not the same as allowing it.

## Bandwidth and monthly cost

The engine takes the sound first, then only the stretches that become clips, never the whole video.

| Per hour of YouTube video | Data |
|---|---|
| Sound, small stream through a proxy (measured) | 22 to 28 MB (the usual 128 kbit/s stream: 58 to 60 MB) |
| Reading the video's page, once for the job and once per clip (measured about 1.2 MB each) | about 15 MB |
| 12 clips, each 60 s plus 10 s either side, 1080p at about 1 to 3.5 Mbit/s (estimate) | about 300 MB (120 to 420 MB) |
| With a 30% margin for retries and 60 fps sources | **about 0.45 GB** (0.25 to 0.75) |

So residential traffic is **about $0.90 to $1.25 per source hour** at $2 to $2.75 per GB. That is more than the whole
$0.50 per hour target for AI and speech, and belongs in the credit price.

Monthly, assuming **4 hours of YouTube links per active user per month** (an assumption, not data; uploads cost nothing
here; half or double the hours halves or doubles the bill):

| Users | Traffic | All residential | Static ISP for most, if it works |
|---|---|---|---|
| 100 | about 180 GB | about $350 to $650 | about $6 to $100 |
| 1,000 | about 1.8 TB | about $2,500 to $3,600 | unknown: tens to hundreds of dollars for addresses, plus the residential share |

The ISP column is a guess until the probe has run: the failure rate decides how much falls through to residential.

To spend less: offer upload first; keep the shared sound and transcript cache; cap clips per job. Fetching at 720p would
roughly halve the picture but the vertical crop would look soft.

## In the quote

With `YOUTUBE_PROXY=true` (and `PROXY_COST_TO_USER` not `off`) the API adds what a link is expected to download to its
quote and hold (`apps/api/src/pricing.ts`, `proxyGb`); uploads are not changed. Set the flag together with
`MODAL_PROXY_SECRET` (the settings check refuses one without the other). The API sends the switch and the price with every
job (`proxy: {on, usdPerGb}` in `start_job`): an engine told `off` uses no proxy and bills none, and prices with what it
is told. `PROXY_USD_PER_GB` is the one place to set the price.

`GB = 1.3 x (seconds x 8,000 + clips x min(seconds, 80) x 450,000 + (1 + clips) x 1,500,000) / 1e9`, at most 4,
with `clips = min(maxClips, ceil(seconds / 45))`.

| Number | Where it comes from |
|---|---|
| Sound 8,000 bytes/s | the small stream, 22 to 28 MB an hour (measured, above) |
| Picture 450,000 bytes/s | 1080p H.264 with sound, 3.6 Mbit/s. Parts of three videos the engine had downloaded measured 139, 147 and 668 kB/s (the last at 60 frames a second): a small sample |
| 80 s a part | a 60 s clip and 10 s either side |
| 1.5 MB a page | what the engine counts for each |
| 1.3 | second tries and faster sources |

At 4 USD a GB and a margin of 3, with 10 clips:

| Video | Quoted through the proxy | Credits: link | upload |
|---|---|---|---|
| 5 min | 0.35 GB | 441 | 25 |
| 30 min | 0.51 GB | 697 | 87 |
| 1 hour | 0.53 GB | 795 | 162 |

What a job does not use of its hold is returned. A source far above the rate (60 frames a second and every clip at its longest)
can still pass it, and the rest then comes out of free credits. The 100 welcome credits do not cover a link of 10 clips at
this price per GB.

## Fallbacks

- **Upload the file** (already part of Phase 1). Every refusal message points to it.
- Later, if links matter: a helper on the user's own computer (the Mac app already works from a home connection) that
  downloads there and uploads.

## What the engine does (`crates/engine/src/intake/route.rs`)

Everything is off unless set, and only YouTube links are affected. The local app behaves as before.

| Variable | Meaning |
|---|---|
| `CLIPKIT_YTDLP_PROXY` | `http://user:password@host:port`, several separated by commas, cheapest first. `{session}` in an address becomes an id that is stable for one video and new on each retry. Only `http://`, with a numeric port and nothing after it: ffmpeg cannot use others, and a wrong value stops the fetch instead of going direct. In a user name or password, `#` `/` `?` `\` `,` and spaces must be percent-encoded (`#` is `%23`, `/` is `%2F`, `?` is `%3F`) |
| `CLIPKIT_YTDLP_POT_URL` | a running bgutil server, such as `http://127.0.0.1:4416` |
| `CLIPKIT_YTDLP_PLUGIN_DIR` | folder holding the bgutil plugin's release zip (the engine turns every other plugin off) |
| `CLIPKIT_YTDLP_CLIENTS` | player clients per try, `;` between tries. Without a token server: `default;android_vr,web_safari;default`; with one: `default;mweb;default` |
| `CLIPKIT_YTDLP_TRIES` | 1 to 5, default 3 |

With any of these set: a refusal, rate limit, stall or proxy failure is tried again by the next route; private,
age-restricted, gone and too-long videos are not. A try is cut off after 90 s (details) or 15 min (download). Through a
proxy the smaller sound stream is taken. The password goes to yt-dlp (and the ffmpeg yt-dlp starts) in their environment,
not on the command line, and is taken out of what they print. No other program the engine starts gets it.

Session formats differ by provider (usually part of the user name or password): copy the "sticky session" format from
the provider's dashboard and put `{session}` where the id goes.

Error codes (`Problem.code`), by the names used here: bot_check = `blocked`, `private`, `age_restricted`, `too_long`
(new), `geo_blocked`, unavailable = `not_found`; also `busy` (rate limited) and `service_down` (our proxy failed).

### Needed in other lanes

- **Engine on Modal (`deploy/modal`).** At commit 8971983 of `p1-engine`, a proxy reaches only the fetch and probe
  functions, as `HTTP_PROXY`/`HTTPS_PROXY`. Instead: pass `CLIPKIT_YTDLP_*` through `runner.py` to fetch, probe **and
  render** (render downloads each clip's picture and would otherwise go direct and be blocked), and attach the proxy secret
  to the render functions in `app.py`. **When the branches are merged, drop the `HTTP_PROXY`/`HTTPS_PROXY` pass-through**:
  a proxy set that way is not masked in errors or logs, is inherited by every program, and skips the retries and clearer
  errors. In the same merge, add `PROXY` to the secret names in `crates/step/src/env.rs` for `transcript`, `pick` and
  `finish`.
- **Same place:** the Dockerfile pins yt-dlp 2026.10.26; move to 2026.12.12 or later and keep it moving.
- **Before turning on a PO-token server:** the bgutil plugin sends it the proxy address, password included. Check what the
  server logs (not verified).
- **Costs:** what `fetch` and `render` download is in a job's `usage` (kind `proxy`), and the quote includes it ("In the
  quote", above).
- **API:** add a `too_long` line to the failure messages (below).

## Running the probe

```
cargo run -p clipkit-engine --example ytfetch_probe -- --section tools/ytfetch-probe/urls.txt
```

It reads each link's details, downloads the sound (and with `--section` 10 s of picture), deletes the files, and prints
success rate and speed. On Modal (not yet tried): build the example in the image's build stage, copy the binary into the
image, and run it in `modal shell` on the fetch function with the proxy secret. Compare: no proxy, ISP, residential.
Run at least 20 varied links several times a day for a few days; one good run proves little.

Result on 2027-01-01 from a home connection, two short videos: 2 of 2 without a proxy; 2 of 2 with `--section` through a
local test proxy with a password, whose log showed the page, sound and ffmpeg's picture requests all going through it,
one session per video. That proves the wiring, not that any paid proxy gets past YouTube.

## Website messages (for lane 4)

One title, one or two sentences, one main button. "No credits were used" is true for all of these when they happen at
`fetch`, before any clip is delivered. The API's table (`apps/api/src/jobs.ts`, `FAILURES`) holds `[message, fix]`;
these can replace its lines.

| Case | Code | Message | Fix (next step) | Button |
|---|---|---|---|---|
| Bot check | `blocked` | YouTube would not let us fetch this video. | This happens to some links, not because of anything you did. Upload the video file instead. No credits were used. | Upload file |
| Private | `private` | This video is private or for members only. | Make it public or unlisted, or upload the file. | Upload file |
| Age limit | `age_restricted` | This video has an age limit, so we cannot fetch it. | Upload the file instead. | Upload file |
| Too long | `too_long` | This video is too long. | We take videos up to 4 hours. Use a shorter video, or upload a part of it. | Upload file |
| Country block | `geo_blocked` | This video is blocked where we fetch from. | Upload the file instead. | Upload file |
| Unavailable | `not_found` | We could not find this video. | It may be deleted, or the link may be mistyped. Check it, or upload the file. | Change link |
| Rate limit | `busy` | YouTube is slowing our downloads right now. | Try again in a while, or upload the file to start now. | Upload file |
| Our proxy failed | `service_down` | Fetching from YouTube is not working right now. | Try again in a few minutes, or upload the file. | Try again |
| Live | `live_stream` | This stream is still live. | Paste the link again after it has ended. | Change link |
| Stopped part-way | `interrupted` | The download stopped part-way. | Try again. If it keeps happening, upload the file. | Try again |

Next to the link box, before anyone pastes:

- Under the box: "YouTube links sometimes fail. If you have the file, upload it."
- A required checkbox: "This is my video, or I have permission to clip it."

Soften the first line only once the probe shows a high success rate.

The 4-hour limit above is the engine step's (`crates/step`), which reports it as `not_a_video` today; it should use
`too_long`.
