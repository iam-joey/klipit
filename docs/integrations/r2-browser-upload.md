# Uploading from the browser straight to R2 (multipart, presigned)

Read on 2026-12-31. Code: `apps/web/src/bridge/cloudUpload.ts`.

## Rules R2 sets

| Thing | Limit |
|---|---|
| Part size | 5 MiB to 5 GiB; only the last part may be smaller |
| Part sizes | all the same except the last |
| Parts | at most 10,000 |
| Object | 5 TiB |
| Unfinished upload | R2 aborts it after 7 days (lifecycle rule, can be changed) |
| Presigned URL | GET, HEAD, PUT, DELETE (no POST); lives 1 second to 7 days; only on the S3 domain, not a custom domain |

The API picks `partSize` and the URLs; the website only slices the file. With 10,000 parts, 16 MiB parts cover 156 GiB.

## CORS the bucket needs

```json
[{ "AllowedOrigins": ["https://<the website>"], "AllowedMethods": ["PUT"], "AllowedHeaders": ["Content-Type"],
   "ExposeHeaders": ["ETag"], "MaxAgeSeconds": 3600 }]
```

- `ExposeHeaders: ETag` is required: completing the upload needs every part's ETag, and without this the page cannot read it.
- If the URL is signed with a `Content-Type`, the browser must send the same one or R2 answers 403. The website sends no `Content-Type` on part uploads
  (the part is sent as a typeless blob), so the API must not sign one.
- An expired URL answers 403 **without CORS headers**, so the page only sees a failed request, the same as being offline. The website reads the expiry out of
  the URL (`X-Amz-Date` + `X-Amz-Expires`) and does not guess from the error.

## Resume

- Network drop: each part is retried with a growing wait; while the browser says it is offline the upload waits for the `online` event. Finished parts are kept.
- Reload or a closed tab: `uploadId`, `partSize` and the finished ETags are kept in `localStorage`, under a SHA-256 of the account and the file's name,
  size and date. No file name and no link is kept; signing out or deleting the account removes it all. Choosing the same file again continues where it
  stopped (the browser cannot reopen a file by itself), with links asked from `GET /api/uploads/:id`.
- The upload gone (the API no longer knows it): the saved state is dropped and a new upload started.

**Fresh links:** part URLs last one hour. `GET /api/uploads/:id` (added by `apps/api`, not in the first contract) signs them again for the same upload, so
a slow or old upload goes on where it stopped. The website asks for them when a link has run out or is refused.

## Downloads

Clip links are on another host than the website, where the `download` attribute of a link is ignored. The presigned GET for `downloadUrl` must therefore set
`response-content-disposition=attachment; filename="…"`. `previewUrl` must not.

## Links

- https://developers.cloudflare.com/r2/objects/multipart-objects/
- https://developers.cloudflare.com/r2/api/s3/presigned-urls/
- https://developers.cloudflare.com/r2/buckets/cors/
