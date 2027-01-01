# B-roll (stock video)

Engine: `crates/engine/src/broll`. Status (January 2027): moments, search, download and the edit document patch are
built and tested with fakes. **No key has been used and neither service has been called.**

## Services, from their own pages

| | Pexels | Pixabay |
|---|---|---|
| Use in a paid product, in users' exports | Allowed by the licence: free, commercial, may be modified | Allowed by the Content License, may be adapted |
| Not allowed | Selling or giving out unaltered copies; stock or wallpaper platforms; people shown badly or offensively; implied endorsement; use in a trade mark | Giving out a video "on a Standalone basis"; commercial use of visible trade marks for goods and services; immoral, illegal or misleading use, above all of people; use in a trade mark |
| API rules | Show a prominent link to Pexels; credit the videographer when possible ("Video by NAME on Pexels"); do not copy Pexels' core functions; do not work around limits | Cache answers for 24 hours; no systematic mass downloads; no permanent hotlinking of images; storing videos on our own server is recommended |
| Credit required by the licence | No | No |
| Rate limit | 200 an hour, 20,000 a month; more for free with attribution | 100 a minute per key; HTTP 429 over it |
| Key | `Authorization` header | `key` in the address (so addresses are never logged) |

**Pexels says new API key issuance is paused** (pexels.com/api, read 1 January 2027). Unless we already hold a key,
start with Pixabay alone; the code uses whichever keys are set.

Sources: pexels.com/api, pexels.com/api/documentation, pexels.com/license, pexels.com/terms-of-service,
pixabay.com/service/license-summary, pixabay.com/service/terms, pixabay.com/api/docs.

**Not verified** (check before launch):
- pixabay.com/api/docs answered 429 to us: its cache, limit, hotlinking and hosting lines above come from search
  results quoting that page, which may be old. Whether it also asks us to show the source beside search results.
- Pexels' help pages refused us (403). Its documentation shows `player.vimeo.com` file links; live ones are commonly on
  `videos.pexels.com`, which the documentation does not state. Both are allowed as download hosts; a redirect to any
  other host is refused, so a first real key has to show that the links work.
- Neither page says anything about AI-chosen use. A lawyer should read the two licences with our terms.

## What we do because of this

- The export composes the footage with the person's video and captions. Never offer the downloaded files on their own
  (no "download this b-roll", no public link to one).
- Keep the credit of every insert (`Credit`: service, id, page, author, query) with the edit, and show "Videos from
  Pexels / Pixabay" with links where inserts are listed or swapped. Worth adding the credit line to the export's
  post caption as an option.
- The person must be told that stock footage may show recognisable people, brands or places, and that they answer for
  how their video uses it.
- Privacy: only a query of at most five words leaves (nothing else of the transcript). List both services with the
  processors.

## Keys

`CLIPKIT_PEXELS_KEY`, `CLIPKIT_PIXABAY_KEY`: operator keys, on the machine that runs the step (and, without the prefix, the
API's secrets for search). Never a person's.

## Placement rules

From reference reels of the "podcast with B-roll" kind (81 reels in the study: a shot lasts about 1.8 s, the picture
follows the phrase, captions stay on top). Four were looked at frame by frame for this. Those reels cut far more than we
should by default with stock footage, so the numbers are on the calm side:

| Rule | Value |
|---|---|
| Length of an insert | 1.2 to 3.0 s, from the start of a word to the end of a word |
| Speaker first and last | none in the first 1.5 s or the last 1.5 s |
| Speaker between two inserts | at least 2.5 s (also from any overlay already there) |
| How many | one for every 5 s at most, never over 8 |
| How much of the video | at most 35% |
| Across an edit cut | never: an insert stays inside one segment |

The model only names words by number and a search query; the engine applies the rules. Spend cap: $0.10 a clip
(about one request, under $0.02 for a one minute clip at list price).

## In the edit document

No new item type: a new `video` asset and an `overlays` item, so the limits of `packages/editdoc` apply as they are.

```json
{"assets": {"broll_pixabay_42": {"kind": "video", "width": 1080, "height": 1920, "duration": 11.2, "fps": 30}},
 "overlays": {"broll1": {"asset": "broll_pixabay_42", "from": {"src": 41.2, "asset": "main", "seg": "s2"},
              "to": {"src": 43.1, "asset": "main", "seg": "s2"}, "in": 0, "fit": "cover", "volume": 0}}}
```

Anchored to the source, an insert moves with its words when the clip is cut again. B-roll fills the video's frame and is silent;
the export puts the captions above it. An overlay whose asset id starts with `broll_` is a b-roll insert.
Remove: `{"overlays": {"broll1": null}}`. Swap: search the credit's query again without the ids already used, add the
new asset and point the overlay at it (`swapBrollPatch`, `removeOverlayPatch` in `packages/editdoc`).

## Turning it on

The API, the Modal step and the editor's panel are built (`docs/phase2-editing.md`, "API: b-roll"), tested with fakes.

1. Keys: Worker secrets `PIXABAY_KEY` and/or `PEXELS_KEY` (search and preview); the Modal secret `clipkit-stock` with
   `CLIPKIT_PIXABAY_KEY` / `CLIPKIT_PEXELS_KEY` (the step). The secret has to exist before a deploy, empty or not.
2. Apply migration `0013_broll.sql`, then set `BROLL_ENABLED="true"`.
3. Before that: the "Not verified" lines above, and **the gallery**. People search the footage we kept, which a lawyer
   should hold against both services' "no stock platform" and "no standalone copies" rules. There is no download button,
   but a search answers with a signed link to the whole file, which a signed-in person can save. If that is too much,
   the search can stop listing the gallery and only use it to fetch no video twice.
4. The live links: a first real key has to show that downloads and previews work (see the hosts above).

Not done: the credit line as an option in the export's post caption.
