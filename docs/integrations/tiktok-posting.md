# TikTok posting (Content Posting API, Direct Post)

Read on 2027-01-01. **developers.tiktok.com would not open from the build machine** (TLS refused; TikTok is blocked in
India), so these facts are a search engine's excerpts of the official pages, not the pages themselves. Check each against
the live pages before submitting anything. Nothing was tried against a real or test account. How we use it:
[phase6-posting.md](../phase6-posting.md).

## Login (Login Kit for Web)

- `https://www.tiktok.com/v2/auth/authorize/` with `client_key`, `response_type=code`, `scope` (comma-separated),
  `redirect_uri` (registered, https, no query), `state`. PKCE is for desktop and mobile, not web.
- `POST https://open.tiktokapis.com/v2/oauth/token/` (form): `client_key`, `client_secret`, `grant_type`
  `authorization_code` or `refresh_token`. Revoke: `POST .../v2/oauth/revoke/` with the access token.
- Scopes: `user.info.basic`, `video.publish`.
- Token lifetimes differ between TikTok's pages (24 h and 365 days, or 2 h and 180 days): we read `expires_in` and
  `refresh_expires_in`. A refresh can return a **new refresh token** and the old one then stops working.

## Review and audit

- App review (manual, no promised time): products and scopes, up to 5 demo videos of at most 50 MB showing every scope,
  website, privacy and terms URLs, verified URL properties. Sandbox for testing before.
- **Unaudited apps**: every post is `SELF_ONLY` (private), the account must be private when posting, at most 5 users a
  day. A separate audit of Direct Post lifts this.
- The sharing guidelines refuse: "an app that copies arbitrary contents from other platforms to TikTok", a tool only for
  your own or your team's accounts, and private or unfinished apps. Apps must not add promotional watermarks.

## What the posting screen must do (audit)

- Ask `creator_info` first and show the account's nickname.
- Privacy chosen by the person from the options it gives, **no default**.
- Comment, Duet, Stitch: off until ticked; greyed out where the account turned them off.
- "Disclose commercial content" off by default; on, it offers "Your brand" and "Branded content" (at least one).
  Branded content cannot be private.
- Before the button: "By posting, you agree to TikTok's Music Usage Confirmation" (with branded content: "... Branded
  Content Policy and Music Usage Confirmation").
- A preview of the video, the duration checked against `max_video_post_duration_sec`, and a note that it can take a few
  minutes to appear.

## API

- `POST /v2/post/publish/creator_info/query/` (on `https://open.tiktokapis.com`): `creator_nickname`,
  `creator_username`, `privacy_level_options`, `comment_disabled`, `duet_disabled`, `stitch_disabled`,
  `max_video_post_duration_sec`.
- `POST /v2/post/publish/video/init/` (scope `video.publish`, 6 a minute per token): `post_info` { `title` (the caption,
  2,200 UTF-16 units, hashtags inside), `privacy_level`, `disable_comment`, `disable_duet`, `disable_stitch`,
  `video_cover_timestamp_ms`, `brand_content_toggle`, `brand_organic_toggle`, `is_aigc` }, `source_info` { `source:
  FILE_UPLOAD`, `video_size`, `chunk_size`, `total_chunk_count` }. Gives `publish_id` and `upload_url` (1 hour).
- `PUT upload_url` chunk by chunk, in order, with `Content-Range`; `206` until the last, then `201`. Chunks 5 to 64 MB
  (the last up to 128 MB), `total_chunk_count = floor(size / chunk_size)`, at most 1,000; under 5 MB in one piece.
  TikTok publishes by itself once everything arrived: there is no separate publish call.
- `PULL_FROM_URL` needs a domain we own and verified; storage links are not, so we upload the file.
- `POST /v2/post/publish/status/fetch/` (30 a minute): `PROCESSING_UPLOAD`, `PROCESSING_DOWNLOAD`,
  `SEND_TO_USER_INBOX`, `PUBLISH_COMPLETE`, `FAILED` with `fail_reason`. `publicaly_available_post_id` (their spelling;
  a 64-bit number) only for public posts after moderation, which can take hours.

## Limits

MP4, WebM or MOV, H.264 recommended; 23 to 60 fps; 360 to 4,096 pixels a side; up to 4 GB; up to 10 minutes by API,
but each account has its own limit (3, 5 or 10). About 15 posts a day per account, shared by all apps. No native
scheduling.

## Token storage

Kept encrypted; the new refresh token is saved at once after every refresh.

## Not verified

Everything above, against the live pages (see the top). Also the exact error codes, whether `is_aigc` and the brand
toggles behave as read, and whether TikTok takes a developer registration from India.

## Sources

- https://developers.tiktok.com/doc/content-posting-api-reference-direct-post
- https://developers.tiktok.com/doc/content-posting-api-reference-query-creator-info
- https://developers.tiktok.com/docs/en/content-posting-api-reference-get-video-status
- https://developers.tiktok.com/docs/en/content-posting-api-media-transfer-guide
- https://developers.tiktok.com/docs/en/content-sharing-guidelines
- https://developers.tiktok.com/docs/en/login-kit-web
- https://developers.tiktok.com/docs/en/oauth-user-access-token-management
- https://developers.tiktok.com/docs/en/app-review-guidelines
