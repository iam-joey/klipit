# Phase 6: post to YouTube, TikTok and Facebook

The contract for posting a finished clip from the website. Platform facts:
[youtube-upload.md](integrations/youtube-upload.md), [tiktok-posting.md](integrations/tiktok-posting.md),
[facebook-reels.md](integrations/facebook-reels.md). It is built and **off**; no real platform has ever been called.

## Founder: what to register before anything is switched on

| Platform | Make | Redirect address | Ask for | Review to pass |
| --- | --- | --- | --- | --- |
| YouTube | Google Cloud project, YouTube Data API v3, OAuth "Web" client, consent screen published (not "Testing") | `<API_URL>/api/social/youtube/callback` | `youtube.upload`, `youtube.readonly` | Brand + sensitive-scope verification: **unlisted demo video**, domain in Search Console. Then the quota audit for more than 100 uploads a day |
| TikTok | Developer app with Login Kit and Content Posting API (Direct Post) | `<API_URL>/api/social/tiktok/callback` | `user.info.basic`, `video.publish` | App review with **demo videos** and verified URLs, then the **Direct Post audit** (until it, every post is private) |
| Facebook | Meta app (Business), Facebook Login | `<API_URL>/api/social/facebook/callback` | `pages_show_list`, `pages_read_engagement`, `pages_manage_posts` | Business Verification and App Review, **a screencast per permission**; data deletion instructions URL; app set to Live |

Before submitting any of them:

1. Add to the privacy page: the app uses YouTube API Services (link Google's privacy policy and
   https://myaccount.google.com/permissions); what is kept of a connected account (its name and id, its tokens,
   encrypted) and of posts (title, text, link) and for how long (posts 30 days after they finish; all of it at once on
   disconnect); how to ask for deletion. Add to the terms: using YouTube posting means agreeing to
   https://www.youtube.com/t/terms. (Both pages now say this, marked "Draft — lawyer to check". Meta's data deletion
   instructions address is `/privacy#connected-accounts`.)
2. Set the secrets with `wrangler secret put`: `POSTING_TOKEN_KEY` (`openssl rand -hex 32`),
   `YOUTUBE_CLIENT_SECRET`, `TIKTOK_CLIENT_SECRET`, `FACEBOOK_APP_SECRET`.
3. Put the ids in `wrangler.toml`: `YOUTUBE_CLIENT_ID`, `TIKTOK_CLIENT_KEY`, `FACEBOOK_APP_ID`.
4. Turn on one platform at a time: `*_POST_ENABLED = "true"`, and post one clip to your own account first.

### Risks to decide on first

- **TikTok may refuse the app.** Its guidelines name "an app that copies arbitrary contents from other platforms to
  TikTok" as not acceptable; clips of a YouTube link can be read that way.
- **TikTok is blocked in India.** Its developer pages would not open from the build machine, so its facts are from
  search excerpts. Registering and testing may not be possible from India.
- **YouTube's 100 uploads a day are for all users together** until the audit grants more.

## Switches and secrets

| Name | Kind | Meaning |
| --- | --- | --- |
| `YOUTUBE_POST_ENABLED`, `TIKTOK_POST_ENABLED`, `FACEBOOK_POST_ENABLED` | var, `"false"` | Each platform is offered only with this `"true"`, its id and secret, and a `POSTING_TOKEN_KEY` of 32+ characters |
| `FACEBOOK_COVER_ENABLED` | var, `"false"` | Also asks for `pages_manage_engagement` and `pages_read_user_content`, and sets the cover |
| `POSTING_TOKEN_KEY` | secret | Encrypts tokens and upload progress (AES-256-GCM, bound to the row). Changing it means connecting again |

Off: `GET /api/me` answers `posting: []`, the routes answer `503 not_yet`, the cron does nothing. Disconnecting and
the list of posts still work, and the Account page still shows what is connected.

## What the person does

As in the autopilot (`docs/autopilot.md`): connect an account on the Account page; on a clip press **Post…**; choose
the account, title, description or caption, hashtags, who sees it, the cover, and **Now** or a time; press the button.
Under the clip it says: scheduled, uploading, processing, posted (with a link), not posted (why, **Try again**), or
not sure (**It is there** / **post again**). One account per post. Posting costs no credits.

| | YouTube | TikTok | Facebook |
| --- | --- | --- | --- |
| Accounts | the channel chosen at login | the account | every Page allowed that can be posted to |
| Title | required, ≤100, no `<>` | none (the caption) | ≤100 |
| Text with hashtags | ≤5,000 | ≤2,200 | ≤2,200 |
| Privacy | person chooses | person chooses from the account's own list | public |
| Cover | the clip's cover picture | a second of the video | the clip's, only with `FACEBOOK_COVER_ENABLED` |
| Also | made for kids (chosen) | comment/duet/stitch, brand disclosure, consent line | 3 to 90 s, vertical |
| Most a day | 10 a person, all channels | 15 a person and account | 30 a person and Page |

A video made from an idea is always marked as AI on all three.

The day's limit counts uploads begun (`social_uploads`, kept a day), failed ones too, plus posts due that day: removing
a post or disconnecting does not free it. A start the platform refused without spending anything is not counted (TikTok
and Facebook: any refusal; YouTube: a used-up quota or a dead login, not an invalid request).

## API (all under the signed-in session; `apps/api/src/posting/`)

| Route | Does |
| --- | --- |
| `GET /api/social` | `{platforms, accounts: [{id, platform, name, reconnect}]}` |
| `POST /api/social/:platform/connect` | `{url}` of the platform's login |
| `GET /api/social/:platform/callback` | Takes `code` and a single-use `state` (10 minutes, bound to the person), then `302` to `/account?social=connected|refused|permission|full|signin|failed` |
| `GET /api/social/accounts/:id/options` | `{privacy, cover}`, for TikTok also `{nickname, commentOff, duetOff, stitchOff, maxSeconds}` |
| `DELETE /api/social/accounts/:id` | Revokes (YouTube, TikTok), deletes the tokens and its posts. Facebook is not told: the person removes the app in Facebook's settings |
| `GET /api/posts?jobId=` | `{posts: [{id, accountId, account, platform, jobId, clip, title, state, postAt, note, url}]}` |
| `POST /api/posts` | `{jobId, clip, accountId, title, text, hashtags, privacy, at?, cover?, coverSecond?, ai?, madeForKids?, comment?, duet?, stitch?, yourBrand?, branded?}` → `201` |
| `DELETE /api/posts/:id` | Takes back a waiting post, or removes a finished one; `409` while it is going up |
| `POST /api/posts/:id/retry` | A failed post, once more |
| `POST /api/posts/:id/answer` | `{posted}` for an unsure one |

Others' ids answer 404. A time is at most 29 days ahead and before the clip's files are deleted.

## The worker (the once-a-minute cron)

`social_posts.state`: `waiting` → `sending` → `processing` → `posted`, or `failed`, or `unsure`.

- One worker holds an account at a time (a 20-minute lease, longer than a cron run), up to 10 posts a run.
- What was sent is saved (sealed) **before** the step that cannot be taken back: the upload's address, TikTok's
  `publish_id`, Facebook's "publish was asked". A later run asks the platform where it stands instead of sending again.
- A clip is on an account's way at most once (a unique index over every state but `failed`). `failed` means the
  platform surely does not have it; when that is not sure it is `unsure`, never `failed`.
- A passing trouble: 1, 5, 15 minutes, 1 hour, 2 hours, then given up. A spent daily quota waits 6 hours. A dead login
  marks the account "connect again". With nothing out that could publish, the post goes back to `waiting` and can be
  cancelled. A post that has not begun 2 days after its time is not posted.
- A run takes each account's oldest post before anybody's second, and leaves out accounts another run holds.
- Accounts are looked at every 14 days; one the platform dropped is deleted 14 days after that (YouTube's 30-day rule).
- Needs the Workers paid plan (many calls in one run).

Scheduling is our own queue on all three, though YouTube and Facebook can schedule themselves, so that cancelling
works the same everywhere.

## Data

Tables `social_accounts`, `social_states`, `social_posts`, `social_uploads` (migration `0015_posting.sql`). Tokens exist only sealed in
`social_accounts` and are never logged, exported or sent to the website. Account deletion revokes (not Facebook) and deletes; the
data export lists accounts and posts. Finished posts go after 30 days.

## Open questions for the founder

1. TikTok: offer it for clips of YouTube links too, or only for uploaded files and videos from an idea (safer for the
   audit)?
2. Facebook cover: leave it off (Facebook picks a frame)? Asking for the two extra permissions needs screencasts of
   commenting, which Clipkit does not do, and may fail review. Meta's text for `pages_manage_posts` also expects
   editing and deleting a post, which we do not offer.
3. Posting is free and capped per account (above). Change either?
4. Instagram is not in the website yet (only the Mac app and the autopilot). Add it on this same worker next?

## Not verified

Nothing was sent to any platform; the screens were looked at in a browser on the mock only (desktop and 390 px).
TikTok's facts are from search excerpts. To confirm with real accounts: that each upload request is accepted as built (streamed from storage), the
error reasons, custom covers on Shorts and Reels, and revoking.
