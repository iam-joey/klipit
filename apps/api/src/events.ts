// What the engine says about a job: `POST /internal/jobs/:id/events`, signed with HMAC-SHA256 over the body.
import { admit, secretIsGood } from "./admission";
import { hmacMatches } from "./crypto";
import { now, type Env } from "./env";
import { badInput, json, notFound, Problem, type Context } from "./http";
import { ACTIVE, finishStatements, noteShortfall } from "./lifecycle";

const MAX_BYTES = 64 * 1024;
const TYPES = ["step_started", "step_done", "clip_ready", "failed", "done"] as const;
/** The most one usage line may cost, in dollars: far above any real job. */
const MAX_LINE_USD = 100;
const MAX_TIME_SKEW = 300;

interface Event {
  seq: number;
  type: (typeof TYPES)[number];
  step: string | null;
  clip: { n: number; title: string; seconds: number } | null;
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
    clip = { n: given.n, title: given.title.slice(0, 200), seconds: given.seconds };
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
    if (!isObject(line) || !amount(line.costUsd, MAX_LINE_USD) || !amount(line.units ?? 0, Number.MAX_SAFE_INTEGER)) throw bad("usage");
    costMicroUsd += Math.round(line.costUsd * 1_000_000);
  }
  if (costMicroUsd > MAX_LINE_USD * 1_000_000) throw bad("usage");

  const error = body.error;
  const errorCode = isObject(error) && typeof error.code === "string" ? error.code.slice(0, 50) : "";
  return { seq: body.seq, type: body.type as Event["type"], step, clip, clipNumber, usage, costMicroUsd, errorCode };
}

async function signed(env: Env, body: string, signature: string): Promise<boolean> {
  if (await hmacMatches(env.ENGINE_EVENTS_SECRET, body, signature)) return true;
  const previous = env.ENGINE_EVENTS_SECRET_PREVIOUS;
  return secretIsGood(previous) && hmacMatches(previous, body, signature);
}

export async function jobEvent({ env, request, ctx, params }: Context): Promise<Response> {
  if (!secretIsGood(env.ENGINE_EVENTS_SECRET)) {
    console.error("ENGINE_EVENTS_SECRET is missing or shorter than 32 characters: events are refused");
    throw new Problem(503, "service_down", "Events cannot be taken right now.");
  }
  const tooBig = new Problem(413, "bad_input", "The event is too big.");
  if (Number(request.headers.get("content-length") ?? 0) > MAX_BYTES) throw tooBig;
  const raw = await request.text();
  if (raw.length > MAX_BYTES) throw tooBig;
  // The signature first: nothing unsigned is even read.
  if (!(await signed(env, raw, request.headers.get("x-clipkit-signature") ?? ""))) throw new Problem(401, "not_signed_in", "The signature is not right.");

  let body: unknown;
  try {
    body = JSON.parse(raw);
  } catch {
    body = null;
  }
  if (!isObject(body)) throw badInput("Send a JSON object.");
  // When they are there, the job and the time are part of what was signed: one job's event cannot be played on another.
  if (body.jobId !== undefined && body.jobId !== params.id) throw badInput("The event is for another job.");
  if (body.ts !== undefined && !(typeof body.ts === "number" && Math.abs(now() - body.ts) <= MAX_TIME_SKEW)) throw badInput("The event is too old.");
  const event = readEvent(body);

  const job = await env.DB.prepare("SELECT id, user_id, status FROM jobs WHERE id = ?1").bind(params.id!).first<{ id: string; user_id: string; status: string }>();
  if (!job) throw notFound();
  // An ended job stays ended. `cancel` tells the engine to stop working on it.
  if (job.status === "cancelled" || job.status === "failed") return json({ ok: true, cancel: true });
  if (job.status === "done") return json({ ok: true, ignored: true });

  const at = now();
  const statements = [
    // The key (job, seq) makes a repeat fail here and undo the whole batch.
    env.DB.prepare(
      "INSERT INTO job_events (job_id, seq, type, step, clip, usage_json, cost_microusd, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
    ).bind(job.id, event.seq, event.type, event.step, event.clipNumber, JSON.stringify(event.usage), event.costMicroUsd, at),
    env.DB.prepare(`UPDATE jobs SET status = 'running', started_at = COALESCE(started_at, ?2), updated_at = ?2 WHERE id = ?1 AND status IN ${ACTIVE}`).bind(job.id, at),
  ];
  if (event.clip) {
    // The keys are ours, made from the job and the number; nothing in the event names a file.
    const folder = `u/${job.user_id}/j/${job.id}/clips/${event.clip.n}`;
    statements.push(
      env.DB.prepare(
        `INSERT INTO clips (job_id, user_id, n, title, seconds, video_key, thumb_key)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 FROM jobs WHERE id = ?1 AND status IN ${ACTIVE}
         ON CONFLICT(job_id, n) DO UPDATE SET title = excluded.title, seconds = excluded.seconds`,
      ).bind(job.id, job.user_id, event.clip.n, event.clip.title, event.clip.seconds, `${folder}.mp4`, `${folder}.jpg`),
    );
  }
  const ends = event.type === "done" || event.type === "failed";
  if (event.type === "done") statements.push(...finishStatements(env, job.id, "done"));
  if (event.type === "failed") statements.push(...finishStatements(env, job.id, "failed", { code: event.errorCode }));

  try {
    await env.DB.batch(statements);
  } catch (error) {
    if (String(error).includes("UNIQUE constraint failed: job_events")) return json({ ok: true, duplicate: true });
    throw error;
  }
  if (ends) {
    ctx.waitUntil(noteShortfall(env, job.id));
    ctx.waitUntil(admit(env));
  }
  return json({ ok: true });
}
