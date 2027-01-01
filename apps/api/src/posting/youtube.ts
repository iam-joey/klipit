// YouTube: a resumable upload, then the wait for processing and the cover (docs/integrations/youtube-upload.md).
import { createHash } from "node:crypto";
import { secretIsGood, type Env } from "../env";
import {
  form, jsonOf, Later, LONG, Reconnect, refused, Rejected, send, theirs, Unsure, withHashtags,
  type Platform, type Run, type Step, type Tokens,
} from "./platform";

const NAME = "YouTube";
const TOKEN_URL = "https://oauth2.googleapis.com/token";
const API = "https://www.googleapis.com/youtube/v3";
const UPLOAD = "https://www.googleapis.com/upload/youtube/v3";
const SCOPES = ["https://www.googleapis.com/auth/youtube.upload", "https://www.googleapis.com/auth/youtube.readonly"];
/** Longer than this a vertical video is not a Short. */
const SHORT_SECONDS = 180;
/** How long we wait for YouTube's processing before the post counts as done without its cover. */
const PROCESSING_SECONDS = 60 * 60;

const keys = (env: Env) => ({ client_id: env.YOUTUBE_CLIENT_ID!, client_secret: env.YOUTUBE_CLIENT_SECRET! });
const bearer = (token: string) => ({ authorization: `Bearer ${token}` });

/** A limit already reached: the call was turned away without using any of it. */
class Full extends Later {}

/** The reason of an API error, such as `quotaExceeded`. */
async function fail(response: Response): Promise<Error> {
  const body = await jsonOf(response);
  const reason = body.error?.errors?.[0]?.reason ?? body.error?.status;
  // The day's uploads of the whole project are used up: wait for the next day.
  if (reason === "quotaExceeded" || reason === "rateLimitExceeded") {
    return new Full(`${NAME} takes no more uploads for now.`, 6 * 60 * 60);
  }
  // The channel's own daily limit: the request still used the shared quota, so it stays counted.
  if (reason === "uploadLimitExceeded") return new Later(`${NAME} takes no more uploads from this channel today.`, 6 * 60 * 60);
  return refused(NAME, response.status, reason);
}

async function token(env: Env, fields: Record<string, string>): Promise<Record<string, any>> {
  const response = await send(NAME, TOKEN_URL, form({ ...keys(env), ...fields }));
  const body = await jsonOf(response);
  if (response.ok && typeof body.access_token === "string") return body;
  if (body.error === "invalid_grant") throw new Reconnect(`${NAME} no longer takes this login.`);
  throw refused(NAME, response.status, body.error);
}

const expires = (body: Record<string, any>) => Math.floor(Date.now() / 1000) + (Number(body.expires_in) || 3600);

async function channel(accessToken: string): Promise<{ id: string; name: string }> {
  const response = await send(NAME, `${API}/channels?part=snippet&mine=true`, { headers: bearer(accessToken) });
  if (!response.ok) throw await fail(response);
  const found = (await jsonOf(response)).items?.[0];
  if (typeof found?.id !== "string") throw new Rejected("That Google account has no YouTube channel. Make one on YouTube first.");
  return { id: found.id, name: String(found.snippet?.title ?? "YouTube channel").slice(0, 100) };
}

/** Where the upload stands: finished (the video's id), or how many bytes YouTube has. */
async function ask(run: Run, url: string, size: number): Promise<{ videoId: string } | { offset: number } | null> {
  const response = await send(NAME, url, { method: "PUT", headers: { ...bearer(run.token), "content-range": `bytes */${size}` } });
  if (response.status === 200 || response.status === 201) return { videoId: await idOf(response) };
  if (response.status === 308) {
    const last = /-(\d+)$/.exec(response.headers.get("range") ?? "")?.[1];
    return { offset: last === undefined ? 0 : Number(last) + 1 };
  }
  if (response.status === 404 || response.status === 410) return null;
  throw await fail(response);
}

async function idOf(response: Response): Promise<string> {
  const id = (await jsonOf(response)).id;
  if (typeof id !== "string" || !/^[\w-]{5,30}$/.test(id)) throw new Later(`${NAME} answered something we cannot read.`);
  return id;
}

async function upload(run: Run): Promise<string> {
  const { progress, options } = run;
  const size = await run.video.size();
  let offset = 0;
  if (progress.uploadUrl) {
    // Once everything was sent, a refusal to say where the upload stands is not a refusal of the video.
    const at = await ask(run, progress.uploadUrl, size).catch((error: unknown) => {
      throw progress.sent && error instanceof Rejected ? new Unsure(error.message) : error;
    });
    if (at && "videoId" in at) return at.videoId;
    if (at) offset = at.offset;
    else {
      // The session is gone. Had all of it been sent, the video may be there.
      if (progress.sent) throw new Unsure(`The upload to ${NAME} was lost at the very end.`);
      progress.uploadUrl = undefined;
    }
  }
  if (!progress.uploadUrl) {
    const uncount = await run.begin();
    const snippet = {
      title: run.title,
      description: withHashtags(run.text, options.hashtags),
      tags: options.hashtags,
      categoryId: "22",
    };
    const status = { privacyStatus: options.privacy, selfDeclaredMadeForKids: options.madeForKids === true, containsSyntheticMedia: options.ai };
    const response = await send(NAME, `${UPLOAD}/videos?uploadType=resumable&part=snippet,status`, {
      method: "POST",
      headers: {
        ...bearer(run.token),
        "content-type": "application/json; charset=UTF-8",
        "x-upload-content-length": String(size),
        "x-upload-content-type": "video/mp4",
      },
      body: JSON.stringify({ snippet, status }),
    });
    if (!response.ok) {
      const error = await fail(response);
      // YouTube charges the shared quota for a request it turns down as invalid, but not for these.
      if (error instanceof Full || error instanceof Reconnect) await uncount();
      throw error;
    }
    progress.uploadUrl = theirs(NAME, response.headers.get("location"), "googleapis.com");
    offset = 0;
  }
  progress.sent = true;
  await run.save();
  const response = await send(
    NAME,
    progress.uploadUrl,
    {
      method: "PUT",
      headers: {
        ...bearer(run.token),
        "content-type": "video/mp4",
        "content-length": String(size - offset),
        ...(offset ? { "content-range": `bytes ${offset}-${size - 1}/${size}` } : {}),
      },
      body: await run.video.from(offset),
    },
    LONG,
  );
  if (response.status === 200 || response.status === 201) return idOf(response);
  if (response.status === 308) throw new Later(`The upload to ${NAME} stopped part way.`);
  throw await fail(response);
}

const watch = (run: Run, id: string) =>
  !run.options.wide && run.options.seconds <= SHORT_SECONDS ? `https://www.youtube.com/shorts/${id}` : `https://www.youtube.com/watch?v=${id}`;

/** The cover, if it can be set; a sentence about it if not. */
async function cover(run: Run, id: string): Promise<string | undefined> {
  if (!run.options.cover) return undefined;
  const picture = await run.video.cover();
  if (!picture) return "The clip has no cover picture; YouTube chose a frame.";
  const response = await send(NAME, `${UPLOAD}/thumbnails/set?videoId=${id}&uploadType=media`, {
    method: "POST",
    headers: { ...bearer(run.token), "content-type": "image/jpeg" },
    body: picture,
  });
  return response.ok ? undefined : "YouTube did not take the cover. Custom covers need a phone-verified channel.";
}

export const youtube: Platform = {
  label: NAME,
  enabled: (env) => env.YOUTUBE_POST_ENABLED === "true" && !!env.YOUTUBE_CLIENT_ID && !!env.YOUTUBE_CLIENT_SECRET && secretIsGood(env.POSTING_TOKEN_KEY),

  async authorizeUrl(env, redirect, state, verifier) {
    const challenge = createHash("sha256").update(verifier).digest("base64url");
    const query = new URLSearchParams({
      client_id: env.YOUTUBE_CLIENT_ID!,
      redirect_uri: redirect,
      response_type: "code",
      scope: SCOPES.join(" "),
      access_type: "offline",
      prompt: "consent",
      state,
      code_challenge: challenge,
      code_challenge_method: "S256",
    });
    return `https://accounts.google.com/o/oauth2/v2/auth?${query}`;
  },

  async connect(env, redirect, code, verifier) {
    const body = await token(env, { grant_type: "authorization_code", code, redirect_uri: redirect, code_verifier: verifier });
    // Each permission can be unticked on Google's screen.
    const granted = String(body.scope ?? "").split(" ");
    if (typeof body.refresh_token !== "string" || !SCOPES.every((scope) => granted.includes(scope))) {
      throw new Rejected("Allow both YouTube permissions on Google's screen.");
    }
    const { id, name } = await channel(body.access_token);
    return [{ externalId: id, name, tokens: { access: body.access_token, refresh: body.refresh_token, expires: expires(body) } }];
  },

  async refresh(env, tokens: Tokens) {
    const body = await token(env, { grant_type: "refresh_token", refresh_token: tokens.refresh ?? "" });
    return { access: body.access_token, refresh: body.refresh_token ?? tokens.refresh, expires: expires(body) };
  },

  check: async (_env, accessToken) => (await channel(accessToken)).name,

  async revoke(_env, tokens) {
    await send(NAME, "https://oauth2.googleapis.com/revoke", form({ token: tokens.refresh ?? tokens.access }));
  },

  async step(run): Promise<Step> {
    const { progress } = run;
    if (!progress.videoId) {
      progress.videoId = await upload(run);
      progress.uploadUrl = undefined;
      progress.waiting = run.now;
      await run.save();
      return { done: false, wait: 30 };
    }
    const id = progress.videoId;
    const response = await send(NAME, `${API}/videos?part=status,processingDetails&id=${id}`, { headers: bearer(run.token) });
    if (!response.ok) {
      const error = await fail(response);
      // YouTube has the video whatever it says about being asked after it: never "failed", which would send it again.
      if (!(error instanceof Rejected)) throw error;
      return { done: true, url: watch(run, id), note: "YouTube has it; we could not check on it." };
    }
    const video = (await jsonOf(response)).items?.[0];
    // Not "failed": an empty answer does not prove it is gone, and trying again would send it twice.
    if (!video) throw new Unsure(`${NAME} does not show the video.`);
    const uploaded = video.status?.uploadStatus;
    if (uploaded === "rejected" || uploaded === "failed" || uploaded === "deleted") throw new Rejected(`${NAME} rejected the video.`);
    if (uploaded === "processed" || video.processingDetails?.processingStatus === "succeeded") {
      return { done: true, url: watch(run, id), note: await cover(run, id) };
    }
    if (run.now - (progress.waiting ?? run.now) > PROCESSING_SECONDS) return { done: true, url: watch(run, id), note: "YouTube is still processing it." };
    return { done: false, wait: 60 };
  },
};
