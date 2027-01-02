// Fair share. Jobs are taken lane by lane, oldest first. A new job's lane is the one being served now, or one behind the
// same person's last job: so everybody's first job goes before anybody's second, and no job is passed for ever.
// It is admitted while there is room, for the person and in all, and while neither daily cost cap is reached.
import { onAMachine, probeKey, spentSql, userCapSql, userCapsMicro, userSpentSql } from "./costcap";
import { callEngine, unknownToEngine } from "./engine";
import { motionOn } from "./edits";
import { limits, now, secretIsGood, type Env } from "./env";
import { engineFaceless, type FacelessJob } from "./faceless";
import { finishJob, JOB_HELD_SQL } from "./lifecycle";
import { paidSeconds, wholePaidSeconds } from "./pricing";
import { wasDeleted } from "./tombstones";
import type { AutoEdit } from "./jobs";

const START_TRIES = 5;
/** While the engine does not know our token (a key being changed, a deploy half done): once a minute, for half an hour. */
const UNKNOWN_TRIES = 30;
/** A Worker waits for at most 6 answers at once; one call starts no more than this many, the queue carries on. */
const STARTS_AT_ONCE = 6;
const STARTS_A_CALL = 48;

export interface StartingJob {
  id: string;
  user_id: string;
  kind: string;
  source_json: string;
  options_json: string;
  start_attempts: number;
}

/**
 * Takes the next waiting job, in one statement so that two callers cannot take the same one or go over a limit. A job
 * that was accepted earlier is not started once a cost cap is reached meanwhile.
 */
async function claim(env: Env): Promise<StartingJob | null> {
  const { maxRunningGlobal, maxRunningPerUser, dailyCostCapUsd } = limits(env);
  return env.DB.prepare(
    `UPDATE jobs SET status = 'starting', admitted_at = ?1, updated_at = ?1, start_attempts = start_attempts + 1
     WHERE id = (
       SELECT j.id FROM jobs j
       WHERE j.status = 'queued' AND (j.retry_at IS NULL OR j.retry_at <= ?1)
         AND EXISTS (SELECT 1 FROM users u WHERE u.id = j.user_id AND u.disabled = 0)
         AND (SELECT COUNT(*) FROM jobs r WHERE ${onAMachine("r", "?1")}) < ?2
         AND (SELECT COUNT(*) FROM jobs r WHERE r.user_id = j.user_id AND ${onAMachine("r", "?1")}) < ?3
         AND ${spentSql(env, "?1", "?4")} < ?5
         AND ${userSpentSql(env, "j.user_id", "?1")} < ${userCapSql("j.user_id", "?6", "?7")}
       ORDER BY j.lane, j.created_at, j.rowid LIMIT 1)
     RETURNING id, user_id, kind, source_json, options_json, start_attempts`,
  )
    .bind(now(), maxRunningGlobal, maxRunningPerUser, await probeKey(), Math.round(dailyCostCapUsd * 1_000_000), ...userCapsMicro(env))
    .first<StartingJob>();
}

/** Whether the feature a queued job belongs to is still on: it can have been switched off while the job waited. */
function switchedOn(env: Env, kind: string): boolean {
  const flags: Record<string, string | undefined> = {
    faceless: env.FACELESS_ENABLED,
    faceless_script: env.FACELESS_ENABLED,
    broll: env.BROLL_ENABLED,
    hooks: env.HOOKS_ENABLED,
    ai_edit: env.AI_EDIT_ENABLED,
    edit: env.EDIT_RENDERS,
    edit_full: env.EDITOR_ENABLED,
  };
  return !Object.hasOwn(flags, kind) || flags[kind] === "true";
}

/** Calls Modal. A refusal ends the job; no answer, or a token it does not know yet, puts it back in line to be tried again. */
async function start(env: Env, job: StartingJob): Promise<void> {
  // Deleted, and back by a restore: nothing is done for them.
  if (await wasDeleted(env, job.user_id)) return void (await finishJob(env, job.id, "cancelled"));
  // The credits held go back with the failure.
  if (!switchedOn(env, job.kind)) return void (await finishJob(env, job.id, "failed", { code: "service_down" }));
  const source = JSON.parse(job.source_json) as {
    type: string;
    url?: string;
    videoId?: string;
    key?: string;
    /** "Edit my video" of several files: the uploads the engine joins into the one at `key`. */
    takes?: string[];
    /** How much work joining them is (jobs.ts). */
    takesLoad?: number;
    /** The upload's name, or the link's video's. */
    title?: string;
    /** A render of an edited clip (edits.ts). */
    edit?: { from: string; clip: number; seconds: number; assets?: Record<string, string> };
    /** A change asked of the AI (aiedit.ts). */
    ai?: { instruction: string; seconds: number; motion?: boolean };
    /** "Edit my video" (kind `edit_full`, jobs.ts). A later render or AI edit of it carries this too. */
    auto?: AutoEdit;
    brollCredits?: number;
    /** B-roll asked for (broll.ts). */
    broll?: { seconds: number };
    /** A faceless video or its script (faceless.ts). */
    faceless?: FacelessJob;
    /** Hooks asked for (hooks.ts). */
    hooks?: { seconds: number };
  };
  // A job can wait in line: motion graphics switched off meanwhile are not asked for.
  if (!motionOn(env)) {
    delete source.auto?.motion;
    delete source.ai?.motion;
  }
  // The same for the clean look and for b-roll (which is then not paid for either: the video is told of without it).
  if (env.CLEAN_ENABLED !== "true") delete source.auto?.style;
  if (env.BROLL_ENABLED !== "true") delete source.auto?.broll;
  const options = JSON.parse(job.options_json) as { maxClips: number };
  const api = env.API_URL.replace(/\/$/, "");
  // The engine refuses a longer video than what is held for this job pays for, so no two jobs count the same credits.
  const { held } = (await env.DB.prepare(`SELECT ${JOB_HELD_SQL} AS held`).bind(job.id).first<{ held: number }>())!;
  const prefix = `u/${job.user_id}/j/${job.id}/`;
  const { edit, ai, broll, faceless, hooks } = source;
  const whole = job.kind === "edit_full";
  const body = {
    jobId: job.id,
    userId: job.user_id,
    source: faceless ? { type: "faceless" } : source.type === "youtube" ? { type: "youtube", url: source.url } : { type: "upload", key: source.key, ...(whole && { name: source.title, ...(source.takes && { takes: source.takes }) }) },
    // A hint for the shared cache `cache/yt/<videoId>/` (docs/phase1-plan.md); only a link has one.
    ...(source.videoId && { videoId: source.videoId }),
    options,
    // For a video's clips or a whole recording, the longest one the hold pays for; for an edit's jobs, how long the clip is.
    maxSeconds: faceless?.maxSeconds ?? (edit ?? ai ?? broll ?? hooks)?.seconds ?? (whole ? wholePaidSeconds(held - (source.brollCredits ?? 0)) : paidSeconds(env, held, source.type === "youtube" ? options.maxClips : undefined)),
    // docs/phase2-editing.md, "AI edit my video".
    // `docFaces`: this API takes a document that says where the faces are; the engine writes them only when told so.
    ...(whole && { kind: "edit_full", autoEdit: source.auto, docFaces: true }),
    ...(whole && source.takes && { takesLoad: source.takesLoad }),
    // docs/phase2-editing.md, "Engine: render an edit".
    ...(edit && {
      kind: "edit",
      edit: { sourcePrefix: `u/${job.user_id}/j/${edit.from}/`, clip: edit.clip, clipKey: `${prefix}edit.json`, ...(edit.assets && { assets: edit.assets }) },
    }),
    // docs/phase2-editing.md, "AI edit".
    ...(ai && { kind: "ai_edit", ai: { instruction: ai.instruction, ...(ai.motion && { motion: true }) } }),
    // docs/phase2-editing.md, "B-roll".
    ...(broll && { kind: "broll" }),
    // docs/phase3-faceless.md, "Engine".
    ...(faceless && { kind: job.kind, maxUsd: faceless.maxUsd, faceless: engineFaceless(faceless, prefix) }),
    // docs/phase2-editing.md, "Hooks, title and thumbnails".
    ...(hooks && { kind: "hooks" }),
    r2Prefix: prefix,
    // The one place the engine takes these from: what was quoted and what is charged must not differ.
    proxy: { on: limits(env).youtubeProxy, usdPerGb: limits(env).proxyUsdPerGb },
    callbackUrl: `${api}/internal/jobs/${job.id}/events`,
  };
  let status = 0;
  try {
    const response = await callEngine(env, env.MODAL_START_URL, body, 20_000);
    status = response.status;
    await response.body?.cancel();
  } catch (error) {
    console.error("start_job", job.id, (error as Error).name);
  }
  if (status >= 200 && status < 300) {
    await env.DB.prepare("UPDATE jobs SET status = 'running', started_at = COALESCE(started_at, ?2), updated_at = ?2 WHERE id = ?1 AND status = 'starting'")
      .bind(job.id, now())
      .run();
    return;
  }
  console.error("start_job answered", job.id, status);
  const unknown = unknownToEngine(status);
  const refused = !unknown && status >= 400 && status < 500 && status !== 408 && status !== 429;
  if (refused || job.start_attempts >= (unknown ? UNKNOWN_TRIES : START_TRIES)) return void (await finishJob(env, job.id, "failed", { code: "service_down" }));
  const delaySeconds = unknown ? 60 : job.start_attempts * 15;
  await env.DB.prepare("UPDATE jobs SET status = 'queued', retry_at = ?2 WHERE id = ?1 AND status = 'starting'")
    .bind(job.id, now() + delaySeconds)
    .run();
  await env.ADMIT_QUEUE.send({ type: "admit" }, { delaySeconds });
}

/** Starts as many waiting jobs as there is room for. Safe to call at any time, any number of times at once. */
export async function admit(env: Env): Promise<void> {
  if (env.ADMISSION_PAUSED === "1") return;
  if (!secretIsGood(env.MODAL_START_TOKEN)) {
    console.error("MODAL_START_TOKEN is missing or shorter than 32 characters: no job is started");
    return;
  }
  for (let started = 0; started < STARTS_A_CALL; started += STARTS_AT_ONCE) {
    // Claimed just before they are started, so that none is left waiting as "starting".
    const claimed: StartingJob[] = [];
    while (claimed.length < STARTS_AT_ONCE) {
      const job = await claim(env);
      if (!job) break;
      claimed.push(job);
    }
    await Promise.all(claimed.map((job) => start(env, job)));
    if (claimed.length < STARTS_AT_ONCE) return;
  }
  await env.ADMIT_QUEUE.send({ type: "admit" });
}
