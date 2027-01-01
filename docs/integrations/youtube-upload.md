# YouTube upload (YouTube Data API v3)

Read on 2027-01-01 from the official docs. Nothing was tried against a real or test account. How we use it:
[phase6-posting.md](../phase6-posting.md).

## Login (Google OAuth 2.0, web server)

- Authorize at `https://accounts.google.com/o/oauth2/v2/auth` with `response_type=code`, `access_type=offline` (without
  it no refresh token), `prompt=consent` (a refresh token comes only with consent), `state`, and PKCE
  (`code_challenge`, `S256`).
- Exchange and refresh at `https://oauth2.googleapis.com/token`; revoke at `https://oauth2.googleapis.com/revoke`.
- Scopes we ask: `youtube.upload` (upload, thumbnail) and `youtube.readonly` (`channels.list?mine=true`, which
  `youtube.upload` does not cover, and processing status). Both are **sensitive** scopes.
- A refresh token stops working when the user revokes it, after 6 months unused, past 100 live tokens per account and
  client, and **after 7 days while the OAuth screen is "Testing"** with an external user type.

## Verification and audit

- Publish the OAuth screen and pass brand verification, then sensitive-scope verification: a demo video (English consent
  screen, app name, the client id visible in the address bar, every scope in use, uploaded to YouTube as unlisted), a
  justification per scope, a privacy policy on the home page's domain, and the domain verified in Search Console. Up to
  10 days.
- Unverified: a warning screen and a lifetime cap of 100 new users, which is not reset.
- Since 2026-11-02 videos uploaded by an unaudited API project are **no longer forced to private**
  (revision history). An audit is still needed to get more quota.

## Quota

- `videos.insert`: its own bucket, **100 uploads a day for the whole project** (all users together), 100 a minute.
- Everything else: 10,000 units a day. `videos.list` and `channels.list` cost about 1, `thumbnails.set` about 50.
- More: the "Audit and Quota Extension Form", audit first.
- A channel also has its own daily upload limit (number not published).

## Upload

- Resumable: `POST https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status` with
  `X-Upload-Content-Length` and `X-Upload-Content-Type`, the video resource as JSON. The `Location` header is the session
  address; `PUT` the bytes there. `201` with the video when done.
- After a break: `PUT` with `Content-Range: bytes */SIZE`. `308` with `Range` says how far it got; `200/201` that it is
  done; `404` that the session is gone. `500/502/503/504`: wait and resume.
- Up to 256 GB, `video/*`.

## Text, privacy, scheduling

- Title: 100 characters, no `<` or `>`. Description: 5,000. Tags: 500 characters together.
- `status.privacyStatus`: `public`, `unlisted`, `private`. `status.selfDeclaredMadeForKids`.
  `status.containsSyntheticMedia` discloses altered or synthetic content.
- `status.publishAt` schedules a `private` video natively (we do not use it: our own queue works the same for all three).
- `notifySubscribers` defaults to true.

## Shorts and covers

- Square or vertical and up to 3 minutes is a Short; nothing to set.
- `thumbnails.set` (`/upload/youtube/v3/thumbnails/set?videoId=`): JPEG or PNG, up to 50 MB (2 MB for the Movies
  category). For Shorts call it only after processing succeeded. Custom thumbnails need the channel's phone
  verification, else it is refused.

## Developer policies that shape the app

- The privacy policy says the app uses YouTube API Services, links Google's privacy policy and
  https://myaccount.google.com/permissions; the terms link https://www.youtube.com/t/terms.
- The person sees which channel, chooses title, description and privacy, and presses the button themselves. Nothing they
  typed is changed without their consent.
- A way to disconnect that revokes the token; that data is deleted within 7 days.
- Stored API data is refreshed or deleted within **30 days**; check now and then that tokens still work.

## Token storage

Access token about 1 hour, refresh token until revoked. Both are kept encrypted (see the contract).

## Not verified

Whether `youtube.readonly` is enough for `processingDetails`; the exact error reasons; whether `thumbnails.set` works
on every Short.

## Sources

- https://developers.google.com/youtube/v3/docs/videos/insert
- https://developers.google.com/youtube/v3/docs/videos
- https://developers.google.com/youtube/v3/docs/thumbnails/set
- https://developers.google.com/youtube/v3/docs/channels/list
- https://developers.google.com/youtube/v3/guides/using_resumable_upload_protocol
- https://developers.google.com/youtube/data/revision_history
- https://developers.google.com/youtube/data/guides/quota_and_compliance_audits
- https://developers.google.com/youtube/terms/developer-policies
- https://developers.google.com/identity/protocols/oauth2
- https://developers.google.com/identity/protocols/oauth2/web-server
- https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification
- https://support.google.com/youtube/answer/15424877
- https://support.google.com/cloud/answer/7454865
