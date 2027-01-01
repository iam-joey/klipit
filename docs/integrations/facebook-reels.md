# Facebook Reels (Graph API, Reels Publishing)

Read on 2027-01-01 from the official docs (Graph API v27.0). Nothing was tried against a real or test account. How we
use it: [phase6-posting.md](../phase6-posting.md). Instagram's side of Meta's rules: `docs/autopilot.md`.

## Login (Facebook Login)

- `https://www.facebook.com/v27.0/dialog/oauth` with `client_id`, `redirect_uri` (listed under Valid OAuth redirect
  URIs), `state`, `response_type=code`, `scope`.
- `GET https://graph.facebook.com/v27.0/oauth/access_token` with the code and the app secret; then the same address with
  `grant_type=fb_exchange_token` for a long-lived user token (about 60 days).
- `GET /me/accounts` with it gives each Page's own token, which has **no fixed expiry**.
- `appsecret_proof` (HMAC-SHA256 of the token with the app secret) on every call.

## Permissions and review

- Needed: `pages_show_list`, `pages_read_engagement`, `pages_manage_posts`. A custom cover also needs
  `pages_manage_engagement` and `pages_read_user_content` (the thumbnails endpoint).
- Reels go to **Pages only**, always public.
- For people without a role on the app: Advanced Access, so **App Review and Business Verification**. Each permission
  needs a use description and a screencast of the whole login and what it is used for (for `pages_manage_posts` Meta's
  text says creating, editing and deleting a post).
- A data deletion instructions URL (or callback) and a privacy policy that says how to ask for deletion.

## Publishing

1. `POST /v27.0/{page-id}/video_reels` `upload_phase=start` → `video_id`, `upload_url`.
2. `POST https://rupload.facebook.com/video-upload/v27.0/{video-id}` with `Authorization: OAuth {page token}`,
   `offset`, `file_size`, the bytes as the body. Resume from `status.uploading_phase.bytes_transfered`.
   (A `file_url` header instead of bytes needs a host whose robots.txt lets `facebookexternalhit` in.)
3. `POST /v27.0/{page-id}/video_reels` `upload_phase=finish`, `video_id`, `video_state` `PUBLISHED`, `SCHEDULED` or
   `DRAFT`, `description` (hashtags inside), `title`, `is_ai_generated`, `scheduled_publish_time` (10 minutes to 29 days
   ahead; we use our own queue).

`GET /v27.0/{video-id}?fields=status`: `video_status`, `uploading_phase`, `processing_phase`, `publishing_phase`
(`publish_status`: `draft`, `scheduled`, `published`, `error`).

## Limits

- 3 to 90 seconds, 9:16, at least 540×960 (1080×1920 recommended), 24 to 60 fps, H.264/H.265 with AAC.
- **30 API posts a day per Page.**
- Cover: `POST /v27.0/{video-id}/thumbnails` (`source`, `is_preferred=true`), up to 10 MB.

## Token storage

Only the Page's token is kept, encrypted. The user token is used once and dropped.

## Not verified

Whether the thumbnails endpoint applies to Reels; whether posts of an app in Development mode are public; revoking a
Page's token alone (disconnect deletes our copy; the person removes the app under Facebook's Business Integrations).

## Sources

- https://developers.facebook.com/docs/video-api/guides/reels-publishing
- https://developers.facebook.com/docs/graph-api/reference/video/thumbnails
- https://developers.facebook.com/docs/facebook-login/guides/advanced/manual-flow
- https://developers.facebook.com/docs/facebook-login/guides/access-tokens/get-long-lived
- https://developers.facebook.com/docs/graph-api/guides/secure-requests
- https://developers.facebook.com/docs/development/create-an-app/app-dashboard/data-deletion-callback
- https://developers.facebook.com/documentation/development/permissions
