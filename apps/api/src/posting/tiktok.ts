// TikTok: Direct Post. The file goes up in chunks and TikTok publishes by itself once all of it arrived
// (docs/integrations/tiktok-posting.md).
import { secretIsGood, type Env } from "../env";
import {
  code, form, jsonOf, Later, LONG, Reconnect, refused, Rejected, send, theirs, Unsure, withHashtags,
  type Platform, type Run, type Step, type Tokens,
} from "./platform";

const NAME = "TikTok";
const API = "https://open.tiktokapis.com/v2";
const SCOPES = "user.info.basic,video.publish";
const CHUNK = 10 * 1024 * 1024;
/** How long TikTok's upload address works. */
const UPLOAD_SECONDS = 60 * 60;
/** How long we ask before the person has to look for themselves. */
const WAIT_SECONDS = 2 * 60 * 60;

const keys = (env: Env) => ({ client_key: env.TIKTOK_CLIENT_KEY!, client_secret: env.TIKTOK_CLIENT_SECRET! });

const ERRORS: Record<string, string> = {
  unaudited_client_can_only_post_to_private_accounts: "Until TikTok has reviewed Clipkit, it can only post privately, to a private account.",
  privacy_level_option_mismatch: "TikTok no longer offers that privacy choice for this account.",
};

function refusal(status: number, reason: unknown): Error {
  const what = code(reason, status);
  if (what === "access_token_invalid" || what === "scope_not_authorized") return new Reconnect(`${NAME} no longer takes this login.`);
  if (what === "rate_limit_exceeded") return new Later(`${NAME} is busy.`, 60);
  // The account's or our own posts of the day are used up.
  if (what.startsWith("spam_risk") || what === "reached_active_user_cap") return new Later(`${NAME} takes no more posts for today.`, 6 * 60 * 60);
  if (ERRORS[what]) return new Rejected(ERRORS[what]!);
  return refused(NAME, status, reason);
}

/** One call of the API; `raw` is the answer as text, for the ids too long for a number. */
async function call(accessToken: string, path: string, body: unknown): Promise<{ data: Record<string, any>; raw: string }> {
  const response = await send(NAME, `${API}${path}`, {
    method: "POST",
    headers: { authorization: `Bearer ${accessToken}`, "content-type": "application/json; charset=UTF-8" },
    body: JSON.stringify(body),
  });
  const raw = await response.text();
  const parsed = await jsonOf(new Response(raw));
  if (response.ok && (parsed.error?.code ?? "ok") === "ok") return { data: parsed.data ?? {}, raw };
  throw refusal(response.status, parsed.error?.code);
}

export interface Creator {
  nickname: string;
  username: string;
  privacy: string[];
  commentOff: boolean;
  duetOff: boolean;
  stitchOff: boolean;
  maxSeconds: number;
}

/** What the account allows now. TikTok's rules: ask before the screen is shown and before every post. */
export async function creator(accessToken: string): Promise<Creator> {
  const { data } = await call(accessToken, "/post/publish/creator_info/query/", {});
  return {
    nickname: String(data.creator_nickname ?? "").slice(0, 100),
    username: /^[\w.]{1,50}$/.test(data.creator_username) ? data.creator_username : "",
    privacy: Array.isArray(data.privacy_level_options) ? data.privacy_level_options.filter((option: unknown) => typeof option === "string") : [],
    commentOff: data.comment_disabled === true,
    duetOff: data.duet_disabled === true,
    stitchOff: data.stitch_disabled === true,
    maxSeconds: Number(data.max_video_post_duration_sec) || 0,
  };
}

async function token(env: Env, fields: Record<string, string>): Promise<Record<string, any>> {
  const response = await send(NAME, `${API}/oauth/token/`, form({ ...keys(env), ...fields }));
  const body = await jsonOf(response);
  if (response.ok && typeof body.access_token === "string") return body;
  if (body.error === "invalid_grant") throw new Reconnect(`${NAME} no longer takes this login.`);
  throw refused(NAME, response.status, body.error);
}

const tokens = (body: Record<string, any>, before?: string): Tokens => ({
  access: body.access_token,
  // A refresh may hand out a new refresh token; the old one then stops working.
  refresh: typeof body.refresh_token === "string" ? body.refresh_token : before,
  expires: Math.floor(Date.now() / 1000) + (Number(body.expires_in) || 3600),
});

async function init(run: Run, size: number, chunk: number, count: number): Promise<void> {
  const { options, progress } = run;
  const may = await creator(run.token);
  if (!may.privacy.includes(options.privacy)) throw new Rejected(ERRORS.privacy_level_option_mismatch!);
  if (may.maxSeconds && options.seconds > may.maxSeconds) throw new Rejected(`This account can post at most ${may.maxSeconds} seconds on ${NAME}.`);
  const { data } = await call(run.token, "/post/publish/video/init/", {
    post_info: {
      title: withHashtags(run.text, options.hashtags),
      privacy_level: options.privacy,
      disable_comment: may.commentOff || !options.comment,
      disable_duet: may.duetOff || !options.duet,
      disable_stitch: may.stitchOff || !options.stitch,
      video_cover_timestamp_ms: Math.round(options.coverSecond * 1000),
      brand_content_toggle: options.branded === true,
      brand_organic_toggle: options.yourBrand === true,
      is_aigc: options.ai,
    },
    source_info: { source: "FILE_UPLOAD", video_size: size, chunk_size: chunk, total_chunk_count: count },
  });
  if (typeof data.publish_id !== "string") throw new Later(`${NAME} answered something we cannot read.`);
  progress.uploadUrl = theirs(NAME, data.upload_url, "tiktokapis.com");
  progress.publishId = data.publish_id;
  progress.chunk = 0;
  progress.started = run.now;
  progress.username = may.username;
  await run.save();
}

async function upload(run: Run): Promise<void> {
  const { progress } = run;
  const size = await run.video.size();
  // Chunks of 10 MB; what is left over goes with the last one, and a small file goes whole.
  const chunk = size < CHUNK ? size : CHUNK;
  const count = Math.floor(size / chunk);
  // The address stopped working before everything was there, so nothing can have been published: begin again.
  if (progress.publishId && run.now - (progress.started ?? 0) >= UPLOAD_SECONDS) progress.publishId = undefined;
  if (!progress.publishId) {
    const uncount = await run.begin();
    await init(run, size, chunk, count).catch(async (error: unknown) => {
      // TikTok did not take the post on: nothing of the account's day is spent.
      if (!progress.publishId) await uncount();
      throw error;
    });
  }
  for (let at = progress.chunk ?? 0; at < count; at++) {
    const offset = at * chunk;
    const length = at === count - 1 ? size - offset : chunk;
    // With the last chunk TikTok has everything, and publishes.
    if (at === count - 1) {
      progress.sent = true;
      await run.save();
    }
    const response = await send(
      NAME,
      progress.uploadUrl!,
      {
        method: "PUT",
        headers: { "content-type": "video/mp4", "content-length": String(length), "content-range": `bytes ${offset}-${offset + length - 1}/${size}` },
        body: await run.video.part(offset, length),
      },
      LONG,
    );
    if (![200, 201, 206].includes(response.status)) throw refused(NAME, response.status, "upload");
    progress.chunk = at + 1;
    await run.save();
  }
}

export const tiktok: Platform = {
  label: NAME,
  enabled: (env) => env.TIKTOK_POST_ENABLED === "true" && !!env.TIKTOK_CLIENT_KEY && !!env.TIKTOK_CLIENT_SECRET && secretIsGood(env.POSTING_TOKEN_KEY),

  async authorizeUrl(env, redirect, state) {
    const query = new URLSearchParams({ client_key: env.TIKTOK_CLIENT_KEY!, response_type: "code", scope: SCOPES, redirect_uri: redirect, state });
    return `https://www.tiktok.com/v2/auth/authorize/?${query}`;
  },

  async connect(env, redirect, authCode) {
    const body = await token(env, { grant_type: "authorization_code", code: authCode, redirect_uri: redirect });
    if (typeof body.open_id !== "string" || !String(body.scope ?? "").split(",").includes("video.publish")) {
      throw new Rejected("Allow Clipkit to post on TikTok's screen.");
    }
    const may = await creator(body.access_token);
    return [{ externalId: body.open_id, name: may.nickname || may.username || "TikTok account", tokens: tokens(body) }];
  },

  refresh: async (env, before) => tokens(await token(env, { grant_type: "refresh_token", refresh_token: before.refresh ?? "" }), before.refresh),

  check: async (_env, accessToken) => {
    const may = await creator(accessToken);
    return may.nickname || may.username || "TikTok account";
  },

  async revoke(env, held) {
    // An access token that has ended revokes nothing: a new one is fetched first.
    const live = held.expires > Date.now() / 1000 ? held : tokens(await token(env, { grant_type: "refresh_token", refresh_token: held.refresh ?? "" }), held.refresh);
    await send(NAME, `${API}/oauth/revoke/`, form({ ...keys(env), token: live.access }));
  },

  async step(run): Promise<Step> {
    const { progress } = run;
    if (!progress.sent) {
      await upload(run);
      progress.waiting = run.now;
      await run.save();
      return { done: false, wait: 30 };
    }
    // The answer to the last chunk was lost: ask what became of it.
    if (!progress.waiting) {
      progress.waiting = run.now;
      await run.save();
    }
    // TikTok has the file: a refusal to say is not a refusal to post, so it is never "failed", which would send it again.
    const { data, raw } = await call(run.token, "/post/publish/status/fetch/", { publish_id: progress.publishId }).catch((error: unknown) => {
      throw error instanceof Rejected ? new Unsure(error.message) : error;
    });
    if (data.status === "PUBLISH_COMPLETE") {
      // Their spelling. The id is given for a public post that has passed their check; it is too long for a number.
      const id = /"publicaly_available_post_id"\s*:\s*\[\s*"?(\d+)/.exec(raw)?.[1];
      if (id && progress.username) return { done: true, url: `https://www.tiktok.com/@${progress.username}/video/${id}` };
      return { done: true, url: null, note: "It can take a few minutes to show on your profile." };
    }
    if (data.status === "FAILED") throw new Rejected(`${NAME} could not post it (${code(data.fail_reason, "no reason given")}).`);
    if (run.now - progress.waiting! > WAIT_SECONDS) throw new Unsure(`${NAME} has not said what became of it.`);
    return { done: false, wait: 30 };
  },
};
