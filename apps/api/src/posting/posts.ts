// A post is a saved record of one clip going to one account (docs/phase6-posting.md, as in docs/autopilot.md): it waits
// for its time, goes up, waits for the platform, and is posted, failed, or (the answer to publishing was lost) unsure,
// and then only the person can say. A clip is never posted twice to the same account.
import { audit } from "../audit";
import { randomHex } from "../crypto";
import { now, type Env } from "../env";
import { badInput, json, notFound, Problem, readJson, text, type Context } from "../http";
import { limit } from "../ratelimit";
import { requireUser } from "../session";
import { accessToken, connector, ownAccount, reach } from "./accounts";
import type { Options, PlatformName } from "./platform";
import { creator } from "./tiktok";

const DAY = 24 * 60 * 60;
/** How far ahead a post can be planned. The clip's files must also still be there then (30 days after its job). */
const MOST_AHEAD = 29 * DAY;
const KEPT_DAYS = 30;
/** What one account may be given in a day: TikTok and Facebook set theirs; YouTube's 100 are for all users together. */
export const A_DAY: Record<PlatformName, number> = { youtube: 10, tiktok: 15, facebook: 30 };
export const YOUTUBE_A_DAY_IN_ALL = 100;

/**
 * The person's uploads begun within a day of `at` to one account (however often it was connected), or for YouTube, whose
 * quota all users share, to any of their channels. The arguments are SQL.
 */
export const uploadsSql = (platform: string, externalId: string, userId: string, at: string) =>
  `(SELECT COUNT(*) FROM social_uploads u WHERE u.user_id = ${userId} AND u.platform = ${platform} AND (${platform} = 'youtube' OR u.external_id = ${externalId})
     AND u.at > ${at} - ${DAY} AND u.at < ${at} + ${DAY})`;

/** The same, and the posts due within that day whose upload has not begun. */
const takenSql = (platform: string, externalId: string, userId: string, at: string) =>
  `(${uploadsSql(platform, externalId, userId, at)} + (SELECT COUNT(*) FROM social_posts p JOIN social_accounts a ON a.id = p.account_id
     WHERE p.user_id = ${userId} AND p.platform = ${platform} AND (${platform} = 'youtube' OR a.external_id = ${externalId})
     AND p.state IN ('waiting', 'sending') AND p.progress IS NULL AND p.post_at > ${at} - ${DAY} AND p.post_at < ${at} + ${DAY}))`;

const dayFull = (platform: PlatformName) => new Problem(429, "busy", `That account has its ${A_DAY[platform]} posts for the day.`, "Choose a later day.");
const MOST_TITLE = 100;
const MOST_TEXT: Record<PlatformName, number> = { youtube: 5000, tiktok: 2200, facebook: 2200 };
const MOST_HASHTAGS = 30;

export interface PostRow {
  id: string;
  user_id: string;
  account_id: string;
  platform: PlatformName;
  job_id: string;
  clip: number;
  title: string;
  text: string;
  options_json: string;
  state: "waiting" | "sending" | "processing" | "posted" | "failed" | "unsure";
  post_at: number;
  attempts: number;
  note: string | null;
  url: string | null;
  created_at: number;
}

const shown = (row: PostRow & { account_name: string | null }) => ({
  id: row.id,
  accountId: row.account_id,
  account: row.account_name,
  platform: row.platform,
  jobId: row.job_id,
  clip: row.clip,
  title: row.title,
  state: row.state,
  postAt: new Date(row.post_at * 1000).toISOString(),
  note: row.note,
  url: row.url,
});

const SHOWN = "SELECT p.*, a.name AS account_name FROM social_posts p LEFT JOIN social_accounts a ON a.id = p.account_id";

async function one(env: Env, userId: string, id: string) {
  const row = await env.DB.prepare(`${SHOWN} WHERE p.id = ?1 AND p.user_id = ?2`).bind(id, userId).first<PostRow & { account_name: string | null }>();
  if (!row) throw notFound();
  return row;
}

/** `GET /api/posts?jobId=`: the newest 100, of one video when asked. */
export async function listPosts(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const jobId = context.url.searchParams.get("jobId");
  const { results } = await context.env.DB.prepare(`${SHOWN} WHERE p.user_id = ?1 AND (?2 IS NULL OR p.job_id = ?2) ORDER BY p.created_at DESC, p.rowid DESC LIMIT 100`)
    .bind(user.id, jobId)
    .all<PostRow & { account_name: string | null }>();
  return json({ posts: results.map(shown) });
}

/** Words as hashtags, without the `#`: letters, marks, numbers and `_` of any script. */
export function hashtags(value: unknown): string[] {
  const words = text(value).split(/[\s,#]+/u).filter(Boolean);
  if (words.length > MOST_HASHTAGS) throw badInput(`Use at most ${MOST_HASHTAGS} hashtags.`);
  if (words.some((word) => !/^[\p{L}\p{M}\p{N}_]{1,100}$/u.test(word))) throw badInput("A hashtag is letters, numbers and _ only.");
  return [...new Set(words)];
}

const clean = (value: unknown) => text(value).replace(/[^\P{Cc}\n]/gu, "").trim();

function words(platform: PlatformName, body: Record<string, unknown>): { title: string; text: string; tags: string[] } {
  const title = clean(body.title).replace(/\n+/g, " ");
  const caption = clean(body.text);
  const tags = hashtags(body.hashtags);
  const whole = [caption, tags.map((tag) => `#${tag}`).join(" ")].filter(Boolean).join("\n\n");
  if ([...title].length > MOST_TITLE) throw badInput(`Use a title of at most ${MOST_TITLE} characters.`);
  if (platform === "youtube") {
    if (!title) throw badInput("Give the video a title.");
    if (/[<>]/.test(title + whole)) throw badInput("YouTube does not take < or > in a title or description.");
    if (tags.join(",").length > 450) throw badInput("Use fewer or shorter hashtags.");
  }
  // YouTube counts a description in bytes; the others in UTF-16 units, never more lenient than characters.
  if ((platform === "youtube" ? new TextEncoder().encode(whole).length : whole.length) > MOST_TEXT[platform]) throw badInput(`Use at most ${MOST_TEXT[platform]} characters, hashtags included.`);
  return { title, text: caption, tags };
}

interface ClipRow {
  seconds: number;
  kind: string;
  source_json: string;
  finished_at: number | null;
}

async function clipOf(env: Env, userId: string, jobId: string, clip: number): Promise<ClipRow> {
  const row = await env.DB.prepare(
    `SELECT c.seconds, j.kind, j.source_json, j.finished_at FROM clips c JOIN jobs j ON j.id = c.job_id
     WHERE c.job_id = ?1 AND c.n = ?2 AND c.user_id = ?3 AND j.purged_at IS NULL`,
  )
    .bind(jobId, clip, userId)
    .first<ClipRow>();
  if (!row) throw notFound();
  return row;
}

function when(value: unknown, finished: number | null): number {
  const at = now();
  if (value === undefined || value === null || value === "") return at;
  const asked = typeof value === "string" ? Math.floor(Date.parse(value) / 1000) : Number.NaN;
  if (!Number.isFinite(asked) || asked < at - 5 * 60) throw badInput("Choose a time from now on.");
  const last = Math.min(at + MOST_AHEAD, finished ? finished + KEPT_DAYS * DAY - 60 * 60 : at + MOST_AHEAD);
  if (asked > last) throw badInput("Choose an earlier time: a post can wait at most until the clip's files are deleted, 30 days after it was made.");
  return Math.max(at, asked);
}

const yes = (value: unknown) => value === true;

/**
 * `POST /api/posts {jobId, clip, accountId, title, text, hashtags, privacy, at?, cover?, coverSecond?, ai?, madeForKids?,
 * comment?, duet?, stitch?, yourBrand?, branded?}`. Pressing the button is the consent: nothing is ever posted that the
 * person did not ask for, with these words.
 */
export async function createPost(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request, ctx } = context;
  const body = await readJson(request);
  const account = await ownAccount(env, user.id, text(body.accountId));
  connector(env, account.platform);
  const platform = account.platform;
  if (account.broken) throw new Problem(409, "reconnect", "That account has to be connected again.", "Connect it again on your Account page.");
  await limit(env.DB, `posts:write:${user.id}`, 60, 60 * 60);

  const jobId = text(body.jobId);
  const n = Number(body.clip);
  const clip = await clipOf(env, user.id, jobId, n);
  const source = JSON.parse(clip.source_json) as { auto?: { format?: string } };
  const wide = source.auto?.format === "16:9";
  const { title, text: caption, tags } = words(platform, body);
  const privacy = text(body.privacy);
  const allowed = platform === "youtube" ? ["public", "unlisted", "private"] : platform === "facebook" ? ["public"] : null;
  if (allowed && !allowed.includes(platform === "facebook" ? privacy || "public" : privacy)) throw badInput("Choose who can see it.");
  const coverSecond = Number(body.coverSecond ?? 0);
  if (!(coverSecond >= 0 && coverSecond <= clip.seconds)) throw badInput("Choose a cover moment inside the video.");
  const options: Options = {
    privacy: platform === "facebook" ? "public" : privacy,
    cover: yes(body.cover),
    coverSecond,
    // A video from an idea is AI's work, and is said to be.
    ai: clip.kind === "faceless" || yes(body.ai),
    hashtags: tags,
    seconds: clip.seconds,
    wide,
  };

  if (platform === "youtube") {
    if (typeof body.madeForKids !== "boolean") throw badInput("Say whether the video is made for kids.");
    options.madeForKids = body.madeForKids;
  }
  if (platform === "facebook") {
    if (wide || clip.seconds < 3 || clip.seconds > 90) throw badInput("A Facebook Reel is vertical and 3 to 90 seconds long.");
  }
  if (platform === "tiktok") {
    const may = await reach(env, account, async () => creator(await accessToken(env, account)));
    if (!may.privacy.includes(privacy)) throw badInput("Choose who can see it.");
    if (may.maxSeconds && clip.seconds > may.maxSeconds) throw badInput(`This account can post at most ${may.maxSeconds} seconds on TikTok.`);
    Object.assign(options, {
      comment: yes(body.comment) && !may.commentOff,
      duet: yes(body.duet) && !may.duetOff,
      stitch: yes(body.stitch) && !may.stitchOff,
      yourBrand: yes(body.yourBrand),
      branded: yes(body.branded),
    });
    if (options.branded && privacy === "SELF_ONLY") throw badInput("Branded content cannot be private on TikTok.");
  }

  const at = when(body.at, clip.finished_at);
  const id = randomHex(16);
  // Counted inside the statement, so that requests at once cannot pass the day's limit together.
  const added = await env.DB.prepare(
    `INSERT INTO social_posts (id, user_id, account_id, platform, job_id, clip, title, text, options_json, state, post_at, next_at, created_at, updated_at)
     SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'waiting', ?10, ?10, ?11, ?11
     WHERE ${takenSql("?4", "?13", "?2", "?10")} < ?12
     ON CONFLICT DO NOTHING`,
  )
    .bind(id, user.id, account.id, platform, jobId, n, title, caption, JSON.stringify(options), at, now(), A_DAY[platform], account.external_id)
    .run();
  if (!added.meta.changes) {
    const there = await env.DB.prepare("SELECT 1 FROM social_posts WHERE account_id = ?1 AND job_id = ?2 AND clip = ?3 AND state <> 'failed'").bind(account.id, jobId, n).first();
    if (there) throw new Problem(409, "bad_input", "This clip is already posted, or waiting to be, on that account.");
    throw dayFull(platform);
  }
  ctx.waitUntil(audit(env, "post_create", user.id));
  return json(shown(await one(env, user.id, id)), 201);
}

/** `DELETE /api/posts/:id`: takes back a post that is not going up now, or removes a finished one from the list. */
export async function deletePost(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, params } = context;
  await one(env, user.id, params.id!);
  const gone = await env.DB.prepare("DELETE FROM social_posts WHERE id = ?1 AND user_id = ?2 AND lease_until <= ?3 AND state NOT IN ('sending', 'processing')")
    .bind(params.id!, user.id, now())
    .run();
  if (!gone.meta.changes) throw new Problem(409, "bad_input", "That post is going up now.");
  return json({ ok: true });
}

async function again(env: Env, userId: string, post: PostRow, from: "failed" | "unsure"): Promise<void> {
  const account = await ownAccount(env, userId, post.account_id);
  const full = await env.DB.prepare(`SELECT ${takenSql("?1", "?2", "?3", "?4")} >= ?5 AS yes`)
    .bind(post.platform, account.external_id, userId, now(), A_DAY[post.platform])
    .first<{ yes: number }>();
  // Each upload is counted again where it begins (worker.ts), so requests at once cannot pass the limit either.
  if (full!.yes) throw dayFull(post.platform);
  try {
    const changed = await env.DB.prepare(
      `UPDATE social_posts SET state = 'waiting', post_at = ?3, next_at = ?3, attempts = 0, progress = NULL, note = NULL, finished_at = NULL, updated_at = ?3
       WHERE id = ?1 AND user_id = ?2 AND state = ?4`,
    )
      .bind(post.id, userId, now(), from)
      .run();
    if (!changed.meta.changes) throw new Problem(409, "bad_input", "That post has changed meanwhile.");
  } catch (error) {
    if (error instanceof Error && error.message.includes("UNIQUE")) throw new Problem(409, "bad_input", "This clip is already posted, or waiting to be, on that account.");
    throw error;
  }
}

/** `POST /api/posts/:id/retry`: a failed post, once more, now. */
export async function retryPost(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, params } = context;
  const post = await one(env, user.id, params.id!);
  connector(env, post.platform);
  await clipOf(env, user.id, post.job_id, post.clip);
  await limit(env.DB, `posts:write:${user.id}`, 60, 60 * 60);
  await again(env, user.id, post, "failed");
  return json(shown(await one(env, user.id, post.id)));
}

/** `POST /api/posts/:id/answer {posted}`: for an unsure post, what the person saw on the platform. */
export async function answerPost(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, params, request } = context;
  const post = await one(env, user.id, params.id!);
  const { posted } = await readJson(request);
  if (typeof posted !== "boolean") throw badInput("Say whether it is there.");
  if (post.state !== "unsure") throw new Problem(409, "bad_input", "That post has changed meanwhile.");
  if (posted) {
    await env.DB.prepare("UPDATE social_posts SET state = 'posted', note = NULL, progress = NULL, finished_at = ?3, updated_at = ?3 WHERE id = ?1 AND user_id = ?2 AND state = 'unsure'")
      .bind(post.id, user.id, now())
      .run();
  } else {
    connector(env, post.platform);
    await clipOf(env, user.id, post.job_id, post.clip);
    await limit(env.DB, `posts:write:${user.id}`, 60, 60 * 60);
    await again(env, user.id, post, "unsure");
  }
  return json(shown(await one(env, user.id, post.id)));
}
