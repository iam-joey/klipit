// What the engine says about a job: `POST /internal/jobs/:id/events`, signed with HMAC-SHA256 over the body.
import { admit } from "./admission";
import { dropFiles, keepSuggestion } from "./aiedit";
import { dropBrollFiles, keepBroll } from "./broll";
import { hasContact, keepFaceless } from "./faceless";
import { keepWhole } from "./edits";
import { dropHooksFiles, keepHooks } from "./hooks";
import { EDIT_KINDS } from "./jobs";
import { hmacMatches } from "./crypto";
import { now, secretIsGood, type Env } from "./env";
import { badInput, json, jsonObject, notFound, Problem, readBody, type Context } from "./http";
import { ACTIVE, chargeStatements, finishStatements, GOING, noteShortfall } from "./lifecycle";
import { MAX_JOB_USD, wholePrice } from "./pricing";

/** What an event may be. A `heartbeat` only says the job is still at work: it is not kept, and has no number of its own. */
const TYPES = ["step_started", "step_done", "clip_ready", "failed", "done", "heartbeat"] as const;
const MAX_TIME_SKEW = 300;

interface Event {
  seq: number;
  type: (typeof TYPES)[number];
  step: string | null;
  /** `reason`: why the moment was picked, where it was. `recordingSeconds`: how far into a whole recording its video goes, said only where the engine had to end it early (its picture stops). `broll`: how many inserts a whole recording's video was made with. */
  clip: { n: number; title: string; seconds: number; recordingSeconds?: number; broll?: number; reason: string | null } | null;
  clipNumber: number | null;
  usage: unknown[];
  costMicroUsd: number;
  errorCode: string;
}

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === "object" && value !== null && !Array.isArray(value);
const amount = (value: unknown, most: number): value is number => typeof value === "number" && Number.isFinite(value) && value >= 0 && value <= most;
const count = (value: unknown, most: number): value is number => Number.isInteger(value) && amount(value, most);

/** Checks the body field by field; anything else it carries is ignored. */
function readEvent(body: Record<string, unknown>): Event {
  const bad = (what: string) => badInput(`The event's ${what} is not right.`);
  if (!count(body.seq, Number.MAX_SAFE_INTEGER)) throw bad("seq");
  if (!TYPES.includes(body.type as Event["type"])) throw bad("type");
  const step = body.step ?? null;
  if (step !== null && !(typeof step === "string" && /^[a-z_]{1,30}$/.test(step))) throw bad("step");

  let clip: Event["clip"] = null;
  let clipNumber: number | null = null;
  const given = body.clip ?? null;
  if (body.type === "clip_ready") {
    if (!isObject(given) || !count(given.n, 100) || given.n < 1) throw bad("clip");
    if (typeof given.title !== "string" || given.title.length > 500 || !amount(given.seconds, 3600)) throw bad("clip");
    const recording = given.recordingSeconds ?? undefined;
    if (recording !== undefined && !amount(recording, 3600)) throw bad("clip");
    const broll = given.broll ?? undefined;
    if (broll !== undefined && !count(broll, 8)) throw bad("clip");
    // Words to show, nothing more: a clip is not refused for want of them.
    const reason = typeof given.reason === "string" ? given.reason.replace(/[\p{Cc}\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]+/gu, " ").trim().slice(0, 300) : "";
    // (A model that read a stranger's video wrote them: none that gives a number to ring or an address is kept.)
    clip = { n: given.n, title: given.title.slice(0, 200), seconds: given.seconds, recordingSeconds: recording, broll, reason: reason && !hasContact(reason) ? reason : null };
    clipNumber = given.n;
  } else if (given !== null) {
    const n = isObject(given) ? given.n : given;
    if (!count(n, 100)) throw bad("clip");
    clipNumber = n;
  }

  const usage = body.usage ?? [];
  if (!Array.isArray(usage) || usage.length > 100) throw bad("usage");
  let costMicroUsd = 0;
  for (const line of usage) {
    if (!isObject(line) || !amount(line.costUsd, MAX_JOB_USD) || !amount(line.units ?? 0, Number.MAX_SAFE_INTEGER)) throw bad("usage");
    costMicroUsd += Math.round(line.costUsd * 1_000_000);
  }

  const error = body.error;
  const errorCode = isObject(error) && typeof error.code === "string" ? error.code.slice(0, 50) : "";
  return { seq: body.seq, type: body.type as Event["type"], step, clip, clipNumber, usage, costMicroUsd, errorCode };
}

async function signed(env: Env, body: Uint8Array, signature: string): Promise<boolean> {
  if (await hmacMatches(env.ENGINE_EVENTS_SECRET, body, signature)) return true;
  const previous = env.ENGINE_EVENTS_SECRET_PREVIOUS;
  return secretIsGood(previous) && hmacMatches(previous, body, signature);
}

/** What a whole recording's video is charged, when that may be less than its hold; undefined when it is the hold. */
function wholeCharge(sourceJson: string, recording: number | undefined, inserts = 0): number | undefined {
  const { seconds, brollCredits } = JSON.parse(sourceJson) as { seconds?: number; brollCredits?: number };
  if (!brollCredits) return recording === undefined ? undefined : wholePrice(recording).credits;
  return wholePrice(recording ?? seconds!).credits + (inserts > 0 ? brollCredits : 0);
}

export async function jobEvent({ env, request, ctx, params }: Context): Promise<Response> {
  if (!secretIsGood(env.ENGINE_EVENTS_SECRET)) {
    console.error("ENGINE_EVENTS_SECRET is missing or shorter than 32 characters: events are refused");
    throw new Problem(503, "service_down", "Events cannot be taken right now.");
  }
  // The signature first, over the bytes as they came: nothing unsigned is even read.
  const raw = await readBody(request);
  if (!(await signed(env, raw, request.headers.get("x-clipkit-signature") ?? ""))) throw new Problem(401, "not_signed_in", "The signature is not right.");

  const body = jsonObject(raw);
  if (!body) throw badInput("Send a JSON object.");
  // The job and the time are part of what is signed: one job's event cannot be played on another, or much later.
  if (body.jobId !== params.id) throw badInput("The event's jobId is not this job's.");
  if (!(typeof body.ts === "number" && Math.abs(now() - body.ts) <= MAX_TIME_SKEW)) throw badInput("The event's ts is not the time now.");
  const event = readEvent(body);

  const job = await env.DB.prepare("SELECT id, user_id, status, kind, source_json FROM jobs WHERE id = ?1")
    .bind(params.id!)
    .first<{ id: string; user_id: string; status: string; kind: string; source_json: string }>();
  const at = now();
  const insert = (step: string | null, clip: number | null, conflict = "") =>
    env.DB.prepare(
      `INSERT INTO job_events (job_id, seq, type, step, clip, usage_json, cost_microusd, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8) ${conflict}`,
    ).bind(params.id!, event.seq, event.type, step, clip, JSON.stringify(event.usage), event.costMicroUsd, at);

  // An ended or deleted job changes no more, but what the engine spent on it still counts towards the daily cap.
  // `cancel` tells the engine to stop, which also frees the job's place among the running.
  if (job && event.type === "heartbeat" && GOING.includes(job.status)) {
    // Heard from: the watch for lost jobs (`maintenance.ts`) starts its wait again.
    await env.DB.prepare(`UPDATE jobs SET updated_at = ?2 WHERE id = ?1 AND status IN ${ACTIVE}`).bind(job.id, at).run();
    return json({ ok: true });
  }
  if (!job || !GOING.includes(job.status)) {
    // A heartbeat is sent while steps still run: the job keeps its place and its cost held until the engine, which is
    // told here to stop, sends what ran.
    if (event.type !== "heartbeat") {
      await env.DB.batch([
        insert(null, null, "ON CONFLICT(job_id, seq) DO NOTHING"),
        env.DB.prepare("UPDATE jobs SET stopping_until = NULL WHERE id = ?1").bind(params.id!),
      ]);
    }
    if (!job) throw notFound();
    ctx.waitUntil(admit(env));
    return json(job.status === "done" ? { ok: true, ignored: true } : { ok: true, cancel: true });
  }

  // An AI edit, b-roll or a script makes no clips, whatever its engine says, and a whole recording made tight, or a
  // faceless video, is its job's one.
  const single = job.kind === "edit_full" || job.kind === "faceless";
  if (event.clip && (EDIT_KINDS.includes(job.kind) || (single && event.clip.n !== 1))) throw badInput("The event's clip is not right.");

  const statements = [
    // The key (job, seq) makes a repeat fail here and undo the whole batch.
    insert(event.step, event.clipNumber),
    env.DB.prepare(`UPDATE jobs SET status = 'running', started_at = COALESCE(started_at, ?2), updated_at = ?2 WHERE id = ?1 AND status IN ${ACTIVE}`).bind(job.id, at),
  ];
  if (event.clip) {
    // The keys are ours, made from the job and the number; nothing in the event names a file.
    const folder = `u/${job.user_id}/j/${job.id}/clips/${event.clip.n}`;
    // Said only of a whole recording that was ended early.
    const recording = job.kind === "edit_full" ? event.clip.recordingSeconds : undefined;
    statements.push(
      env.DB.prepare(
        `INSERT INTO clips (job_id, user_id, n, title, seconds, video_key, thumb_key, recording_seconds, reason, broll)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10 FROM jobs WHERE id = ?1 AND status IN ${ACTIVE}
         ON CONFLICT(job_id, n) DO UPDATE SET title = excluded.title, seconds = excluded.seconds, reason = excluded.reason`,
      ).bind(job.id, job.user_id, event.clip.n, event.clip.title, event.clip.seconds, `${folder}.mp4`, `${folder}.jpg`, recording ?? null, event.clip.reason, event.clip.broll ?? null),
      // A clip is paid for as it is delivered, with everything the job has cost up to it.
      ...chargeStatements(
        env,
        job.id,
        `clip:${event.clip.n}`,
        `j.status IN ${ACTIVE} AND EXISTS (SELECT 1 FROM clips c WHERE c.job_id = j.id AND c.n = ?5)`,
        event.clip.n,
        // A recording cut short is priced as one that long, and b-roll is paid only when the video has it. The hold is
        // still the most that is paid.
        job.kind === "edit_full" ? wholeCharge(job.source_json, recording, event.clip.broll) : undefined,
      ),
    );
  }
  const ends = event.type === "done" || event.type === "failed";
  if (event.type === "done") {
    // What the AI, the b-roll or the hooks step suggests is kept only when the editor would take it; if not, the job failed.
    const kept = job.kind === "ai_edit" ? await keepSuggestion(env, job) : job.kind === "broll" ? await keepBroll(env, job) : job.kind === "hooks" ? await keepHooks(env, job) : await keepFaceless(env, job);
    const unusable = job.kind === "faceless_script" ? "draft_dropped" : "bad_reply";
    statements.push(...(kept ?? []), ...(kept ? finishStatements(env, job.id, "done") : finishStatements(env, job.id, "failed", { code: unusable })));
    // The video is delivered whatever becomes of its document, which the editor can still make when it is opened.
    if (job.kind === "edit_full") statements.push(...(await keepWhole(env, job)));
  }
  if (event.type === "failed") statements.push(...finishStatements(env, job.id, "failed", { code: event.errorCode }));

  try {
    await env.DB.batch(statements);
  } catch (error) {
    if (String(error).includes("UNIQUE constraint failed: job_events")) return json({ ok: true, duplicate: true });
    throw error;
  }
  if (ends) {
    if (job.kind === "ai_edit") ctx.waitUntil(dropFiles(env, job));
    // (A whole recording's footage has by now been kept, where its video has it.)
    if (job.kind === "broll" || job.kind === "edit_full") ctx.waitUntil(dropBrollFiles(env, job));
    if (job.kind === "hooks") ctx.waitUntil(dropHooksFiles(env, job));
    if (event.type === "done") ctx.waitUntil(noteShortfall(env, job.id));
    ctx.waitUntil(admit(env));
  }
  return json({ ok: true });
}
