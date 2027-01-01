// "Hooks, title and thumbnails" (docs/phase2-editing.md). The model runs in the engine, as a small job of its own (kind
// `hooks`): held for, queued and capped like an AI edit. What it brings is only text, held to its limits here and kept with
// the edit; the person picks from it, and what is picked is an ordinary change (PATCH). The frames a thumbnail is made of are
// the ones the clip's render saved.
import { layout, MOST_HOOK_CHARS, MOST_HOOK_WORDS } from "../../../packages/editdoc/src/index.ts";
import { admit } from "./admission";
import { oneLine } from "./aiedit";
import { audit } from "./audit";
import { randomHex } from "./crypto";
import { change, own, stored } from "./edits";
import { now, type Env } from "./env";
import { failureWords } from "./failures";
import { json, notFound, Problem, text, type Context } from "./http";
import { mayStartJob, queueJob } from "./jobs";
import { ACTIVE, finishJob, GOING } from "./lifecycle";
import { hooksPrice } from "./pricing";
import { limit } from "./ratelimit";

/** As the engine makes them (`crates/engine/src/hooks`). */
const EACH = 3;
const MOST_TITLE_CHARS = 60;
const MOST_THUMBNAIL_CHARS = 30;
const MOST_LINE_CHARS = 200;
const MOST_HOOKS_BYTES = 20_000;
/** A frame the render saved for a thumbnail: at most 1920 wide. */
const MOST_FRAME_BYTES = 4 * 1024 * 1024;

export const hooksOn = (env: Env): boolean => env.HOOKS_ENABLED === "true";

/** After `own` or `change`, so that a stranger learns nothing. */
function switchedOn(env: Env): void {
  if (!hooksOn(env)) throw new Problem(503, "not_yet", "Hooks and titles are not open yet.");
}

interface Options {
  openings: { words: string; line: string; at: number }[];
  titles: string[];
  thumbnails: string[];
}

/** What a hooks job's `source_json.hooks` says. */
interface Finding {
  id: string;
  rev: number;
  /** How long the clip is, for the engine's `maxSeconds`. */
  seconds: number;
}

/** `value` as one line of at most `most` characters; "" when it is not text. */
const line = (value: unknown, most: number): string => [...oneLine(text(value))].slice(0, most).join("").trim();
const list = (value: unknown): unknown[] => (Array.isArray(value) ? value.slice(0, EACH) : []);

/** The engine's `hooks.json`, held to its limits; null when there is nothing there to pick from. */
function readOptions(made: Record<string, unknown>): Options | null {
  const openings = list(made.openings).flatMap((each) => {
    const { words, line: said, at } = (typeof each === "object" && each !== null ? each : {}) as Record<string, unknown>;
    const shown = line(words, MOST_HOOK_CHARS).split(" ").slice(0, MOST_HOOK_WORDS).join(" ");
    return shown && typeof at === "number" && Number.isFinite(at) && at >= 0 ? [{ words: shown, line: line(said, MOST_LINE_CHARS), at }] : [];
  });
  const texts = (value: unknown, most: number) => list(value).map((each) => line(each, most)).filter(Boolean);
  const titles = texts(made.titles, MOST_TITLE_CHARS);
  const thumbnails = texts(made.thumbnails, MOST_THUMBNAIL_CHARS);
  return openings.length || titles.length ? { openings, titles, thumbnails } : null;
}

/** `POST /api/edits/:id/hooks {rev}` → `{jobId, credits, rev}`. */
export async function askHooks(context: Context): Promise<Response> {
  const { userId, edit, doc } = await change(context);
  switchedOn(context.env);
  const { env, ctx } = context;
  // Asked again while it is working: the same job.
  const going = () =>
    env.DB.prepare(`SELECT id, source_json FROM jobs WHERE user_id = ?1 AND kind = 'hooks' AND status IN ${ACTIVE}`).bind(userId).first<{ id: string; source_json: string }>();
  const same = (job: { id: string; source_json: string } | null) => {
    if (!job) return null;
    const { hooks } = JSON.parse(job.source_json) as { hooks: Finding };
    if (hooks.id !== edit.id) throw new Problem(429, "busy", "Hooks are still being written for another clip.", "Wait for it to finish.");
    return json({ jobId: job.id, credits: 0, rev: edit.rev });
  };
  const already = same(await going());
  if (already) return already;

  await mayStartJob(env, userId, "hooks");
  const from = await env.DB.prepare("SELECT source_json, options_json FROM jobs WHERE id = ?1 AND user_id = ?2")
    .bind(edit.job_id, userId)
    .first<{ source_json: string; options_json: string }>();
  if (!from) throw notFound();
  const { credits, runSeconds } = hooksPrice(env);
  await limit(env.DB, `hooks:hour:${userId}`, 20, 60 * 60);
  await limit(env.DB, `hooks:day:${userId}`, 60, 24 * 60 * 60);

  const id = randomHex(16);
  const key = `u/${userId}/j/${id}/edit.json`;
  // There before the job is, so that no engine can be started without it. It holds no key, link or account.
  await env.FILES.put(key, edit.doc_json);
  const language = text(((await stored(env, `u/${userId}/j/${edit.job_id}/clips/${edit.clip}.json`))?.video as Record<string, unknown> | undefined)?.language).slice(0, 10);
  const hooks: Finding = { id: edit.id, rev: edit.rev, seconds: Math.ceil(layout(doc, { frames: false }).duration) + 1 };
  const options = { ...(JSON.parse(from.options_json) as object), ...(language && { language }) };
  let queued = false;
  try {
    queued = await queueJob(env, userId, { id, kind: "hooks", source: { ...(JSON.parse(from.source_json) as object), hooks }, options, credits, runSeconds });
  } finally {
    if (!queued) await env.FILES.delete(key);
  }
  // Another request got there first.
  if (!queued) {
    const other = same(await going());
    if (other) return other;
    throw new Problem(429, "busy", "Hooks have just been written.", "Try again.");
  }
  await audit(env, "hooks", userId);
  ctx.waitUntil(admit(env));
  return json({ jobId: id, credits, rev: edit.rev });
}

/** What the edit keeps of what was suggested. */
async function kept(env: Env, editId: string): Promise<(Options & { jobId: string }) | null> {
  const row = await env.DB.prepare("SELECT hooks_json FROM edits WHERE id = ?1").bind(editId).first<{ hooks_json: string | null }>();
  return row?.hooks_json ? (JSON.parse(row.hooks_json) as Options & { jobId: string }) : null;
}

/** The caller's signed-in edit, where there are hooks. */
async function mine(context: Context) {
  const found = await own(context);
  switchedOn(context.env);
  return found;
}

/** `GET /api/edits/:id/hooks` → `{openings, titles, thumbnails}`, empty before they were asked for. */
export async function listHooks(context: Context): Promise<Response> {
  const { edit } = await mine(context);
  const { openings = [], titles = [], thumbnails = [] } = (await kept(context.env, edit.id)) ?? {};
  return json({ openings, titles, thumbnails });
}

/** The caller's hooks job of this edit; 404 for any other. */
async function asked(context: Context) {
  const { userId, edit } = await mine(context);
  const job = await context.env.DB.prepare(
    "SELECT id, status, source_json, error_json FROM jobs WHERE id = ?1 AND user_id = ?2 AND kind = 'hooks' AND json_extract(source_json, '$.hooks.id') = ?3",
  )
    .bind(context.params.jobId!, userId, edit.id)
    .first<{ id: string; status: string; source_json: string; error_json: string | null }>();
  if (!job) throw notFound();
  return { edit, job, hooks: (JSON.parse(job.source_json) as { hooks: Finding }).hooks };
}

/** `GET /api/edits/:id/hooks/:jobId` → `{status: "working" | "ready" | "failed", rev, openings?, titles?, thumbnails?, error?}` */
export async function getHooks(context: Context): Promise<Response> {
  const { edit, job, hooks } = await asked(context);
  const answer = (status: "working" | "ready" | "failed", more: object = {}) => json({ jobId: job.id, status, rev: hooks.rev, ...more });
  if (GOING.includes(job.status)) return answer("working");
  if (job.status === "done") {
    const options = await kept(context.env, edit.id);
    if (options?.jobId === job.id) return answer("ready", { openings: options.openings, titles: options.titles, thumbnails: options.thumbnails });
    return answer("failed", { error: { code: "gone", message: "Those suggestions are not there any more.", fix: "Ask again." } });
  }
  const { code } = job.status === "cancelled" ? { code: "cancelled" } : failureWords(text((JSON.parse(job.error_json ?? "{}") as { code?: unknown }).code));
  const message = job.status === "cancelled" ? "That request was cancelled." : "Hooks could not be written for this clip.";
  return answer("failed", { error: { code, message, fix: "Try again later." } });
}

/** `DELETE /api/edits/:id/hooks/:jobId`: stop the job. What was already suggested stays. */
export async function discardHooks(context: Context): Promise<Response> {
  const { job } = await asked(context);
  const { env, ctx } = context;
  if (GOING.includes(job.status) && (await finishJob(env, job.id, "cancelled"))) ctx.waitUntil(admit(env));
  return json({ ok: true });
}

/** A hooks job's two files (the document it read, what it wrote) are of no more use once it has ended. */
export async function dropHooksFiles(env: Env, job: { id: string; user_id: string }): Promise<void> {
  await env.FILES.delete([`u/${job.user_id}/j/${job.id}/edit.json`, `u/${job.user_id}/j/${job.id}/hooks.json`]);
}

/**
 * The end of a hooks job: the statements that keep what the engine suggests (its `hooks.json`), to run in the batch that ends
 * the job and before it ends. Null when there is nothing there that can be used.
 */
export async function keepHooks(env: Env, job: { id: string; user_id: string; source_json: string }): Promise<D1PreparedStatement[] | null> {
  const made = await stored(env, `u/${job.user_id}/j/${job.id}/hooks.json`, MOST_HOOKS_BYTES);
  const options = made && readOptions(made);
  if (!options) return null;
  const { hooks } = JSON.parse(job.source_json) as { hooks: Finding };
  return [
    env.DB.prepare(`UPDATE edits SET hooks_json = ?1, updated_at = ?5 WHERE id = ?2 AND user_id = ?3 AND EXISTS (SELECT 1 FROM jobs WHERE id = ?4 AND status IN ${ACTIVE})`).bind(
      JSON.stringify({ jobId: job.id, ...options }),
      hooks.id,
      job.user_id,
      job.id,
      now(),
    ),
  ];
}

const framesOf = (userId: string, jobId: string, clip: number) => `u/${userId}/j/${jobId}/thumbs/${clip}`;

/** A share of the picture, or null. */
const share = (value: unknown) => (typeof value === "number" && value >= 0 && value <= 1 ? value : null);

/** `GET /api/edits/:id/thumbs` → `{frames: [{face}]}`: the frames the clip's render saved for a thumbnail, and where the face is in each. */
export async function listFrames(context: Context): Promise<Response> {
  const { userId, edit } = await mine(context);
  const about = await stored(context.env, `${framesOf(userId, edit.job_id, edit.clip)}.json`, MOST_HOOKS_BYTES);
  const frames = list(about?.frames).map((each) => {
    const { across, top } = (typeof each === "object" && each !== null ? each : {}) as Record<string, unknown>;
    return { face: share(across) === null || share(top) === null ? null : { across, top } };
  });
  return json({ frames });
}

/**
 * `GET /api/edits/:id/thumbs/:k`: frame `k`, through us, so that the page may draw on it and save the result (a picture from
 * another origin without our headers could only be looked at).
 */
export async function getFrame(context: Context): Promise<Response> {
  const { userId, edit } = await mine(context);
  const { env, params } = context;
  await limit(env.DB, `hooks:frame:${userId}`, 600, 60 * 60);
  const k = Number(params.k);
  if (!Number.isInteger(k) || k < 1 || k > EACH) throw notFound();
  const object = await env.FILES.get(`${framesOf(userId, edit.job_id, edit.clip)}/${k}.jpg`);
  if (!object) throw notFound();
  if (object.size > MOST_FRAME_BYTES) {
    await object.body.cancel();
    throw notFound();
  }
  const picture = new Uint8Array(await object.arrayBuffer());
  // Only what starts as a JPEG does is sent as one.
  if (picture[0] !== 0xff || picture[1] !== 0xd8 || picture[2] !== 0xff) throw notFound();
  return new Response(picture, { headers: { "content-type": "image/jpeg", "cache-control": "no-store", "x-content-type-options": "nosniff", "content-security-policy": "default-src 'none'" } });
}
