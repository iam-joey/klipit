# HeyGen and other talking-presenter services (the person in a product ad)

Read on 2027-01-01 from the services' own pages unless a line says otherwise. **No account was made, no key was used and
nothing was generated**, so quality, Hindi and speed are not tried. Prices change: read them again before launch.

**Pick: HeyGen, through its API, pay as you go.** No monthly fee, a Hindi voice, stock presenters that its blog says are
cleared for ads on paid use, and a spoken-audio call that says how long a video will be before the video is paid for.
**Two things can undo the pick**, both to be asked in writing before building: whether its terms allow our customers to
make ads with it through our product, and how long a video waits in its queue.

## HeyGen

| | |
|---|---|
| Price of 30 s | $1.16 to $2.42 for a stock presenter: its pages disagree (below). Plus a few cents for the spoken audio |
| API access | Any account. Prepaid wallet, from $5, no subscription. The web plans do not pay for API calls |
| Wallet | Credits expire after 12 months, no refund. A failed or refused request is not charged. No free API credit |
| At once | 10 videos (20 on Enterprise, from $24,000 a year) |
| Commercial use | Paid use: the output is the user's, commercial use allowed. Free plan: personal or internal use only, **no ads** |
| Stock presenters | Its blog: cleared for commercial use, ads included, on paid plans. A presenter can be withdrawn (4 were in July 2025) and everybody shares them |
| A real person as presenter | "Digital twin": the person records consent on HeyGen's page (link lasts 24 h). Photo avatars: no consent step and no record, **it is the customer's duty** |
| Hindi | "Hindi (India)" among its voice languages; the speech call takes `language: "hi"`. Hinglish is not listed |
| Speed | Its help page: about 10 minutes for a minute of video, often faster. The same page: the regular (web plan) queue averaged just under 24 hours on weekdays. **The API's wait is not stated** |
| Watermark | Free web plan: 3 videos a month, watermarked. Creator ($29 a month) and up: none. API: none stated |

Prices seen for one second of Avatar IV (the default model):

| Source | Photo presenter | Studio or twin presenter |
|---|---|---|
| Developer pricing page (seen only through a search index; it answered 404 when opened) | $0.050 | $0.0667 |
| A help centre table | $0.0385 ($2.31 a minute) | $0.0805 ($4.83 a minute) |
| OpenRouter's HeyGen listing | $0.050 | not listed |

The real price is on `platform.heygen.com/pricing`, after signing in. `POST /v3/pricing/estimate` prices a request without
charging for it.

### Terms that touch us (heygen.com/terms, 2026-12-22)

- AI must be disclosed where law asks, and the output not presented as wholly human.
- A person's likeness only with their permission. No political content. No under-age presenters, no false endorsement.
- **Not allowed: to give an interface to the service unless HeyGen makes it available, to build a product that competes
  with any part of it, or to let third parties use it.** An ad maker built on the API could be read as this. No separate
  API terms were found. **Ask for a written yes.**
- What is sent and made is licensed to HeyGen; paid accounts can opt out of training.

### API (read from developers.heygen.com)

Header `x-api-key`.

- `GET /v3/avatars/looks?ownership=public`: presenters, with `id`, `preview_image_url`, `preferred_orientation`,
  `default_voice_id`, `supported_api_engines`.
- `POST /v3/models/audio/tts` `{voice_id, text, language, with_timestamps: true}` → `audio_url` (kept about 7 days),
  `duration`, and a time for every character (so captions need no speech to text).
- `POST /v3/videos` `{type: "avatar", avatar_id, audio_url | audio_asset_id (or script + voice_id), resolution,
  aspect_ratio: "9:16"}` → `video_id`. Send `Idempotency-Key`: the same key within 24 hours does not make a second video.
- `GET /v3/videos/{video_id}`: `pending`, `processing`, `completed` (`video_url`, `duration`) or `failed`
  (`failure_code`). Webhooks also exist.
- `GET /v3/usage`: what each key has spent. Data retention can be set from 24 hours to 100 days (Zero Data Retention
  page).

## The others

| | Hedra | Captions / Mirage | fal: Kling AI Avatar v2 Standard |
|---|---|---|---|
| 30 s | about $1.50 at 720p ($0.05 a second; from a search index, its pages did not open) | $4.50 ($0.15 a second, billed in 6 s steps); captions $0.15 a minute extra | $1.69 ($0.0562 a second) |
| API access | prepaid USD wallet, apart from the web credits | pay per use, 5 requests a minute | pay per use, no new kind of account beyond faceless |
| Presenters | any photo plus audio: we bring the face | its own AI actors; "no licensing restrictions" (marketing) | any photo plus audio: we bring the face |
| Commercial use | claims no ownership of outputs. **API terms (2024) say it may not be built into a customer's product** | may be built into a product; "Mirage" branding required; no users under 18 | licence not stated on the model page: ask |
| Consent | not stated beyond the general terms | web terms ask for AI and ad disclosure | fal's rules: no likeness against a person's rights |
| Hindi | not checked | not stated | follows the audio we send |
| Speed | not stated | not stated | not stated |
| Watermark | on the free plan (third party) | not stated | none stated |

| | Synthesia | D-ID |
|---|---|---|
| Price | $19 / $89 a month plans; API with the higher ones (third party) | API from about $18 a month (third party; its page did not render) |
| Why not | **Its stock presenters may not be used in any paid promotion.** That is our whole use | Building it into a product needs a signed order form; its users must accept its terms and see that D-ID is used |
| Other | 140+ languages; own avatar needs informed consent | Output must be marked as synthetic in a way it approves; consent for all material; free trial watermarked |

**Open models on Modal: not for this.** Wan2.2-S2V-14B (Apache 2.0) took about 780 s of an H200 for 3.8 s of video at 40
steps, which for 30 s is well over an hour and several dollars. LongCat-Video-Avatar 1.5 (MIT) quotes 233 s a clip at
480x832 with 8 steps. InfiniteTalk (Apache 2.0) gives no timing. LatentSync (OpenRAIL++) only re-does the lips of footage
of a real person, which we would have to license first ($0.20 up to 40 s on fal).

**Fallback:** if HeyGen says no, Kling on fal with our own voice and a presenter face we generate ($1.69). It costs about
the same, it is the way to "our own characters" later, and its licence must be asked first.

## To check before launch

- HeyGen's written yes for use inside our product, and that a customer may run paid ads with what comes out.
- The real price per second, and the speech price (not in the docs).
- How long an API video takes: time ten of them at different hours.
- Listen and look: English, Hindi and Hinglish, three presenters, product names and prices said aloud.
- Whether a video and its audio can be deleted at HeyGen after we have fetched them, and the hosts they come from.

Sources: https://help.heygen.com/en/articles/10060327-heygen-api-pricing-explained,
https://help.heygen.com/en/articles/9655503, https://www.heygen.com/pricing, https://www.heygen.com/terms,
https://developers.heygen.com/llms.txt, https://developers.heygen.com/docs/reference/create-video.md,
https://developers.heygen.com/docs/reference/get-video.md, https://developers.heygen.com/docs/reference/list-avatar-looks.md,
https://developers.heygen.com/docs/voices/heygen-voice-speech.md, https://developers.heygen.com/docs/pricing-estimate.md,
https://developers.heygen.com/docs/avatar-consent.md, https://developers.heygen.com/docs/models.md,
https://openrouter.ai/heygen/avatar-iv, https://www.hedra.com/api-terms,
https://captions.ai/help/docs/api/pricing.md, https://mirage.app/legal/api/11102025,
https://fal.ai/models/fal-ai/kling-video/ai-avatar/v2/standard,
https://help.synthesia.io/en/articles/6341928-synthesia-video-licensing, https://www.synthesia.io/pricing,
https://www.d-id.com/eula/, https://modal.com/pricing, https://huggingface.co/Wan-AI/Wan2.2-S2V-14B
