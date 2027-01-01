// Facebook Pages: a Reel, uploaded and then published (docs/integrations/facebook-reels.md).
import { hmacHex } from "../crypto";
import { secretIsGood, type Env } from "../env";
import {
  jsonOf, Later, LONG, Reconnect, refused, Rejected, send, theirs, Unsure, withHashtags,
  type Found, type Platform, type Run, type Step,
} from "./platform";

const NAME = "Facebook";
const VERSION = "v27.0";
const GRAPH = `https://graph.facebook.com/${VERSION}`;
const SCOPES = ["pages_show_list", "pages_read_engagement", "pages_manage_posts"];
const COVER_SCOPES = ["pages_manage_engagement", "pages_read_user_content"];
/** How long publishing may take before the person has to look for themselves. */
const WAIT_SECONDS = 2 * 60 * 60;
/** Meta's codes for trouble that passes. */
const PASSING = [1, 2, 4, 17, 32, 341, 613];

async function fail(response: Response): Promise<Error> {
  const error = (await jsonOf(response)).error ?? {};
  if (error.code === 190) return new Reconnect(`${NAME} no longer takes this login.`);
  if (error.is_transient === true || PASSING.includes(error.code)) return new Later(`${NAME} is busy.`, 15 * 60);
  return refused(NAME, response.status, error.code);
}

/** `appsecret_proof`: that the call comes from our server, not from someone who got hold of a token. */
const signed = async (env: Env, token: string) => ({ access_token: token, appsecret_proof: await hmacHex(env.FACEBOOK_APP_SECRET!, token) });

async function get(env: Env, path: string, query: Record<string, string>, token?: string): Promise<Record<string, any>> {
  const all = new URLSearchParams({ ...query, ...(token ? await signed(env, token) : {}) });
  const response = await send(NAME, `${GRAPH}${path}?${all}`, { method: "GET" });
  if (!response.ok) throw await fail(response);
  return jsonOf(response);
}

async function post(env: Env, path: string, fields: Record<string, string>, token: string, file?: ArrayBuffer): Promise<Record<string, any>> {
  const body = new FormData();
  for (const [name, value] of Object.entries({ ...fields, ...(await signed(env, token)) })) body.set(name, value);
  if (file) body.set("source", new Blob([file], { type: "image/jpeg" }), "cover.jpg");
  const response = await send(NAME, `${GRAPH}${path}`, { method: "POST", body });
  if (!response.ok) throw await fail(response);
  return jsonOf(response);
}

const digits = (value: unknown) => (typeof value === "string" && /^\d{1,30}$/.test(value) ? value : null);

const status = async (run: Run) => (await get(run.env, `/${run.progress.videoId}`, { fields: "status" }, run.token)).status ?? {};

async function upload(run: Run): Promise<void> {
  const { progress, env } = run;
  const size = await run.video.size();
  let offset = 0;
  if (!progress.videoId) {
    const uncount = await run.begin();
    try {
      const made = await post(env, `/${run.externalId}/video_reels`, { upload_phase: "start" }, run.token);
      if (!digits(made.video_id)) throw new Later(`${NAME} answered something we cannot read.`);
      progress.uploadUrl = theirs(NAME, made.upload_url, "facebook.com");
      progress.videoId = made.video_id;
    } catch (error) {
      // No Reel was begun: nothing of the Page's day is spent.
      await uncount();
      throw error;
    }
    await run.save();
  } else {
    const at = (await status(run)).uploading_phase ?? {};
    if (at.status === "complete" || at.status === "completed") return;
    offset = Math.min(size, Math.max(0, Number(at.bytes_transfered ?? at.bytes_transferred) || 0));
  }
  const response = await send(
    NAME,
    progress.uploadUrl!,
    {
      method: "POST",
      headers: { authorization: `OAuth ${run.token}`, offset: String(offset), file_size: String(size), "content-length": String(size - offset) },
      body: await run.video.from(offset),
    },
    LONG,
  );
  if (!response.ok) throw await fail(response);
  if ((await jsonOf(response)).success !== true) throw new Later(`The upload to ${NAME} did not finish.`);
}

async function cover(run: Run): Promise<string | undefined> {
  if (!run.options.cover || run.env.FACEBOOK_COVER_ENABLED !== "true") return undefined;
  const picture = await run.video.cover();
  if (!picture) return "The clip has no cover picture; Facebook chose a frame.";
  try {
    await post(run.env, `/${run.progress.videoId}/thumbnails`, { is_preferred: "true" }, run.token, picture);
  } catch {
    return "Facebook did not take the cover.";
  }
}

export const facebook: Platform = {
  label: NAME,
  enabled: (env) => env.FACEBOOK_POST_ENABLED === "true" && !!env.FACEBOOK_APP_ID && !!env.FACEBOOK_APP_SECRET && secretIsGood(env.POSTING_TOKEN_KEY),

  async authorizeUrl(env, redirect, state) {
    const scope = [...SCOPES, ...(env.FACEBOOK_COVER_ENABLED === "true" ? COVER_SCOPES : [])].join(",");
    const query = new URLSearchParams({ client_id: env.FACEBOOK_APP_ID!, redirect_uri: redirect, state, response_type: "code", scope });
    return `https://www.facebook.com/${VERSION}/dialog/oauth?${query}`;
  },

  async connect(env, redirect, code) {
    const app = { client_id: env.FACEBOOK_APP_ID!, client_secret: env.FACEBOOK_APP_SECRET! };
    const short = await get(env, "/oauth/access_token", { ...app, redirect_uri: redirect, code });
    const long = await get(env, "/oauth/access_token", { ...app, grant_type: "fb_exchange_token", fb_exchange_token: String(short.access_token) });
    // Each Page's own token, from a long-lived login, has no end date. The person's token is used here and dropped.
    const pages = (await get(env, "/me/accounts", { fields: "id,name,access_token,tasks", limit: "50" }, String(long.access_token))).data;
    const found: Found[] = (Array.isArray(pages) ? pages : [])
      .filter((page) => digits(page.id) && typeof page.access_token === "string" && (!Array.isArray(page.tasks) || page.tasks.includes("CREATE_CONTENT")))
      .map((page) => ({ externalId: page.id, name: String(page.name ?? "Facebook Page").slice(0, 100), tokens: { access: page.access_token, expires: 0 } }));
    if (!found.length) throw new Rejected("No Facebook Page you can post to was allowed. Reels go to Pages only.");
    return found;
  },

  check: async (env, token, page) => String((await get(env, `/${page}`, { fields: "name" }, token)).name ?? "Facebook Page").slice(0, 100),

  async step(run): Promise<Step> {
    const { progress, env } = run;
    if (!progress.sent) {
      if (!progress.uploaded) {
        await upload(run);
        progress.uploaded = true;
        await run.save();
      }
      // "Publish" is asked for once: noted first, so that a lost answer is looked up instead of asked again.
      progress.sent = true;
      progress.waiting = run.now;
      await run.save();
      await post(
        env,
        `/${run.externalId}/video_reels`,
        {
          upload_phase: "finish",
          video_id: progress.videoId!,
          video_state: "PUBLISHED",
          title: run.title,
          description: withHashtags(run.text, run.options.hashtags),
          is_ai_generated: String(run.options.ai),
        },
        run.token,
      );
      return { done: false, wait: 30 };
    }
    // "Publish" was asked for: a refusal to say what became of it is never "failed", which would send it again.
    const now = await status(run).catch((error: unknown) => {
      throw error instanceof Rejected ? new Unsure(error.message) : error;
    });
    if (now.publishing_phase?.publish_status === "published") {
      return { done: true, url: `https://www.facebook.com/reel/${progress.videoId}`, note: await cover(run) };
    }
    const phases = [now.processing_phase?.status, now.publishing_phase?.status, now.publishing_phase?.publish_status];
    if (phases.includes("error") || ["error", "upload_failed", "expired"].includes(now.video_status)) {
      throw new Rejected(`${NAME} could not publish the video.`);
    }
    if (run.now - (progress.waiting ?? run.now) > WAIT_SECONDS) throw new Unsure(`${NAME} has not said what became of it.`);
    return { done: false, wait: 30 };
  },
};
