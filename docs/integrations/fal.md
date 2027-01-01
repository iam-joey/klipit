# fal.ai (the pictures of a faceless video)

Read on 2027-01-01 from the services' own pages. **No key was used and nothing was called.** Prices change: read them
again before launch.

**Pick: Z-Image Turbo on fal.ai**, $0.005 a megapixel. Portrait 720x1280 is 0.92 megapixels (billed as 1), scaled up by
the render. A 60-second video of 15 pictures: **$0.075**; with the most retries allowed (20): $0.10.

| | fal: Z-Image Turbo | fal: FLUX.1 schnell | Replicate: flux-schnell | OpenRouter: FLUX.2 klein 4B |
|---|---|---|---|---|
| Price | $0.005 a megapixel | $0.003 a megapixel | $0.003 an image | $0.014 an image |
| 15 pictures | $0.075 | $0.045 | $0.045 | $0.21 |
| Commercial use | "Commercial use permitted"; model Apache 2.0 | "personal and commercial use" | the model's licence | the model's licence |
| Safety checker | on by default, and `has_nsfw_concepts` in the answer | the same | not read | not read |
| New account needed | yes | yes | yes | no, we have one |

Z-Image Turbo is picked over schnell for its quality at a small extra cost; **that is from reputation, not from our own
comparison**. Before launch draw the same 20 lines with both (and klein) and look.

## API

- `POST https://queue.fal.run/fal-ai/z-image/turbo` (schnell: `fal-ai/flux/schnell`), header `Authorization: Key <key>`.
- `prompt`, `image_size` `{width, height}`, `num_inference_steps` (1 to 8), `seed`, `num_images`, `output_format`,
  `enable_safety_checker` (default true; leave it on), `sync_mode`.
- Answer: `images[{url, width, height, content_type}]`, `has_nsfw_concepts[]`, `seed`. A flagged picture may come back black.
- `sync_mode: true` returns the picture as a data URI and keeps it out of the request history. Use it.
- Send `X-Fal-Store-IO: 0` (request contents are otherwise kept; the docs say 90 days in one place and 30 in another) and
  `X-Fal-Object-Lifecycle-Preference: {"expiration_duration_seconds": 3600}` (files are otherwise kept for ever and public).

## Their rules

- Not allowed: deepfakes and impersonation; a person's likeness against their rights; copyright or trade mark violations;
  extreme gore; sexual content involving minors or a person's likeness without consent; self-harm; illegal content.
- Terms: what we send stays ours, and they claim no rights in the pictures; they promise nothing about originality; they
  may use anonymised usage data, which may be derived from inputs, to make their services and models.
- The terms do not speak plainly of selling what is made in a product of ours. **Ask fal before launch.**
- Nothing in their rules asks for an AI label; ours does (docs/phase3-faceless.md).

Sources: https://fal.ai/models/fal-ai/z-image/turbo, https://fal.ai/models/fal-ai/z-image/turbo/api,
https://fal.ai/models/fal-ai/flux/schnell/api, https://fal.ai/terms, https://fal.ai/legal/acceptable-use-policy,
https://fal.ai/docs/documentation/model-apis/common-parameters, https://huggingface.co/Tongyi-MAI/Z-Image-Turbo,
https://replicate.com/pricing, https://openrouter.ai/api/v1/images/models/black-forest-labs/flux.2-klein-4b/endpoints
