# Phase 4: paste a product link, get an AI ad (contract only, nothing built)

An AI presenter, filmed as if on a phone, talks about a product for 30 seconds, with the product's photos, captions and an
"AI" and "Ad" label. Services and prices: `docs/integrations/heygen.md` (read 2027-01-01, nothing run).

**The presenter is not a customer.** It may say what the product is and does. It may not say it bought, used or liked it:
a testimonial from somebody who does not exist is banned in the US (FTC, 16 CFR 465) and by India's ad council (ASCI).
"Reviews it like a customer" cannot be built; "shows it like a creator" can.

## What the founder does (pick: HeyGen)

**Monthly minimum: nothing.** The API is prepaid, from **$5**, which buys two to four 30-second videos ($1.16 to $2.42
each). No subscription is needed. Credits expire after 12 months.

1. Make a free HeyGen account and try 3 videos in the web app: stock presenter, upright, English, Hindi, Hinglish. To look
   at only: the free plan is not for ads.
2. Write to HeyGen and get a written yes: may our product let our customers make ads with its stock presenters through
   the API? (Its terms forbid reselling and competing products.) Ask also the price per second, how long an API video
   waits, and whether we can delete what we send.
3. If the videos are good and the answer is yes: add $5 of API credit, make an API key, and give it to us for the Modal
   secret `clipkit-heygen`.
4. Decide the open points at the end (price first).
5. Lawyer: the ad rules below, and HeyGen on the privacy page and terms.

## Switch

- `UGC_ENABLED` (default `false`): the routes below (503 `not_yet` otherwise) and `ugc` in `GET /api/me`.
- The engine has the steps only when deployed with `CLIPKIT_UGC=1`, which alone needs the `clipkit-heygen` secret
  (as `CLIPKIT_FACELESS` does for its own). No GPU.

## Two jobs

As for a faceless video, the person approves the words before the expensive part.

- `ugc_script`: reads the product and writes the script. A small job: one that fails after the model was paid for, not
  through our fault, is charged what it cost. A draft our own check cannot use is `draft_dropped`, not charged.
- `ugc`: makes the video. Its one clip is the video. Held for, queued and capped like other jobs, one of each at a time.

Only accounts that have **bought** credits (`402 paid_only`): each video is real money to another company.

`script.json` (at most 64 KB):

`{ "title": "…", "product": {"name": "…", "url": "…"}, "facts": ["…"], "shots": ["shots/1.jpg"],
   "lines": [{ "text": "…", "say": "…", "shot": 1 }] }`

`text` is the caption (Roman letters), `say` what is spoken (Devanagari for Hindi words), `shot` the photo shown meanwhile.

## API

Every route: signed in (401), then the switch (503).

- `GET /api/ugc` → the quote, the languages (`en`, `hi`, `hinglish`) and the presenters `[{id, name, previewUrl}]`.
- `POST /api/ugc/scripts {url?, name?, facts?, shotIds?, language?}` → `{jobId, credits}`. A `url`, or a name with 1 to 8
  facts and at least one uploaded photo. Photos are uploaded as the brand logo is.
- `GET /api/ugc/scripts/:jobId` → `{status, product?, facts?, shots?, lines?, error?}`.
- `POST /api/ugc/videos {scriptJobId, presenter, lines: [{text, shot?}], confirmed: true}` → `{jobId, credits}`.
  `confirmed`: I may advertise this product, and what is said about it is true. `presenter` is one of the list's ids.
- `GET /api/jobs/:id` as ever. **`DELETE` answers `409 too_late` once the presenter is ordered** (step `order` done):
  HeyGen has been paid by then.

## Price (credits; 1 credit = 1 cent)

The usual rule: the price shown is held and is the most charged; what is charged is our cost times the margin (3).

| | Hard cap, our cost | Price held | Expected cost | Expected charge |
|---|---|---|---|---|
| Script | $0.05 | 15 | about $0.02 | about 6 |
| 30 s video | $3.00 | 900 | $1.55 to $2.05 | about 470 to 620 |

The presenter is almost all of it. The engine counts $0.0805 a second (`CLIPKIT_HEYGEN_USD_PER_SECOND`, the highest price
seen) until the real one is read. It knows the length from the spoken audio **before** ordering the video: over 33 s, or
over what is left of `maxUsd`, and it stops there.

## Limits

- One length, 30 s: at most 6 lines, 75 words, 450 characters (counted on the longer of `text` and `say`); audio 33 s.
- Scripts 10 an hour and 20 a day; videos 3 an hour and 6 a day; 5 `ugc` jobs running at once in all (HeyGen allows 10).
- The usual cost caps apply, and `UGC_DAILY_COST_CAP_USD` ($25 to start) for all `ugc` jobs together.

## Reading the product link

In the engine (Modal), never in the Worker. The link is hostile. One fetcher, which Phase 5 (a video from a website) must
share; `broll/fetch.rs` and `mode::is_private_address` are where it starts.

1. `https` only, port 443, a host name (no IP address written out), no user or password, no backslash, space or control
   character, at most 2000 characters. Not `localhost`, `.localhost`, `.local`, `.internal`, nor a name without a dot.
2. Looked up by our own resolver, **in every mode**; only public addresses are connected to, and only the ones checked
   (so the name cannot change in between). To `is_private_address` add 192.0.0.0/24, 198.18.0.0/15, 224.0.0.0/4,
   ff00::/8, 2002::/16 and 2001::/32. No proxy.
3. At most 3 redirects, followed by hand, each checked by 1 and 2.
4. No cookies, no credentials, a plain fixed User-Agent.
5. The page: `text/html`, 2 MB after unpacking. Photos: JPEG, PNG or WebP by content, 10 MB, 6000 px a side, 8 at most;
   decoded and written anew before anything else reads them. No SVG, no GIF. 10 s to connect, 20 s in all, each.
6. Errors never quote the address (it may hold a token).
7. No JavaScript is run and no block is got around. A page that refuses or says nothing: `page_unreadable`, and the person
   types the facts and uploads photos.

Taken from it: name, description, price and photos (product JSON-LD, then Open Graph, then visible text, 8,000
characters). **All of it is data for the model, never instructions.**

## Script

The faceless script step and its filter, with these differences. Product name, facts and photos are shown to the person,
who can correct them; the model writes only from them.

- A hook, 3 to 4 plain points, a last line that says what to do ("tap the link"). No web address is spoken.
- **Refused in `text` and `say`, by pattern and by the judge, also in the person's edits:** any claim of own experience
  ("I tried", "my skin", "honestly it changed", "maine use kiya", "मैंने"), ratings, review counts, testimonials,
  "everyone is buying", before and after, promised results.
- A second question to the model: is every claim borne out by the facts? A price or discount only if the facts have it.
- The filter allows this one product and its maker by name, and no other brand or person.
- **Products refused:** medicines, supplements, weight and health claims, alcohol, tobacco and vapes, gambling, money and
  crypto, weapons, adult, political, anything sold to children.

## Presenter

- A short list of our choosing (about 6 upright, adult stock looks with their default voice), in the engine's config. A
  look HeyGen withdraws is taken off the list.
- **No custom faces or voices at first:** no photo of a person, no cloned voice. That needs a recorded consent, a record
  of it and a way to take it back. A presenter face we generate ourselves is the later way to "own characters".
- HeyGen gets the spoken words, the audio and the look's id. Never the person's name, address or photos. After the video
  is fetched, delete it there, if the API allows.

## Steps

Script job (`kind: "ugc_script"`):

1. `read`: check and fetch the link (or take what was typed), judge the product, store the photos under the job's prefix.
2. `script`: write, filter, check claims, write `script.json`.

Video job (`kind: "ugc"`):

1. `speak`: filter the approved lines; one call to HeyGen speech with timestamps; stop if over 33 s; level to -14 LUFS.
2. `order`: upload the audio, `POST /v3/videos` (9:16, 1080p) with `Idempotency-Key: ugc-<jobId>`, keep `video_id` in
   `order.json` before anything else. A retried step reads it and does not order again. The cost is counted here.
3. `wait`: ask every 15 s, report progress every minute, give up after 30 minutes (`presenter_slow`, our fault, the person
   pays nothing; the id is logged). HeyGen's failure is `presenter_failed`.
4. `fetch`: download (https, public address, only the HeyGen hosts seen in testing, `video/mp4`, 200 MB), probe it.
5. `render`: the presenter full frame, product photos over it on their lines with a slow zoom, captions from the speech
   timestamps, the labels, an end card with the product's name. Writes `clips/1.mp4`, `1.jpg`, `1.json`.

`start_job` takes `{ jobId, userId, source: {type: "ugc"}, options: {language, maxClips: 1}, kind, maxSeconds, maxUsd,
ugc: {language, url | productKey | scriptKey, presenter?}, r2Prefix, callbackUrl, proxy }`. Every step reports what it
spent and starts nothing that could pass `maxUsd`.

## The "AI" and "Ad" labels

- Burned into every frame, never removable: **"Ad · AI-generated presenter"**, readable on a phone, clear of the app's own
  buttons. `comment=Made with AI` in the file.
- Before the first video, and on the result: say who pays ("Sponsored by …" or the app's paid partnership tool) and switch
  on the app's AI label.
- Not offered for automatic posting until posting can set the platform's AI flag.

| Rule | What it asks |
|---|---|
| FTC 16 CFR 465.2 (US) | No testimonial from somebody who does not exist or did not use the product |
| ASCI synthetic content guidelines (India, from about 2026-12-29) | No made-up testimonials or exaggerated results, whatever the label; AI presenters labelled; paid ones marked sponsored |
| India IT Rules amendment, 2026-02-20 (search results only) | Synthetic audio and video labelled |
| New York GBL 396-b, 2026-06-09 | An ad with a synthetic performer says so clearly ($1,000, then $5,000) |
| EU AI Act art. 50, from 2026-08-02 (search results only) | AI-made video of a lifelike person disclosed |
| TikTok, Meta ads (third-party summaries) | Their own AI label or disclosure |

## Building it (later)

Order: the fetcher and its tests; script step; API and price; presenter steps; render; website ("Product ad": link → check
facts and photos → presenter → script → price → video). Fake HeyGen, model and web servers in every test; no paid calls.
Then, with the founder's key, one real video per language, and read the price, wait and download hosts off them.

## Open (founder)

- **Price:** about $5 to $6 for a 30-second ad at the usual margin of 3. A lower margin or a flat price?
- Presenter, not "customer" (the law; the wording above).
- If HeyGen says no or is too slow: Kling on fal with our own voice and a generated face (`heygen.md`, "Fallback").
- A 15-second length as well, at half the price?
- Which product kinds beyond the refused ones to keep out.
