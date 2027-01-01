// "Tell the AI what to change" (docs/phase2-editing.md, "AI edit"). The model runs in the engine, as a small job of its
// own (kind `ai_edit`): held for, queued and capped like any other. What it answers is only a suggestion: it is checked
// here against the editor's own rules, kept with the edit, and becomes a change when the person's page sends it as one
// (PATCH), or is thrown away.
import { applyPatch, toClipFile, type EditDoc, type Patch } from "../../../packages/editdoc/src/index.ts";
import { admit } from "./admission";
import { audit } from "./audit";
import { randomHex } from "./crypto";
import { addsMotion, bytes, forbidden, MOST_PATCH_BYTES, motionOn, OPTIONS, own, sources, stale, stored, type EditRow } from "./edits";
import { now, type Env } from "./env";
import { failureWords } from "./failures";
import { badInput, json, notFound, Problem, readJson, text, type Context } from "./http";
import { mayStartJob, queueJob } from "./jobs";
import { finishJob, GOING, ACTIVE } from "./lifecycle";
import { aiEditPrice } from "./pricing";
import { limit } from "./ratelimit";
import { quick, tidy } from "./tidy";

/** The longest instruction, in characters: the engine takes no more. */
const MOST_INSTRUCTION = 500;
export const MOST_SUMMARY = 300;

/** What an ai_edit job's `source_json.ai` says. */
interface Asking {
  id: string;
  rev: number;
  from: string;
  clip: number;
  instruction: string;
  language?: string;
  /** How long the clip is, for the engine's `maxSeconds`. */
  seconds: number;
  /** Motion graphics are switched on, and may be suggested. */
  motion?: boolean;
}

export interface Suggestion {
  jobId: string;
  rev: number;
  patch: Patch;
  summary: string;
  /** The b-roll it brings (broll.ts). */
  clips?: { asset: string; source: string; id: number; page: string; author: string; hash: string }[];
}

/** The suggestion an edit keeps (`edits.suggestion_json`, written here only). */
export const suggestionOf = (edit: EditRow): Suggestion | null => (edit.suggestion_json ? (JSON.parse(edit.suggestion_json) as Suggestion) : null);

export const oneLine = (value: string) => value.replace(/[\p{Cc}\p{Cf}]+/gu, " ").replace(/\s+/g, " ").trim();

function aiOn(env: Env): void {
  if (env.AI_EDIT_ENABLED !== "true") throw new Problem(503, "not_yet", "Editing by instruction is not open yet.");
}

/** `POST /api/edits/:id/ai {instruction, rev?}` → `{jobId, credits, rev}`, or `{patch, summary, credits: 0, rev}` when it needs no model. */
export async function askAi(context: Context): Promise<Response> {
  const { userId, edit } = await own(context);
  const { env, request, ctx } = context;
  aiOn(env);
  const body = await readJson(request);
  const instruction = oneLine(text(body.instruction));
  if (!instruction || [...instruction].length > MOST_INSTRUCTION) throw badInput(`Say what to change in 1 to ${MOST_INSTRUCTION} characters.`);
  if (body.rev !== undefined && body.rev !== edit.rev) throw stale(edit.rev);
  await limit(env.DB, `ai:ask:${userId}`, 120, 60 * 60);

  const doc = JSON.parse(edit.doc_json) as EditDoc;
  const prefix = `u/${userId}/j/${edit.job_id}/`;
  const language = text(((await stored(env, `${prefix}clips/${edit.clip}.json`))?.video as Record<string, unknown> | undefined)?.language).slice(0, 10);
  const simple = quick(instruction);
  if (simple) {
    const made = tidy(doc, language || "en", simple);
    if (made.patch && !applyPatch(doc, made.patch, OPTIONS).ok) throw new Problem(422, "cannot_edit", "Those cuts cannot be made in this clip.", "Cut the parts by hand.");
    return json({ patch: made.patch ?? {}, summary: made.summary, credits: 0, rev: edit.rev });
  }

  // Asked again while it is working (a second click, an answer that was lost): the same job.
  const going = () =>
    env.DB.prepare(`SELECT id, source_json FROM jobs WHERE user_id = ?1 AND kind = 'ai_edit' AND status IN ${ACTIVE}`).bind(userId).first<{ id: string; source_json: string }>();
  const same = (job: { id: string; source_json: string } | null) => {
    if (!job) return null;
    const { ai } = JSON.parse(job.source_json) as { ai: Asking };
    if (ai.id !== edit.id || ai.rev !== edit.rev || ai.instruction !== instruction) throw new Problem(429, "busy", "The AI is still working on your last request.", "Wait for it to finish.");
    return json({ jobId: job.id, credits: 0, rev: edit.rev });
  };
  const already = same(await going());
  if (already) return already;

  await mayStartJob(env, userId, "ai_edit");
  const from = await env.DB.prepare("SELECT source_json, options_json FROM jobs WHERE id = ?1 AND user_id = ?2")
    .bind(edit.job_id, userId)
    .first<{ source_json: string; options_json: string }>();
  if (!from) throw notFound();
  const { credits, runSeconds } = aiEditPrice(env);
  await limit(env.DB, `ai:hour:${userId}`, 30, 60 * 60);
  await limit(env.DB, `ai:day:${userId}`, 100, 24 * 60 * 60);

  const id = randomHex(16);
  const key = `u/${userId}/j/${id}/edit.json`;
  // There before the job is, so that no engine can be started without it. It holds no key, link or account.
  await env.FILES.put(key, edit.doc_json);
  const original = JSON.parse(from.source_json) as object;
  const seconds = Math.ceil(doc.video.order.reduce((sum, segment) => sum + doc.video.segments[segment]!.out - doc.video.segments[segment]!.in, 0)) + 1;
  const ai: Asking = { id: edit.id, rev: edit.rev, from: edit.job_id, clip: edit.clip, instruction, seconds, ...(motionOn(env) && { motion: true }) };
  const options = { ...(JSON.parse(from.options_json) as object), ...(language && { language }) };
  let queued = false;
  try {
    queued = await queueJob(env, userId, { id, kind: "ai_edit", source: { ...original, ai }, options, credits, runSeconds });
  } finally {
    if (!queued) await env.FILES.delete(key);
  }
  // Another request got there first.
  if (!queued) {
    const other = same(await going());
    if (other) return other;
    throw new Problem(429, "busy", "The AI has just finished your last request.", "Try again.");
  }
  await audit(env, "ai_edit", userId);
  ctx.waitUntil(admit(env));
  return json({ jobId: id, credits, rev: edit.rev });
}

/** The caller's AI job of this edit; 404 for any other. */
async function asked(context: Context) {
  const { userId, edit } = await own(context);
  const job = await context.env.DB.prepare(
    "SELECT id, status, source_json, error_json FROM jobs WHERE id = ?1 AND user_id = ?2 AND kind = 'ai_edit' AND json_extract(source_json, '$.ai.id') = ?3",
  )
    .bind(context.params.jobId!, userId, edit.id)
    .first<{ id: string; status: string; source_json: string; error_json: string | null }>();
  if (!job) throw notFound();
  return { edit, job, ai: (JSON.parse(job.source_json) as { ai: Asking }).ai };
}

/** `GET /api/edits/:id/ai/:jobId` → `{status: "working" | "ready" | "failed", rev, patch?, summary?, error?}` */
export async function getAi(context: Context): Promise<Response> {
  const { edit, job, ai } = await asked(context);
  const answer = (status: "working" | "ready" | "failed", more: object = {}) => json({ jobId: job.id, status, rev: ai.rev, ...more });
  if (GOING.includes(job.status)) return answer("working");
  if (job.status === "done") {
    const suggestion = suggestionOf(edit);
    if (suggestion?.jobId === job.id && suggestion.rev === edit.rev) return answer("ready", { patch: suggestion.patch, summary: suggestion.summary });
    const error =
      edit.rev === ai.rev
        ? { code: "gone", message: "That suggestion is not there any more.", fix: "Ask again." }
        : { code: "stale_edit", message: "The clip changed while the AI was working.", fix: "Ask again." };
    return answer("failed", { error });
  }
  const { code } = job.status === "cancelled" ? { code: "cancelled" } : failureWords(text((JSON.parse(job.error_json ?? "{}") as { code?: unknown }).code));
  const message = job.status === "cancelled" ? "That request was cancelled." : "The AI could not make that change.";
  return answer("failed", { error: { code, message, fix: "Try saying it another way, or try again later." } });
}

/** `DELETE /api/edits/:id/ai/:jobId`: discard the suggestion, or stop the job that would make it. */
export async function discardAi(context: Context): Promise<Response> {
  const { edit, job } = await asked(context);
  const { env, ctx } = context;
  if (GOING.includes(job.status) && (await finishJob(env, job.id, "cancelled"))) ctx.waitUntil(admit(env));
  await env.DB.prepare("UPDATE edits SET suggestion_json = NULL WHERE id = ?1 AND json_extract(suggestion_json, '$.jobId') = ?2").bind(edit.id, job.id).run();
  return json({ ok: true });
}

/** Whether the editor would take this change: the validator's limits, nothing measured touched, nothing new the export cannot draw. */
async function acceptable(env: Env, userId: string, edit: EditRow, patch: Record<string, unknown>): Promise<boolean> {
  if (forbidden(patch) || bytes(JSON.stringify(patch)) > MOST_PATCH_BYTES || (!motionOn(env) && addsMotion(patch))) return false;
  const doc = JSON.parse(edit.doc_json) as EditDoc;
  const applied = applyPatch(doc, patch, OPTIONS);
  return applied.ok && drawsAll(env, userId, edit, doc, applied.doc);
}

/** Whether the export draws all of `next` but what it already left out of `doc`. `file`: the assets whose files we hold. */
export async function drawsAll(env: Env, userId: string, edit: EditRow, doc: EditDoc, next: EditDoc, file?: (asset: string) => boolean): Promise<boolean> {
  try {
    const { clip, measured } = await sources(env, userId, edit.job_id, edit.clip);
    const about = (clip.video ?? {}) as Record<string, unknown>;
    const video = {
      key: text(about.key),
      origin: text(about.origin),
      title: text(about.title),
      language: text(about.language),
      transcript: text(about.transcript),
      width: measured.width,
      height: measured.height,
      duration: measured.duration,
      file,
    };
    const before = new Set(toClipFile(doc, video).unsupported);
    return toClipFile(next, video).unsupported.every((what) => before.has(what));
  } catch (error) {
    console.warn("an AI suggestion could not be checked", (error as Error).name);
    return false;
  }
}

/** An AI job's two files (the document it read, the patch it wrote) are of no more use once it has ended. */
export async function dropFiles(env: Env, job: { id: string; user_id: string }): Promise<void> {
  await env.FILES.delete([`u/${job.user_id}/j/${job.id}/edit.json`, `u/${job.user_id}/j/${job.id}/patch.json`]);
}

/**
 * The end of an ai_edit job: the statements that keep what the engine suggests (its `patch.json`), to run in the batch that
 * ends the job and before it ends. Null when there is nothing there that can be used.
 */
export async function keepSuggestion(env: Env, job: { id: string; user_id: string; source_json: string }): Promise<D1PreparedStatement[] | null> {
  const made = ((await stored(env, `u/${job.user_id}/j/${job.id}/patch.json`, 2 * MOST_PATCH_BYTES)) ?? {}) as { patch?: unknown; summary?: unknown };
  const patch = typeof made.patch === "object" && made.patch !== null && !Array.isArray(made.patch) ? (made.patch as Record<string, unknown>) : null;
  if (!patch || typeof made.summary !== "string") return null;
  const { ai } = JSON.parse(job.source_json) as { ai: Asking };
  const edit = await env.DB.prepare("SELECT id, job_id, clip, rev, doc_json FROM edits WHERE id = ?1 AND user_id = ?2").bind(ai.id, job.user_id).first<EditRow>();
  // Changed or thrown away meanwhile: the work was done, and there is nothing to keep it for.
  if (!edit || edit.rev !== ai.rev) return [];
  // An empty patch is the model saying it has nothing to change.
  if (Object.keys(patch).length && !(await acceptable(env, job.user_id, edit, patch))) return null;
  const summary = [...oneLine(made.summary)].slice(0, MOST_SUMMARY).join("");
  return suggestionStatements(env, job, ai.id, { jobId: job.id, rev: ai.rev, patch, summary });
}

/** Keeps `suggestion` with its edit, in the batch that ends its job; one a person at a time. */
export function suggestionStatements(env: Env, job: { id: string; user_id: string }, editId: string, suggestion: Suggestion): D1PreparedStatement[] {
  const going = `EXISTS (SELECT 1 FROM jobs WHERE id = ?3 AND status IN ${ACTIVE})`;
  return [
    // One suggestion a person at a time, so that they add nothing that matters to what an account keeps.
    env.DB.prepare(`UPDATE edits SET suggestion_json = NULL WHERE user_id = ?1 AND id <> ?2 AND suggestion_json IS NOT NULL AND ${going}`).bind(job.user_id, editId, job.id),
    env.DB.prepare(`UPDATE edits SET suggestion_json = ?1, updated_at = ?4 WHERE id = ?2 AND rev = ?5 AND ${going}`).bind(
      JSON.stringify(suggestion),
      editId,
      job.id,
      now(),
      suggestion.rev,
    ),
  ];
}
