# Edit API: exact requests and responses

For the editor UI (and its mock adapter). Code: `apps/api/src/edits.ts`; the document: `packages/editdoc/src/types.ts`
(examples: `packages/editdoc/test/fixtures/podcast-clip.json`, `ai-hook-first.json`). Why and the engine's part:
`docs/phase2-editing.md`.

All requests: session cookie (`credentials: "include"`), from the website's origin. A body is JSON with
`content-type: application/json`. Another person's edit is 404. While `EDITOR_ENABLED` is not `true`, every route here
answers 503 `not_yet` (a signed-out caller still 401).

## Types

```ts
import type { EditDoc } from "packages/editdoc";

interface Edit {            // the answer of create, get, patch, undo, redo
  id: string;               // 32 hex; `doc.id` is the same
  jobId: string;
  clip: number;             // 1..
  rev: number;              // 0 when new; the same as `doc.rev`
  doc: EditDoc;
  canUndo: boolean;
  canRedo: boolean;
  recipe?: object;          // create and get only: the style the clip was made in. The export keeps of it what a document
                            // cannot say (the title bar, its emoji, a frame), so the preview draws with it too
}                           // header `etag: "<rev>"` (not readable across origins: use `rev`)

interface Media {
  videoUrl: string | null;  // a signed link to the small preview video, good for 30 to 60 minutes; null: there is none
  start: number;            // the second of the source at the video's time 0
  end: number;              // the last second of the source it was made for (0 when there is nothing)
  words: { s: number; e: number; text: string }[]; // said around the clip, in seconds of the source
}

interface ApiError {        // every answer that is not 2xx
  code: string;
  message: string;          // words for the person
  fix: string | null;
  subject: null;
  detail: null;
  // plus, per code: rev, errors, unsupported, balance, needed
}
```

## Routes

| Request | Body | 200 |
|---|---|---|
| `POST /api/edits` | `{ jobId: string, clip: number }` | `Edit` (made the first time, the same one afterwards; `clip` 1 for an `edit_full` job) |
| `GET /api/edits/:id` | | `Edit` |
| `GET /api/edits/:id/media` | | `Media` |
| `DELETE /api/edits/:id` | `{ rev: number }` | `{ ok: true }` (creating again starts the clip over, `rev` 0) |
| `PATCH /api/edits/:id` | `{ rev: number, patch: object, label?: string }` | `Edit` with `rev + 1` |
| `POST /api/edits/:id/undo` | `{ rev: number }` | `Edit` with `rev + 1` |
| `POST /api/edits/:id/redo` | `{ rev: number }` | `Edit` with `rev + 1` |
| `POST /api/edits/:id/render` | `{ rev: number }` | `{ jobId: string, credits: number }` |
| `POST /api/edits/:id/ai` | `{ instruction: string, rev?: number }` | see "AI edit" |
| `GET /api/edits/:id/ai/:jobId` | | see "AI edit" |
| `DELETE /api/edits/:id/ai/:jobId` | | `{ ok: true }` (discards the suggestion, or cancels the job) |

- `patch` is an RFC 7386 merge patch of the `EditDoc` (`null` takes a key away), at most 256 KB. It may not name `assets`,
  `canvas.fps`, `id` or `rev`, or be `canvas: null`. `label` is cut to 80 characters.
- `rev` is the rev the change was made on. `If-Match: "<rev>"` may be sent too, and then wins over the body.
- After a `409 stale_edit`, `GET` the edit again and make the change on what comes back.
- Send one change at a time: wait for the answer before the next (each needs the newest `rev`).
- Something new done after an undo forgets what could be redone. History keeps the newest 200 steps (less when they pass 1 MB).
- One account may keep 200 edits and 50 MB of them (documents and histories). Over that, `413 edits_full`: offer to delete
  edits. An undo that does not grow the document still works.

## Errors

| Status, code | When | Extra |
|---|---|---|
| 400 `bad_input` | ids, `clip` or `rev` missing or wrong; body is not a JSON object | |
| 400 `bad_edit` | the changed document does not pass the validator, or the patch names what may not change | `errors: { path: string, message: string }[]` |
| 401 `not_signed_in` | | `invite_required?: true` |
| 402 `out_of_credits` | render | `balance`, `needed` |
| 402 `daily_cap` | render | |
| 402 `payment_reversed` | render | `owed` |
| 404 `not_found` | no such edit, job or clip, or its files are removed (30 days) | |
| 409 `stale_edit` | `rev` is not the newest | `rev` (the newest; only a hint) |
| 409 `bad_edit` | nothing to undo, or to redo | |
| 410 `clip_gone` | create, render: the clip's files are not there | |
| 410 `source_gone` | render: the upload was removed (7 days) | |
| 413 `bad_edit` / `bad_input` | the document would pass 1 MB / the body is too big | |
| 413 `edits_full` | create, patch, undo, redo: the account's room for edits is used up | |
| 422 `cannot_edit` | create: this clip cannot be made into a document | |
| 422 `unsupported` | render: the export cannot draw some of it yet | `unsupported: string[]`, for example `"texts.t1"` |
| 422 `too_spread` | render: the kept parts lie over 15 minutes apart in the source | |
| 429 `busy` | rate limits (header `retry-after: 300`; renders asked for: 120 an hour), 200 edits kept, 5 renders waiting | |
| 503 `not_yet` | the editor is off (`EDITOR_ENABLED`); render: not switched on (`EDIT_RENDERS`) | |
| 503 `busy` / `service_down` | render: no new jobs right now | |

## AI edit

`Edit` has `ai: boolean`: show the box only when it is true. `instruction` is 1 to 500 characters.

`POST .../ai` answers one of:

- `{ patch, summary, credits: 0, rev }`: done at once (removing filler words or pauses). `patch` is `{}` when there was
  nothing to remove.
- `{ jobId, credits, rev }`: a job. Poll `GET .../ai/:jobId` every 2 seconds. Asking the same again while it works
  answers the same `jobId` with `credits: 0`; anything else is `429 busy`.

`GET .../ai/:jobId` → `{ jobId, status: "working" | "ready" | "failed", rev, patch?, summary?, error?: { code, message, fix } }`.
`rev` is the version that was asked about; a `rev` sent with `POST` that is not the newest is `409 stale_edit`.

The page stops a job it no longer waits for (Stop, leaving the editor, closing or reloading the tab: the `DELETE` is sent
with `keepalive`). A tab closed while the `POST` itself is still unanswered has no `jobId` to stop: that job runs to its
end and is charged, its suggestion is not offered again, and until then another instruction is `429 busy`.

Apply a suggestion with `PATCH /api/edits/:id { rev, patch, label }`, the patch as it came: it is recorded as the AI's.
A `patch` of `{}` changes nothing and `summary` says why. A request that fails after the model has worked on it costs
credits too. Errors of `POST`: as for render (`402`, `429`, `503`).

## The job's page

`GET /api/jobs/:jobId` has `editable: boolean`: offer "Edit" on its clips only when it is true (the editor is on, and the
job is not a render of an edit).

## After render

`GET /api/jobs/:jobId`, polled as for any job:

```ts
{ jobId: string; status: "queued" | "running" | "done" | "failed" | "cancelled"; title: string; createdAt: number;
  queuePosition: number | null; etaSeconds: number | null;
  steps: { name: "fetch" | "transcript" | "pick" | "render" | "finish"; state: "waiting" | "running" | "done" | "failed" }[];
  clips: { n: 1; title: string; seconds: number; previewUrl: string; downloadUrl: string; thumbnailUrl: string }[];
  error: { code: string; message: string; fix: string } | null }
```

A render has one clip. Its `fetch`, `transcript` and `pick` show `done` as soon as `render` starts. `DELETE /api/jobs/:jobId`
cancels it. It is not in `GET /api/jobs`, so keep the `jobId`; asking to render the same `rev` again answers it with
`credits: 0` (a failed or cancelled one is made anew).

## For the mock

Render may answer 503 `not_yet`: show it as "export is coming". The preview may be `videoUrl: null` (clips made before the
engine wrote previews): the editor then draws the words with no picture.
