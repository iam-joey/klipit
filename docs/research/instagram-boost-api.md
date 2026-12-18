# Boosting a posted Reel with Meta's Marketing API

Written 2026-12-18 for step 3 of the Instagram stats plan (the "Boost" button). Everything here comes from Meta's public docs (links below).
**Nothing in this file was tried against real Meta**: Clipkit's tests run against a fake Meta server and nothing was ever spent.
Where a doc is silent or I had to guess, it says "unverified".

## The flow (what Clipkit sends, in order)

All calls go to `https://graph.facebook.com/v23.0/...` (the version the rest of Clipkit uses) with the person's **user** token with `ads_management` +
`ads_read` in an `Authorization: Bearer` header. (The Page token that posts Reels cannot manage ads, so Boost keeps a second, user-level token.)
Meta's docs now show v27.0 in examples; v23.0 was current when Clipkit's Graph code was written and is still inside Meta's two-year window.

| # | Call | Fields Clipkit sends |
|---|------|----------------------|
| 1 | `GET /me/adaccounts` | `fields=name,currency,account_status`. Only `account_status=1` (ACTIVE) is selectable. Ad account ids come as `act_123`. |
| 2 | `POST /act_<AD_ACCOUNT>/campaigns` | `name`, `objective`, `special_ad_categories=[]`, `status=PAUSED` |
| 3 | `POST /act_<AD_ACCOUNT>/adsets` | `name`, `campaign_id`, `status=PAUSED`, `billing_event=IMPRESSIONS`, `optimization_goal`, `destination_type=INSTAGRAM_PROFILE` (profile goals), `promoted_object={"page_id": <Page linked to the IG account>}`, `bid_strategy=LOWEST_COST_WITHOUT_CAP`, `lifetime_budget`, `start_time`, `end_time`, `targeting` |
| 4 | `POST /act_<AD_ACCOUNT>/adcreatives` | `name`, `object_id=<page id>`, `instagram_user_id=<IG user id>`, `source_instagram_media_id=<media id of the posted Reel>`, `call_to_action={"type":"VIEW_INSTAGRAM_PROFILE","value":{"link":"https://www.instagram.com/<user>/"}}` (profile goals only) |
| 5 | `POST /act_<AD_ACCOUNT>/ads` | `name`, `adset_id`, `creative={"creative_id": ...}`, `status=PAUSED` |
| 6 | activate: `POST /<AD_ID>`, then `/<ADSET_ID>`, then `/<CAMPAIGN_ID>` | `status=ACTIVE` (campaign last, so nothing can deliver until everything is on) |
| later | `GET /<AD_ID>?fields=effective_status,ad_review_feedback,issues_info` and `GET /<AD_ID>/insights` | status and results |
| pause / stop | `POST /<CAMPAIGN_ID>` | `status=PAUSED` / `status=ARCHIVED` |
| clean-up after a failure | `DELETE /<id>` for each object made (campaign last-ish: ad, creative, ad set, campaign), `POST status=PAUSED` if a delete is refused | |

Marketing API object-valued parameters (`targeting`, `promoted_object`, `creative`, `call_to_action`, `special_ad_categories`) are sent as JSON strings in the form body.

## Objective: why OUTCOME_TRAFFIC + PROFILE_VISIT

The founder's goal is "Instagram profile visits". Meta's *Instagram Profile Visit Ads* guide is the one place that names it:
objectives supported are `OUTCOME_TRAFFIC` and `OUTCOME_ENGAGEMENT`; ad set must have `destination_type=INSTAGRAM_PROFILE`, `billing_event=IMPRESSIONS`,
`promoted_object.page_id`, and `optimization_goal` is **`PROFILE_VISIT` for OUTCOME_TRAFFIC** and **`PROFILE_AND_PAGE_ENGAGEMENT` for OUTCOME_ENGAGEMENT**.
Special ad categories are not supported for these (must be empty / `NONE`). The call to action must be `VIEW_INSTAGRAM_PROFILE`.

So Clipkit offers three goals in the dialog:

| Goal in the dialog | Objective | optimization_goal | destination_type | Status |
|---|---|---|---|---|
| **Profile visits** (default) | `OUTCOME_TRAFFIC` | `PROFILE_VISIT` | `INSTAGRAM_PROFILE` | Documented, but the guide says **"limited availability"**: creating these through the API may be refused for some ad accounts. |
| **Followers and profile activity** | `OUTCOME_ENGAGEMENT` | `PROFILE_AND_PAGE_ENGAGEMENT` | `INSTAGRAM_PROFILE` | Same guide, same "limited availability" note. |
| **Likes and comments on the reel** | `OUTCOME_ENGAGEMENT` | `POST_ENGAGEMENT` | none (not sent) | Standard boost-a-post shape; *unverified* which destination Meta wants for it (the ODAX mapping table was not reachable). |

Clipkit never silently switches goal: if Meta refuses the chosen one, everything made so far is cleaned up and the dialog says "Meta did not allow *Profile visits*
for this ad account; pick another goal." (Switching goal changes who sees the ad and what is counted, so the person decides.)

## Budget: lifetime budget, not daily budget

The dialog asks for a daily amount and a number of days (default INR 100 x 2). Clipkit sends **`lifetime_budget = daily x days`** with an `end_time`, not `daily_budget`.
Reason: Meta may spend up to about 25% more than a daily budget on a single day (it balances over the week), so "INR 100/day for 2 days" can cost more than INR 200.
A lifetime budget is a hard total for the ad set's whole run, so "You'll spend at most INR 200" is true. (Meta's docs: `lifetime_budget` requires `end_time`; a daily budget is only
allowed for ad sets running longer than 24 hours.)

* **Units**: budgets are in the **minor unit of the ad account's currency** (INR: paise, so INR 200 is `20000`; USD: cents). Zero-decimal currencies (JPY, KRW, VND, CLP, ISK, PYG, UGX) are sent as is. Clipkit only accepts whole major-unit amounts. The list of zero-decimal currencies is *unverified*; any currency not on it is treated as x100.
* **Minimum**: Meta enforces a minimum budget per currency (`GET /act_<id>/minimum_budgets`, field `min_daily_budget` on the account). Clipkit does not pre-check it; Meta's refusal text is shown as is.
* **Times**: `start_time` = now + 1 minute, `end_time` = start + days x 24 h, as UTC Unix timestamps.

## Targeting

```json
{
  "geo_locations": {"countries": ["IN"]},
  "age_min": 18, "age_max": 34,
  "publisher_platforms": ["instagram"],
  "instagram_positions": ["stream", "reels", "explore"],
  "targeting_automation": {"advantage_audience": 0}
}
```
* Instagram placements: `publisher_platforms=["instagram"]`; valid `instagram_positions` are `stream, story, explore, reels, explore_home, ig_search` (explore needs stream). Omitted = all Instagram placements.
* `targeting_automation.advantage_audience` is, I believe, required from v23.0 (Advantage audience on/off); `0` keeps the age range strict. *Unverified*, the reference page did not list it. If Meta does not want it, its error text will say so.
* EU countries need `dsa_payor` / `dsa_beneficiary` on the ad set unless saved as ad account defaults. Clipkit does not send them: boosting to the EU is *not supported* in this version (Clipkit refuses EU country codes with a plain message).

## Campaign details
* `special_ad_categories` is **required** (an array). Clipkit sends `[]`. Anything about housing / jobs / credit / politics needs a different flow; Clipkit's podcast and gaming reels are not those, but Meta's reviewers decide, not us.
* `status` on create may only be `ACTIVE` or `PAUSED`. Clipkit always creates `PAUSED` and only flips to `ACTIVE` after campaign, ad set, creative and ad all exist.
* Setting `PAUSED` on a campaign pauses its ad sets and ads (they show `CAMPAIGN_PAUSED`).
* Budget is at ad set level (not campaign budget optimization).

## Using an existing Reel as the ad ("Use posts as Instagram ads")
* Creative fields for an Instagram post: `object_id` (the Page id), `instagram_user_id`, `source_instagram_media_id` (the media id Clipkit saved when it published), optional `call_to_action`.
* Supported sources: a single photo, video, carousel, **reel** or active Story. IGTV is not.
* **"Media posts containing copyrighted musics or interactive elements such as filters can not be boosted."** Clipkit's exported Reels are voice-only (songs are added by hand in Instagram, which would make that Reel un-boostable). The post must be a plain Clipkit export.
* Eligibility can be checked first with the `boost_eligibility_info` field on the media (`GET /<media-id>?fields=boost_eligibility_info`). *Unverified* shape; Clipkit does not call it; Meta's refusal text shows if a Reel is not eligible.
* For ad creatives with an Instagram account **and** a Page, the Page must be the one the Instagram account is connected to (that is the `page_id` Clipkit already stores per account).

## Must the Instagram account be linked?
Yes: a Page-connected Instagram professional (Business or Creator) account, not private, with a profile picture. You need at least the **Advertiser** role on that Page.
The Page-connected account does not have to be added to the ad account separately ("you can use any ad account you have access to"). Clipkit's `instagram_business_account` from `me/accounts` is exactly this case.
The ad account needs a **payment method** (`funding_source`): "Without one, ads can still be created but won't deliver", so the ad will sit as `PENDING_BILLING_INFO` until the founder adds one in Ads Manager.

## Permissions
* `ads_management` (create / change ads) and `ads_read` (read results). The existing login asks for neither: **Set up Boost** runs a second login that asks for the normal scopes **plus** these two, with `auth_type=rerequest` so Facebook asks again about permissions it was told "no" to before.
* In the Meta app: add the **Marketing API** product, or Facebook says "Invalid Scopes". An app in *development mode* can use `ads_management` (Standard access) on ad accounts the app's admins / developers own or are assigned to, without App Review. Boosting for other people (the open-source / sold app) needs Advanced Access via App Review and Business Verification. That is for later.
* Missing/expired permission shows up as Graph error code 10, 200-299 or 190; Clipkit turns each into "Set up Boost" (run the permission login again).

## Reading results
* Review state: `GET /<AD_ID>?fields=effective_status,configured_status,ad_review_feedback,issues_info`. `effective_status` of an ad: `ACTIVE, PAUSED, DELETED, PENDING_REVIEW, DISAPPROVED, PREAPPROVED, PENDING_BILLING_INFO, CAMPAIGN_PAUSED, ARCHIVED, ADSET_PAUSED, IN_PROCESS, WITH_ISSUES`. Mapping: PENDING_REVIEW / IN_PROCESS / PREAPPROVED = in review; ACTIVE = running (finished once past `end_time`); DISAPPROVED = rejected, reason from `ad_review_feedback.global` (policy -> explanation) or `issues_info[].error_message` (shapes *unverified*); PENDING_BILLING_INFO = needs a payment method; PAUSED / CAMPAIGN_PAUSED / ADSET_PAUSED = paused.
* Results: `GET /<AD_ID>/insights?fields=spend,reach,impressions,clicks,inline_link_clicks,actions,date_preset=maximum`. `spend` is in major units (a decimal string such as `"42.50"`). Needs `ads_read`.
* **Profile visits**: the insights page lists `actions` / `cost_per_action_type` (arrays of `{action_type, value}`) but names no profile-visit action type. Clipkit looks for `instagram_profile_visits`, `profile_visit`, `ig_profile_visit` (unverified guesses) and, if none is there, falls back to `inline_link_clicks`/`clicks` and says so. *This is the first thing to check on the first real boost.*
* Cost per result = spend / result, computed by Clipkit (Meta's own `cost_per_result` field was not in the docs I could read).
* The docs say insights are estimated and "may evolve", so numbers can change after the fact.

## Money safety in Clipkit (not Meta's rules, ours)
1. Nothing is ever boosted automatically; only the dialog's confirm button starts one, and the Rust side re-checks the confirmed total.
2. A "most I'll ever spend per boost" limit (default INR 500) that the engine enforces, not only the dialog.
3. Everything is created `PAUSED`; activation is a separate last step; a failure anywhere deletes what was made.
4. One boost per post at a time, and each dialog submit carries a key, so a double click or a retry cannot make two.
5. A boost that was being created when the app closed is cleaned up (deleted / paused) the next time the app opens.
6. Lifetime budget (hard total) rather than daily budget.

## Sources
* Campaign reference (objectives, special_ad_categories, status): https://developers.facebook.com/docs/marketing-api/reference/ad-campaign-group/
* Ad set reference (budgets, optimization goals, destination types): https://developers.facebook.com/docs/marketing-api/reference/ad-campaign/
* Instagram profile visit ads: https://developers.facebook.com/documentation/ads-commerce/marketing-api/ad-creative/profile-visit-ads/instagram-profile-visit
* Ad creative reference: https://developers.facebook.com/docs/marketing-api/reference/ad-creative/
* Use posts as Instagram ads: https://developers.facebook.com/documentation/ads-commerce/instagram/ads-api/guides/use-posts-as-ads
* Page-connected Instagram accounts: https://developers.facebook.com/documentation/ads-commerce/instagram/ads-api/guides/pages-ig-account
* Instagram ads get started (placements): https://developers.facebook.com/docs/marketing-api/guides/instagramads/get-started
* Ad destination types: https://developers.facebook.com/docs/marketing-api/adset/destination_type/
* Ad (adgroup) reference, effective_status: https://developers.facebook.com/documentation/ads-commerce/marketing-api/reference/adgroup.md
* Ad account reference (account_status, currency, min_daily_budget): https://developers.facebook.com/documentation/ads-commerce/marketing-api/reference/ad-account.md
* Ad insights reference: https://developers.facebook.com/documentation/ads-commerce/graph-api/reference/adgroup/insights.md
* Insights API overview: https://developers.facebook.com/docs/marketing-api/insights/
