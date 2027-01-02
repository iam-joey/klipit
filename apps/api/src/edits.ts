// The web editor's documents (packages/editdoc), one per finished clip (docs/phase2-editing.md).
//
// - A document is made here from the clip the engine wrote and from what it measured of the video. What the browser
//   sends is only ever a change (a JSON Merge Patch) to it, and the change may not touch what was measured.
// - A change names the rev it was made on (`If-Match` or `rev`); a stale one is refused with 409.
// - Undo and redo apply the stored inverses and patches, as new revs.
// - A render lowers the document here (`toClipFile`) and queues a job like any other: a hold, fair share, the caps,
//   and the clip charged when it is delivered.
import { layout, merge, range, MOST_STEPS, parseEditDoc, applyPatch, SourceMismatch, stylePatch, toClipFile, type EditDoc, type Patch } from "../../../packages/editdoc/src/index.ts";
import { admit } from "./admission";
import { suggestionOf } from "./aiedit";
import { audit } from "./audit";
import { assetCredits, assetKeys, brollOn, keepInserts } from "./broll";
import { hooksOn } from "./hooks";
import { randomHex } from "./crypto";
import { now, type Env } from "./env";
import { badInput, json, jsonObject, notFound, Problem, readBody, readJson, text, type Context } from "./http";
import { mayStartJob, queueJob, sameRender } from "./jobs";
import { LONGEST_RECORDING_SECONDS, renderPrice } from "./pricing";
import { limit } from "./ratelimit";
import { fromClipFile, type Measured } from "./seed";
import { requireUser } from "./session";
import { downloadUrl } from "./storage";
import type { Template } from "./templates";

/** Far above a clip of ten minutes; a row of D1 holds 2 MB. */
const MOST_DOC_BYTES = 1_000_000;
export const MOST_PATCH_BYTES = 256 * 1024;
/** The most the steps of one edit's history may hold together; the oldest go first, the newest always stays. */
const MOST_HISTORY_BYTES = 1_000_000;
const MOST_EDITS = 200;
/** The most one account's documents and histories may hold together: the database is everybody's. */
const MOST_ACCOUNT_BYTES = 50_000_000;
/** What a preview's words file may be, and hold (docs/phase2-editing.md, "Engine: the preview"). */
const MOST_WORDS_FILE_BYTES = 1_000_000;
const MOST_WORDS = 5000;
const MOST_WORD_LENGTH = 100;
const MOST_FILE_BYTES = 4_000_000;
/** A document may play a later moment first (the engine takes parts in any order, within the package's limits). */
export const OPTIONS = { reorder: true };

export interface EditRow {
  id: string;
  job_id: string;
  clip: number;
  rev: number;
  doc_json: string;
  /** What the AI suggests and nobody has applied (aiedit.ts). */
  suggestion_json?: string | null;
}

/** Every edit route, while the website has no editor (`EDITOR_ENABLED`): after the sign-in check, so a stranger learns nothing. */
export function editorOn(env: Env): void {
  if (env.EDITOR_ENABLED !== "true") throw new Problem(503, "not_yet", "Editing is not open yet.");
}

const tooBig = () => new Problem(413, "bad_edit", "That edit has grown too big.", "Undo some changes.");
export const stale = (rev: number) => new Problem(409, "stale_edit", "This edit was changed somewhere else.", "Load it again.", { rev });
const full = () => new Problem(413, "edits_full", "Your edits take up all the room there is for them.", "Delete some edits.");
const badEdit = (errors: unknown) => new Problem(400, "bad_edit", "That change cannot be made.", null, { errors });
export const bytes = (value: string) => new TextEncoder().encode(value).length;
const STEP_BYTES = "length(CAST(patch_json AS BLOB)) + length(CAST(inverse_json AS BLOB))";
/** The bytes an account's edits hold, inside the statement that writes more; `user` is the parameter with its id. */
const usedSql = (user: string) => `((SELECT COALESCE(SUM(length(CAST(doc_json AS BLOB))), 0) FROM edits WHERE user_id = ${user}) +
  (SELECT COALESCE(SUM(${STEP_BYTES}), 0) FROM edit_steps WHERE user_id = ${user}))`;

/** The signed-in person's own edit, of a job whose files are still there. */
export async function own(context: Context): Promise<{ userId: string; edit: EditRow }> {
  const user = await requireUser(context);
  editorOn(context.env);
  const edit = await context.env.DB.prepare(
    `SELECT e.id, e.job_id, e.clip, e.rev, e.doc_json, e.suggestion_json FROM edits e JOIN jobs j ON j.id = e.job_id
     WHERE e.id = ?1 AND e.user_id = ?2 AND j.user_id = ?2 AND j.purged_at IS NULL`,
  )
    .bind(context.params.id!, user.id)
    .first<EditRow>();
  if (!edit) throw notFound();
  return { userId: user.id, edit };
}

/** The style of the clip as it was made: the export keeps what a document cannot say (clipkit-step `edit.rs`), and so does the preview. */
async function madeAs(env: Env, userId: string, edit: EditRow): Promise<unknown> {
  return (await stored(env, `u/${userId}/j/${edit.job_id}/clips/${edit.clip}.json`))?.recipe;
}

/** `opened`: the answer to opening an edit, which alone carries `recipe` (it does not change with the document). */
async function view(env: Env, userId: string, edit: EditRow, opened = false): Promise<Response> {
  const can = await env.DB.prepare("SELECT COALESCE(SUM(undone = 0), 0) AS done, COALESCE(SUM(undone), 0) AS undone FROM edit_steps WHERE edit_id = ?1")
    .bind(edit.id)
    .first<{ done: number; undone: number }>();
  const doc = JSON.parse(edit.doc_json) as EditDoc;
  // Links to the b-roll and logo its overlays show, for the preview. They work for 30 to 60 minutes.
  const files = await Promise.all(Object.entries(await assetKeys(env, userId, doc)).map(async ([asset, key]) => [asset, await downloadUrl(env, key)] as const));
  return json(
    {
      id: edit.id,
      jobId: edit.job_id,
      clip: edit.clip,
      rev: edit.rev,
      doc,
      canUndo: can!.done > 0,
      canRedo: can!.undone > 0,
      // Whether the page offers to ask the AI for a change.
      ai: env.AI_EDIT_ENABLED === "true",
      broll: brollOn(env),
      hooks: hooksOn(env),
      motion: motionOn(env),
      files: Object.fromEntries(files),
      credits: await assetCredits(env, userId, doc),
      ...(opened && { recipe: await madeAs(env, userId, edit) }),
    },
    200,
    { etag: `"${edit.rev}"` },
  );
}

/** A JSON file the engine wrote under one of this person's jobs; null when it is not there or not one. */
export async function stored(env: Env, key: string, most = MOST_FILE_BYTES): Promise<Record<string, unknown> | null> {
  const object = await env.FILES.get(key);
  if (!object) return null;
  if (object.size > most) {
    await object.body.cancel();
    return null;
  }
  return jsonObject(new Uint8Array(await object.arrayBuffer()));
}

/** The clip's file and what was measured of its video, both as the engine wrote them; 410 when they are gone. */
export async function sources(env: Env, userId: string, jobId: string, n: number) {
  const prefix = `u/${userId}/j/${jobId}/`;
  const [clip, video] = await Promise.all([stored(env, `${prefix}clips/${n}.json`), stored(env, `${prefix}video.json`)]);
  const info = (video?.info ?? {}) as Record<string, unknown>;
  const measured: Measured = { duration: Number(info.duration), width: Number(info.width), height: Number(info.height), fps: Number(info.fps) || 30 };
  const sound = [measured.duration, measured.width, measured.height].every((value) => Number.isFinite(value) && value > 0);
  if (!clip || !sound) throw clipGone();
  return { clip, measured };
}

/** A template as a change to `doc`: the step it makes and the document after it; null when there is nothing to change or it does not fit. */
function templated(doc: EditDoc, template: Template) {
  const patch = stylePatch(doc, template.style);
  if (!Object.keys(patch).length) return null;
  const applied = applyPatch(doc, patch, OPTIONS);
  if (!applied.ok) return { ok: false as const, errors: applied.errors };
  const label = [...`Template: ${template.name}`].slice(0, 80).join("");
  return { ok: true as const, doc: applied.doc, step: { by: "person" as const, label, patch: JSON.stringify(patch), inverse: JSON.stringify(applied.inverse) } };
}

/**
 * The document of an `edit_full` job as its engine wrote it (`doc.json`, which alone has the records of what was cut),
 * given the edit's own id. Undefined when the file is not there, null when it is not a document.
 */
async function wholeDoc(env: Env, userId: string, jobId: string, id: string): Promise<EditDoc | null | undefined> {
  const made = await stored(env, `u/${userId}/j/${jobId}/doc.json`);
  if (!made) return undefined;
  const parsed = parseEditDoc({ ...made, id, rev: 0, tightened: true }, OPTIONS);
  return parsed.ok ? keepInserts(env, userId, jobId, parsed.doc) : null;
}

/**
 * What makes the edit of a clip from its document: its row, and the template that was the default when the video was made
 * (jobs.ts) as a step of its own, so that it can be undone. No row twice, none for a clip that is not there or a job whose
 * files were just thrown away, and none over the account's limits, which are looked at inside the statement so that
 * requests at once cannot pass them together. Null when the document is too big. `added`: the bytes it takes.
 */
async function newEdit(env: Env, userId: string, id: string, jobId: string, n: number, made: EditDoc) {
  const job = await env.DB.prepare("SELECT source_json FROM jobs WHERE id = ?1").bind(jobId).first<{ source_json: string }>();
  const template = (JSON.parse(job?.source_json ?? "{}") as { template?: Template }).template;
  const styled = template ? templated(made, template) : null;
  const doc = styled?.ok ? styled.doc : made;
  const step = styled?.ok ? styled.step : null;
  const written = JSON.stringify(doc);
  if (bytes(written) > MOST_DOC_BYTES) return null;
  const added = bytes(written) + (step ? bytes(step.patch) + bytes(step.inverse) : 0);
  const mark = randomHex(8);
  const row = env.DB.prepare(
    `INSERT INTO edits (id, user_id, job_id, clip, rev, doc_json, mark, created_at, updated_at)
     SELECT ?1, ?2, ?3, ?4, ?8, ?5, ?9, ?6, ?6 FROM jobs WHERE id = ?3 AND purged_at IS NULL
       AND EXISTS (SELECT 1 FROM clips WHERE job_id = ?3 AND n = ?4)
       AND (SELECT COUNT(*) FROM edits WHERE user_id = ?2) < ${MOST_EDITS} AND ${usedSql("?2")} + ?7 <= ${MOST_ACCOUNT_BYTES}
     ON CONFLICT(job_id, clip) DO NOTHING`,
  ).bind(id, userId, jobId, n, written, now(), added, doc.rev, mark);
  return { added, statements: [row, ...(step ? addStep(env, userId, id, mark, step) : [])] };
}

/** For the `done` of an `edit_full` job, after what ends it: keeps its document as the edit of its video, when it can be kept. */
export async function keepWhole(env: Env, job: { id: string; user_id: string }): Promise<D1PreparedStatement[]> {
  const id = randomHex(16);
  const doc = await wholeDoc(env, job.user_id, job.id, id);
  return (doc && (await newEdit(env, job.user_id, id, job.id, 1, doc))?.statements) || [];
}

const clipGone = () => new Problem(410, "clip_gone", "The files of this clip are not there any more.", "Make the clips of the video again.");

/** `POST /api/edits {jobId, clip}`: the clip's document, made the first time it is asked for. */
export async function createEdit(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request } = context;
  editorOn(env);
  const body = await readJson(request);
  const jobId = text(body.jobId);
  const n = body.clip;
  if (!/^[0-9a-f]{32}$/.test(jobId) || typeof n !== "number" || !Number.isInteger(n) || n < 1 || n > 100) throw badInput("Say which clip of which video.");
  const find = () =>
    env.DB.prepare("SELECT id, job_id, clip, rev, doc_json FROM edits WHERE job_id = ?1 AND clip = ?2 AND user_id = ?3")
      .bind(jobId, n, user.id)
      .first<EditRow>();
  const clip = await env.DB.prepare(
    `SELECT j.kind FROM clips c JOIN jobs j ON j.id = c.job_id
     WHERE c.job_id = ?1 AND c.n = ?2 AND c.user_id = ?3 AND j.user_id = ?3 AND j.kind IN ('clips', 'edit_full') AND j.purged_at IS NULL`,
  )
    .bind(jobId, n, user.id)
    .first<{ kind: string }>();
  if (!clip) throw notFound();
  const made = await find();
  if (made) return view(env, user.id, made, true);

  await limit(env.DB, `edits:new:${user.id}`, 60, 60 * 60);
  const id = randomHex(16);
  let doc: EditDoc | null | undefined;
  if (clip.kind === "edit_full") {
    doc = await wholeDoc(env, user.id, jobId, id);
    if (doc === undefined) throw clipGone();
  } else {
    const { clip: file, measured } = await sources(env, user.id, jobId, n);
    doc = fromClipFile(file, id, measured);
  }
  const rows = doc && (await newEdit(env, user.id, id, jobId, n, doc));
  if (!rows) throw new Problem(422, "cannot_edit", "This clip cannot be opened in the editor.");
  const { added } = rows;
  // Two requests at once make one edit.
  await env.DB.batch(rows.statements);
  const edit = await find();
  if (edit) return view(env, user.id, edit, true);
  const held = await env.DB.prepare(`SELECT (SELECT COUNT(*) FROM edits WHERE user_id = ?1) AS n, ${usedSql("?1")} AS used`)
    .bind(user.id)
    .first<{ n: number; used: number }>();
  if (held!.n >= MOST_EDITS) throw new Problem(429, "busy", "You have edited very many clips.", "Delete some edits.");
  if (held!.used + added > MOST_ACCOUNT_BYTES) throw full();
  throw notFound();
}

/** `GET /api/edits/:id` */
export async function getEdit(context: Context): Promise<Response> {
  const { userId, edit } = await own(context);
  return view(context.env, userId, edit, true);
}

interface PreviewWords {
  start: number;
  end: number;
  words: { s: number; e: number; text: string }[];
}

/** The engine's words file, held to its shape; null when it is not there or not one. */
function previewWords(value: Record<string, unknown> | null): PreviewWords | null {
  const moment = (at: unknown): at is number => typeof at === "number" && Number.isFinite(at) && at >= 0;
  if (!value || !moment(value.start) || !moment(value.end) || value.end <= value.start || !Array.isArray(value.words)) return null;
  const words = (value.words as unknown[]).slice(0, MOST_WORDS).flatMap((word) => {
    const { s, e, text: said } = (typeof word === "object" && word !== null ? word : {}) as Record<string, unknown>;
    return moment(s) && moment(e) && e >= s && typeof said === "string" && said && said.length <= MOST_WORD_LENGTH ? [{ s, e, text: said }] : [];
  });
  return { start: value.start, end: value.end, words };
}

/**
 * `GET /api/edits/:id/media`: what the editor's preview shows behind the document: a link to the engine's small video of
 * the clip's stretch of the source, which works for 30 to 60 minutes, and the words said around the clip. `videoUrl` is
 * null when the engine made none. `voice`, when the engine made any, links to the same stretch's sound cleaned ("Clean
 * voice", light and strong, each with its level evened). Never kept by anything on the way (`no-store`, as every answer).
 */
export async function editMedia(context: Context): Promise<Response> {
  const { userId, edit } = await own(context);
  const { env } = context;
  await limit(env.DB, `edits:media:${userId}`, 600, 60 * 60);
  const prefix = `u/${userId}/j/${edit.job_id}/preview/${edit.clip}`;
  const cleaned = ["light", "strong"] as const;
  const [about, video, ...sounds] = await Promise.all([
    stored(env, `${prefix}.json`, MOST_WORDS_FILE_BYTES),
    env.FILES.head(`${prefix}.mp4`),
    ...cleaned.map((name) => env.FILES.head(`${prefix}.voice-${name}.m4a`)),
  ]);
  const found = previewWords(about);
  // Without the words file there is no knowing where in the source the video starts.
  if (!found) return json({ videoUrl: null, start: 0, end: 0, words: [] });
  const voice = Object.fromEntries(
    await Promise.all(cleaned.flatMap((name, at) => (sounds[at]?.size ? [downloadUrl(env, `${prefix}.voice-${name}.m4a`).then((url) => [name, url] as const)] : []))),
  );
  return json({
    videoUrl: video ? await downloadUrl(env, `${prefix}.mp4`) : null,
    start: found.start,
    end: found.end,
    words: found.words,
    ...(Object.keys(voice).length ? { voice } : {}),
  });
}

/** The rev the caller worked on: `If-Match: "7"`, or `rev` in the body. */
function baseRev(request: Request, body: Record<string, unknown>): number {
  const header = /^"?(\d{1,12})"?$/.exec(request.headers.get("if-match") ?? "")?.[1];
  const rev = header !== undefined ? Number(header) : body.rev;
  if (typeof rev !== "number" || !Number.isInteger(rev) || rev < 0) throw badInput("Say which version you changed (If-Match, or rev).");
  return rev;
}

/** The request of a change, undo, redo or start over: the edit, and the rev it has to be at. */
export async function change(context: Context) {
  const { userId, edit } = await own(context);
  const sent = await readBody(context.request, MOST_PATCH_BYTES);
  // Undo and redo may say the rev in `If-Match` alone, with nothing to send.
  const body = sent.length ? jsonObject(sent) : {};
  if (!body) throw badInput("Send a JSON object.");
  const rev = baseRev(context.request, body);
  await limit(context.env.DB, `edits:write:${userId}`, 1200, 60 * 60);
  if (rev !== edit.rev) throw stale(edit.rev);
  return { userId, edit, body, doc: JSON.parse(edit.doc_json) as EditDoc };
}

/**
 * Writes the next rev, and with it `history`, whose statements must look for the edit's new mark: all of it or none of
 * it, when somebody else took the rev meanwhile or the account has no room for what it would add. `added` is the bytes of
 * new history.
 */
async function write(env: Env, userId: string, edit: EditRow, doc: EditDoc, added: number, history: (mark: string) => D1PreparedStatement[]): Promise<Response> {
  const written = JSON.stringify(doc);
  if (bytes(written) > MOST_DOC_BYTES) throw tooBig();
  const mark = randomHex(8);
  const [updated] = await env.DB.batch([
    env.DB.prepare(
      `UPDATE edits SET doc_json = ?3, rev = ?4, mark = ?5, updated_at = ?6, suggestion_json = NULL
       WHERE id = ?1 AND rev = ?2 AND (?7 <= 0 OR ${usedSql("?8")} + ?7 <= ${MOST_ACCOUNT_BYTES})`,
    ).bind(edit.id, edit.rev, written, doc.rev, mark, now(), bytes(written) - bytes(edit.doc_json) + added, userId),
    ...history(mark),
  ]);
  if (!updated!.meta.changes) {
    const newest = await env.DB.prepare("SELECT rev FROM edits WHERE id = ?1").bind(edit.id).first<{ rev: number }>();
    if (!newest) throw notFound();
    throw newest.rev === edit.rev ? full() : stale(newest.rev);
  }
  return view(env, userId, { ...edit, rev: doc.rev, doc_json: written });
}

/** Writes a step of history at the end. */
function addStep(env: Env, userId: string, editId: string, mark: string, step: { by: "person" | "ai"; label: string; patch: string; inverse: string }) {
  return [
    // What was undone and not redone is gone once something new is done.
    env.DB.prepare("DELETE FROM edit_steps WHERE edit_id = ?1 AND undone = 1 AND EXISTS (SELECT 1 FROM edits WHERE id = ?1 AND mark = ?2)").bind(editId, mark),
    env.DB.prepare(
      `INSERT INTO edit_steps (edit_id, seq, user_id, by, label, patch_json, inverse_json, created_at)
       SELECT id, (SELECT COALESCE(MAX(seq), 0) + 1 FROM edit_steps WHERE edit_id = ?1), ?3, ?4, ?5, ?6, ?7, ?8 FROM edits WHERE id = ?1 AND mark = ?2`,
    ).bind(editId, mark, userId, step.by, step.label, step.patch, step.inverse, now()),
    env.DB.prepare(
      `DELETE FROM edit_steps WHERE edit_id = ?1 AND seq <= (SELECT MAX(seq) FROM
         (SELECT seq, SUM(${STEP_BYTES}) OVER (ORDER BY seq DESC) AS size, ROW_NUMBER() OVER (ORDER BY seq DESC) AS nth
            FROM edit_steps WHERE edit_id = ?1)
         WHERE (size > ${MOST_HISTORY_BYTES} AND nth > 1) OR nth > ${MOST_STEPS})`,
    ).bind(editId),
  ];
}

export const motionOn = (env: Env): boolean => env.MOTION_ENABLED === "true";

/** A change of a moment that only lets go of a part that was cut away: `{from: {seg: null}}`, `{to: {seg: null}}` or both. */
const unpins = (moment: object): boolean =>
  Object.entries(moment).every(([end, anchor]) => (end === "from" || end === "to") && typeof anchor === "object" && anchor !== null && Object.entries(anchor).every(([key, value]) => key === "seg" && value === null));

/** Whether a change puts motion graphics or their design on, or changes one: taking them off, and cutting what one is pinned to, are always allowed. */
export function addsMotion(patch: unknown): boolean {
  const { motion, motionStyle } = (patch ?? {}) as { motion?: unknown; motionStyle?: unknown };
  if (motionStyle !== undefined && motionStyle !== null) return true;
  return typeof motion === "object" && motion !== null && Object.values(motion).some((moment) => moment !== null && !(typeof moment === "object" && unpins(moment)));
}

/** What a browser may not change: what was measured of the source, and the clock the export counts by. */
export function forbidden(patch: unknown): boolean {
  const asked = (typeof patch === "object" && patch !== null ? patch : {}) as Record<string, unknown>;
  const canvas = asked.canvas;
  return Object.hasOwn(asked, "assets") || Object.hasOwn(asked, "takes") || canvas === null || (typeof canvas === "object" && Object.hasOwn(canvas, "fps"));
}

/** `PATCH /api/edits/:id {rev, patch, label?}` */
export async function patchEdit(context: Context): Promise<Response> {
  const { userId, edit, body, doc } = await change(context);
  const { env } = context;
  if (forbidden(body.patch)) throw badEdit([{ path: "assets", message: "what the source video is cannot be changed" }]);
  if (!motionOn(env) && addsMotion(body.patch)) throw new Problem(503, "not_yet", "Motion graphics are not open yet.");
  const label = [...text(body.label).replace(/[\p{Cc}\p{Cf}]+/gu, " ")].slice(0, 80).join("").trim();
  // Who made the change is ours to say: the AI's when it is, to the letter, what the server keeps as its suggestion.
  const suggestion = suggestionOf(edit);
  const by = suggestion?.rev === edit.rev && JSON.stringify(suggestion.patch) === JSON.stringify(body.patch) ? ("ai" as const) : ("person" as const);
  return commit(env, userId, edit, doc, body.patch, by, label);
}

/** One change, checked, written as the next rev with the step that undoes it. */
export async function commit(env: Env, userId: string, edit: EditRow, doc: EditDoc, patch: unknown, by: "person" | "ai", label: string): Promise<Response> {
  const applied = applyPatch(doc, patch, OPTIONS);
  if (!applied.ok) throw badEdit(applied.errors);
  const step = { by, label, patch: JSON.stringify(patch), inverse: JSON.stringify(applied.inverse) };
  return write(env, userId, edit, applied.doc, bytes(step.patch) + bytes(step.inverse), (mark) => addStep(env, userId, edit.id, mark, step));
}

/**
 * `DELETE /api/edits/:id {rev}`: start the clip over. Like any change it names the rev it was made on, so that a page left
 * behind cannot throw a newer version away unasked.
 */
export async function deleteEdit(context: Context): Promise<Response> {
  const { edit } = await change(context);
  const { env } = context;
  const [, gone] = await env.DB.batch([
    env.DB.prepare("DELETE FROM edit_steps WHERE edit_id = ?1 AND EXISTS (SELECT 1 FROM edits WHERE id = ?1 AND rev = ?2)").bind(edit.id, edit.rev),
    env.DB.prepare("DELETE FROM edits WHERE id = ?1 AND rev = ?2").bind(edit.id, edit.rev),
  ]);
  if (!gone!.meta.changes) {
    const newest = await env.DB.prepare("SELECT rev FROM edits WHERE id = ?1").bind(edit.id).first<{ rev: number }>();
    if (!newest) throw notFound();
    throw stale(newest.rev);
  }
  return json({ ok: true });
}

async function move(context: Context, way: "undo" | "redo"): Promise<Response> {
  const { userId, edit, doc } = await change(context);
  const { env } = context;
  const back = way === "undo";
  const step = await env.DB.prepare(
    `SELECT seq, ${back ? "inverse_json" : "patch_json"} AS patch FROM edit_steps WHERE edit_id = ?1 AND undone = ?2 ORDER BY seq ${back ? "DESC" : "ASC"} LIMIT 1`,
  )
    .bind(edit.id, back ? 0 : 1)
    .first<{ seq: number; patch: string }>();
  if (!step) throw new Problem(409, "bad_edit", back ? "There is nothing to undo." : "There is nothing to redo.");
  // Only ever what this server stored itself, never a browser's idea of an inverse; the result is checked all the same.
  const made = merge(doc as unknown as Record<string, unknown>, JSON.parse(step.patch) as Patch).doc;
  const parsed = parseEditDoc({ ...made, rev: doc.rev + 1 }, OPTIONS);
  if (!parsed.ok) throw badEdit(parsed.errors);
  return write(env, userId, edit, parsed.doc, 0, (mark) => [
    env.DB.prepare("UPDATE edit_steps SET undone = ?3 WHERE edit_id = ?1 AND seq = ?2 AND EXISTS (SELECT 1 FROM edits WHERE id = ?1 AND mark = ?4)").bind(
      edit.id,
      step.seq,
      back ? 1 : 0,
      mark,
    ),
  ]);
}

/** `POST /api/edits/:id/undo {rev}` */
export const undoEdit = (context: Context) => move(context, "undo");
/** `POST /api/edits/:id/redo {rev}` */
export const redoEdit = (context: Context) => move(context, "redo");

/** `POST /api/edits/:id/render {rev}` → `{jobId, credits}`; the job is read like any other (`GET /api/jobs/:id`). */
export async function renderEdit(context: Context): Promise<Response> {
  const { userId, edit } = await own(context);
  const { env, request, ctx } = context;
  if (env.EDIT_RENDERS !== "true") throw new Problem(503, "not_yet", "Exporting an edit is not open yet.");
  const rev = baseRev(request, await readJson(request));
  if (rev !== edit.rev) throw stale(edit.rev);
  const from = await env.DB.prepare("SELECT source_json, options_json FROM jobs WHERE id = ?1 AND user_id = ?2")
    .bind(edit.job_id, userId)
    .first<{ source_json: string; options_json: string }>();
  if (!from) throw notFound();
  const original = JSON.parse(from.source_json) as { type: "youtube" | "upload"; url?: string; videoId?: string; key?: string; takes?: string[]; title: string };
  // Asked again (a second click, an answer that was lost): the same job, and nothing more is held.
  // (Of a video joined from several files, the joined one is what is rendered again: they are not carried on.)
  const marker = { ...original, takes: undefined, takesLoad: undefined, edit: { id: edit.id, rev, from: edit.job_id, clip: edit.clip } };
  const already = await sameRender(env, userId, marker);
  if (already) return json({ jobId: already, credits: 0 });
  // Asking is limited too: a refused render has still read the clip's files and checked the document.
  await limit(env.DB, `renders:ask:${userId}`, 120, 60 * 60);

  await mayStartJob(env, userId);
  if (original.type === "upload") {
    const upload = await env.DB.prepare("SELECT 1 FROM uploads WHERE user_id = ?1 AND key = ?2 AND status = 'complete'").bind(userId, original.key).first();
    if (!upload) throw new Problem(410, "source_gone", "The video you uploaded is not kept any more.", "Upload it again and make new clips.");
  }
  const parsed = parseEditDoc(edit.doc_json, OPTIONS);
  if (!parsed.ok) throw badEdit(parsed.errors);
  const { clip: file, measured } = await sources(env, userId, edit.job_id, edit.clip);
  const about = (file.video ?? {}) as Record<string, unknown>;
  // The files of its overlays, by this person's own keys; an overlay whose file is not there cannot be exported.
  const keys = await assetKeys(env, userId, parsed.doc);
  // An insert whose footage is not there stops the export, unless the words it was over are cut: then it is not in the video.
  const lay = layout(parsed.doc, { frames: false });
  const overlays = Object.entries(parsed.doc.overlays ?? {});
  const lost = new Set(overlays.filter(([, { asset }]) => asset.startsWith("broll_") && !Object.hasOwn(keys, asset)).map(([id]) => id));
  if (overlays.some(([id, { from, to }]) => lost.has(id) && range(lay, from, to))) {
    throw new Problem(422, "unsupported", "Some b-roll footage in this edit is missing.", "Under B-roll, change it or remove it.");
  }
  let lowered;
  try {
    lowered = toClipFile({ ...parsed.doc, overlays: Object.fromEntries(overlays.filter(([id]) => !lost.has(id))) }, {
      key: text(about.key),
      origin: text(about.origin),
      title: text(about.title),
      language: text(about.language),
      transcript: text(about.transcript),
      width: measured.width,
      height: measured.height,
      duration: measured.duration,
      file: (asset) => Object.hasOwn(keys, asset),
    });
  } catch (error) {
    if (error instanceof SourceMismatch) throw badEdit(error.issues);
    throw error;
  }
  // Never an export that silently leaves out what was asked for.
  if (lowered.unsupported.length) {
    throw new Problem(422, "unsupported", "Some of this edit cannot be exported yet.", "Undo those changes.", { unsupported: lowered.unsupported.slice(0, 30) });
  }
  // What has to be fetched goes with where the kept parts lie, not with how long the finished video is.
  const { kept } = lowered.clip;
  const window = Math.max(...kept.map((part) => part.end)) - Math.min(...kept.map((part) => part.start));
  // The engine fetches one stretch, from the first kept moment to the last, and takes no longer one than a recording.
  if (window > LONGEST_RECORDING_SECONDS) {
    throw new Problem(422, "too_spread", "The parts of this edit lie too far apart in the video to export.", "Keep them within 15 minutes of each other.");
  }
  const seconds = Math.ceil(layout(parsed.doc, { frames: false }).duration) + 1;
  const { credits, runSeconds } = renderPrice(env, window, seconds, original.type === "youtube");
  await limit(env.DB, `renders:hour:${userId}`, 30, 60 * 60);
  await limit(env.DB, `renders:day:${userId}`, 100, 24 * 60 * 60);

  const id = randomHex(16);
  const key = `u/${userId}/j/${id}/edit.json`;
  // There before the job is, so that no engine can be started without it.
  await env.FILES.put(key, JSON.stringify(lowered.clip));
  let queued = false;
  try {
    queued = await queueJob(env, userId, {
      id,
      kind: "edit",
      source: { ...marker, edit: { ...marker.edit, seconds, ...(Object.keys(keys).length && { assets: keys }) } },
      options: JSON.parse(from.options_json) as object,
      credits,
      runSeconds,
    });
  } finally {
    if (!queued) await env.FILES.delete(key);
  }
  if (!queued) return json({ jobId: await sameRender(env, userId, marker), credits: 0 });
  await audit(env, "edit_render", userId);
  ctx.waitUntil(admit(env));
  return json({ jobId: id, credits });
}
