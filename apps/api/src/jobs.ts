import { admit } from "./admission";
import { randomHex } from "./crypto";
import { spentToday, userAtCap } from "./costcap";
import { balances, HELD_SQL, needsCredits, outOfCredits } from "./credits";
import { limits, now, secretIsGood, type Env } from "./env";
import { likelySeconds, secondsLeft } from "./eta";
import { failureProblem, failureWords, OURS_ALONE, paused } from "./failures";
import { badInput, json, notFound, Problem, readJson, text, type Context } from "./http";
import { ACTIVE, CHARGED_SQL, finishJob } from "./lifecycle";
import { collectOwed, owedCredits } from "./payments";
import { brollPrice, MAX_JOB_MICRO_USD, LONGEST_RECORDING_SECONDS, MAX_SECONDS, MOST_TAKES, price, wholePrice } from "./pricing";
import { probeVideo, uploadSeconds, type Measured } from "./probe";
import { limit } from "./ratelimit";
import { requireUser } from "./session";
import { downloadUrl } from "./storage";
import { defaultTemplate } from "./templates";
import { brollOn, findLimit, putGallery } from "./broll";

export const STEPS = ["fetch", "transcript", "pick", "render", "finish"];
/** The steps of an `edit_full` job ("Edit my video"): the talk is cut instead of clips being picked. */
const WHOLE_STEPS = ["fetch", "transcript", "clean", "render", "finish"];
/** The steps of the kinds that are not made into clips; docs/phase3-faceless.md names the faceless ones. An export of an edit only renders. */
const KIND_STEPS: Record<string, string[]> = { edit_full: WHOLE_STEPS, edit: ["render", "finish"], faceless: ["voice", "pictures", "render"], faceless_script: ["script"] };

/** What an `edit_full` job's `source_json.auto` says: how hard the talk is cut, the shape of the video made, whether motion graphics and b-roll are added to it, and its look. */
export interface AutoEdit {
  strength: "light" | "normal" | "strong";
  format: "9:16" | "16:9";
  /** Only ever `true`: left out, there are none. */
  motion?: true;
  /** Stock footage laid over it (the engine's `broll` step, after `clean`). Only ever `true`: left out, there is none. */
  broll?: true;
  /** The clean look: opening words, captions with one word highlighted, punch-ins. Left out, the video is only cut tight. */
  style?: "clean";
}

interface Source {
  type: "youtube" | "upload" | "faceless";
  /** "Edit my video": the recording's length as measured, which its price is of. */
  seconds?: number;
  url?: string;
  videoId?: string;
  key?: string;
  /** "Edit my video" of several files: their uploads' keys, in the order they are joined. `key` is the joined one. */
  takes?: string[];
  /** How much work joining them is (`joinWork`), by which the engine picks the machine. */
  takesLoad?: number;
  title: string;
  auto?: AutoEdit;
  /** What of the hold is for b-roll: paid only when the video has it (events.ts). */
  brollCredits?: number;
}

/** Only a link to one YouTube video, rebuilt from its id: the person's own text never reaches the engine. */
export function youtubeUrl(input: string): string | null {
  let link = input.trim();
  if (/^((www|m)\.)?(youtube\.com|youtu\.be)\//i.test(link)) link = `https://${link}`;
  let url: URL;
  try {
    url = new URL(link);
  } catch {
    return null;
  }
  if (url.protocol !== "https:" || url.username || url.password || url.port) return null;
  let id: string | null | undefined;
  if (url.hostname === "youtu.be") id = url.pathname.slice(1);
  else if (["youtube.com", "www.youtube.com", "m.youtube.com"].includes(url.hostname)) {
    id = url.pathname === "/watch" ? url.searchParams.get("v") : /^\/shorts\/([^/]+)\/?$/.exec(url.pathname)?.[1];
  }
  return id && /^[A-Za-z0-9_-]{11}$/.test(id) ? `https://www.youtube.com/watch?v=${id}` : null;
}

/**
 * `autoEdit` of the request, each choice in its words; what is left out is the default. Motion graphics are on unless turned
 * off, and there are none while they are switched off here (`MOTION_ENABLED`), whatever is asked. B-roll is off unless asked
 * for. B-roll (`BROLL_ENABLED`) and a style (`CLEAN_ENABLED`) are refused while switched off.
 */
function autoEdit(value: unknown, motionOpen: boolean, cleanOpen: boolean, brollOpen: boolean): AutoEdit {
  const asked = value ?? {};
  const bad = () => badInput("The cut is light, normal or strong, the shape 9:16 or 16:9, motion graphics and b-roll on or off, and the style clean or left out.");
  if (typeof asked !== "object" || Array.isArray(asked) || Object.keys(asked).some((key) => !["strength", "format", "motion", "broll", "style"].includes(key))) throw bad();
  const { strength = "normal", format = "9:16", motion = true, broll = false, style } = asked as Record<string, unknown>;
  if (!["light", "normal", "strong"].includes(strength as string) || !["9:16", "16:9"].includes(format as string) || typeof motion !== "boolean" || typeof broll !== "boolean" || (style !== undefined && (style !== "clean" || !cleanOpen))) throw bad();
  // Said, not dropped: it is paid for, and the person would be waiting to see it.
  if (broll && !brollOpen) throw new Problem(503, "not_yet", "B-roll is not open yet.", "Turn B-roll off.");
  return { strength, format, ...(motion && motionOpen && { motion: true }), ...(broll && { broll: true }), ...(style && { style }) } as AutoEdit;
}

/** A finished upload of this person's. */
type Uploaded = Measured & { name: string; size: number };

async function uploadOf(env: Env, userId: string, key: string): Promise<Uploaded> {
  const upload = await env.DB.prepare("SELECT id, key, name, size, duration_seconds, take, silent, width, height, hdr FROM uploads WHERE user_id = ?1 AND key = ?2 AND status = 'complete'")
    .bind(userId, key)
    .first<Uploaded>();
  if (!upload) throw new Problem(404, "upload_missing", "That upload is not there any more.", "Upload the file again.");
  return upload;
}

/** The work of joining a file of `seconds`, in seconds of an ordinary 1080p one: more for a bigger picture, and twice for HDR. */
function joinWork(upload: Uploaded, seconds: number): number {
  const pixels = (upload.width ?? 0) * (upload.height ?? 0);
  // (Measured before sizes were kept: a file this heavy for its length is taken to be 4K.)
  const size = pixels ? Math.max(1, pixels / (1920 * 1080)) : upload.size / seconds > 2_500_000 ? 4 : 1;
  return seconds * size * (upload.hdr ? 2 : 1);
}

/** `source.keys`: the uploads to join, in order, each once. */
function takeKeys(value: unknown): string[] {
  const keys = Array.isArray(value) ? value.map(text) : [];
  if (!keys.length || keys.length > MOST_TAKES || keys.includes("") || new Set(keys).size !== keys.length) {
    throw badInput(`Choose up to ${MOST_TAKES} different files.`);
  }
  return keys;
}

/**
 * The request of `estimate` and of a new job, checked. An upload must be this person's and complete. With
 * `kind: "edit_full"` the job makes no clips: it cuts the whole of an upload tight (docs/phase2-editing.md). Such a job may
 * be given several uploads (`source.keys`), which are joined in that order first.
 */
async function readRequest(env: Env, userId: string, request: Request) {
  const body = await readJson(request);
  let given = (body.source ?? {}) as Record<string, unknown>;
  const asked = (body.options ?? {}) as Record<string, unknown>;
  const kind = body.kind === undefined ? "clips" : body.kind;
  if (kind !== "clips" && kind !== "edit_full") throw badInput("A job makes clips, or edits a video.");
  const whole = kind === "edit_full" ? autoEdit(body.autoEdit, env.MOTION_ENABLED === "true", env.CLEAN_ENABLED === "true", brollOn(env)) : null;
  if (whole) {
    if (env.EDITOR_ENABLED !== "true") throw new Problem(503, "not_yet", "Editing your video is not open yet.");
    if (given.type !== "upload") throw badInput("Only a video you upload can be edited for now.", "Upload the file.");
  }
  let keys = given.type === "upload" && given.keys !== undefined ? takeKeys(given.keys) : null;
  if (keys?.length === 1) {
    given = { type: "upload", key: keys[0] };
    keys = null;
  }
  if (keys && !whole) throw badInput("Only \"Edit my video\" joins several files.", "Choose one file to make clips from.");
  let source: Source;
  /** For several files joined: what they take up together. */
  let bytes = 0;
  /** The video's length, asked of the engine; never what the browser says. */
  let length: () => Promise<number>;
  if (given.type === "youtube") {
    const url = youtubeUrl(text(given.url));
    if (!url) throw badInput("That is not a link to a YouTube video.", "Paste the link of one video.");
    const videoId = new URL(url).searchParams.get("v")!;
    const link: Source = { type: "youtube", url, videoId, title: url };
    source = link;
    length = async () => {
      // A look at a link costs us: only for an account that could pay for something.
      await needsCredits(env, userId);
      const found = await probeVideo(env, userId, videoId, url);
      link.title = found.title || url;
      return found.durationSeconds;
    };
  } else if (keys) {
    // Each is looked for before any is measured, which costs us.
    const uploads: Uploaded[] = [];
    for (const key of keys) uploads.push(await uploadOf(env, userId, key));
    bytes = uploads.reduce((sum, upload) => sum + upload.size, 0);
    source = { type: "upload", takes: keys, title: uploads[0]!.name, auto: whole! };
    length = async () => {
      let seconds = 0;
      let load = 0;
      for (const upload of uploads) {
        const lasts = await uploadSeconds(env, userId, upload);
        seconds += lasts;
        load += joinWork(upload, lasts);
      }
      // One with no sound gets silence; with none anywhere there is nothing to cut by.
      if (uploads.every((upload) => upload.silent)) throw failureProblem(400, "no_speech");
      source.takesLoad = Math.round(load);
      return seconds;
    };
  } else if (given.type === "upload") {
    const upload = await uploadOf(env, userId, text(given.key));
    source = { type: "upload", key: upload.key, title: upload.name, ...(whole && { auto: whole }) };
    length = async () => {
      const seconds = await uploadSeconds(env, userId, upload);
      // Kept as one of several files, and asked for by itself.
      if (upload.silent) throw failureProblem(400, "no_speech");
      return seconds;
    };
  } else {
    throw badInput("Nothing to make clips from.", "Paste a link or upload a video.");
  }

  const options = {
    contentType: text(asked.contentType) || "auto",
    language: text(asked.language) || "auto",
    maxClips: whole ? 1 : asked.maxClips === undefined ? 10 : typeof asked.maxClips === "number" ? asked.maxClips : 0,
  };
  if (!["auto", "podcast", "gaming"].includes(options.contentType)) throw badInput("The kind of video is auto, podcast or gaming.");
  if (!/^(auto|[a-z]{2}(-[A-Za-z]{2,4})?)$/.test(options.language)) throw badInput("That is not a language code.");
  if (!Number.isInteger(options.maxClips) || options.maxClips < 1 || options.maxClips > 60) throw badInput("The number of clips is from 1 to 60.");

  // Only once the rest of the request is right.
  const seconds = await length();
  if (seconds > MAX_SECONDS) throw badInput("That video is more than 4 hours long, which is more than Clipkit takes.", "Try a shorter video.");
  if (whole) {
    if (seconds > LONGEST_RECORDING_SECONDS) {
      if (keys) throw new Problem(400, "too_long", "Together those files are over 15 minutes long, which is more than can be edited for now.", "Remove some of them, or edit them in two goes.");
      throw new Problem(400, "too_long", "That recording is over 15 minutes long, which is more than can be edited for now.", "Record it in shorter parts, and edit each.");
    }
    source.seconds = seconds;
    const quote = wholePrice(seconds);
    if (whole.broll) {
      const extra = brollPrice(env);
      source.brollCredits = extra.credits;
      quote.credits += extra.credits;
      quote.runSeconds += extra.runSeconds;
    }
    return { kind, source, options, quote, bytes } as const;
  }
  // Only a link goes through the proxy, and what it downloads grows with the clips.
  const linkClips = source.type === "youtube" ? options.maxClips : undefined;
  return { kind, source, options, quote: price(env, seconds / 60, linkClips), bytes } as const;
}

/** How long a finished job has been taking lately. */
async function typicalSeconds(env: Env): Promise<number> {
  const row = await env.DB.prepare(
    `SELECT AVG(finished_at - started_at) AS seconds FROM
     (SELECT finished_at, started_at FROM jobs WHERE status = 'done' AND kind = 'clips' AND started_at IS NOT NULL ORDER BY finished_at DESC LIMIT 20)`,
  ).first<{ seconds: number | null }>();
  return Math.round(row?.seconds ?? 180);
}

/** The wait before a job `ahead` places back in line can start. */
async function waitSeconds(env: Env, userId: string, ahead: number): Promise<number> {
  const { maxRunningGlobal, maxRunningPerUser } = limits(env);
  const row = await env.DB.prepare(
    "SELECT COUNT(*) AS running, COALESCE(SUM(user_id = ?1), 0) AS mine FROM jobs WHERE status IN ('starting', 'running')",
  )
    .bind(userId)
    .first<{ running: number; mine: number }>();
  if (row!.running + ahead < maxRunningGlobal && row!.mine < maxRunningPerUser) return 0;
  return Math.ceil((ahead + 1) / Math.max(1, maxRunningGlobal)) * (await typicalSeconds(env));
}

/** `POST /api/jobs/estimate {source,options}` → `{credits, etaSeconds}`, and for several files joined `seconds`, their length together. */
export async function estimate(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request } = context;
  const asked = await readRequest(env, user.id, request);
  const { credits, runSeconds } = asked.quote;
  const run = await likelySeconds(env, asked.kind, runSeconds);
  const waiting = await env.DB.prepare("SELECT COUNT(*) AS n FROM jobs WHERE status = 'queued'").first<{ n: number }>();
  return json({ credits, etaSeconds: (await waitSeconds(env, user.id, waiting!.n)) + run, ...(asked.source.takes && { seconds: asked.source.seconds }) });
}

/** The lane of a new job (see admission.ts). `?1` is the user. */
const LANE_SQL = `MAX(
  COALESCE(
    (SELECT lane FROM jobs WHERE status IN ('starting', 'running') ORDER BY admitted_at DESC LIMIT 1),
    (SELECT MIN(lane) FROM jobs WHERE status = 'queued'),
    0),
  COALESCE((SELECT MAX(lane) + 1 FROM jobs WHERE user_id = ?1 AND status IN ${ACTIVE}), 0))`;

/**
 * A job that fails or is cancelled before its first clip costs us and not the person, so one person gets only so many of
 * those a day. Failures that are our own fault do not count. What they cost counts towards the person's daily cap too.
 * A mitigation: what to do about many accounts is the founder's decision (SECURITY-REVIEW-lane3.md, N1).
 * One cancelled while its clips were still being picked counts too: its first clips can be there, and paid for, before the
 * picking's AI has been reported, so it is never charged for (SECURITY-REVIEW-faster.md).
 * AI edits and b-roll cost far less and are counted by themselves, charged or not: those that fail stop no video work
 * (SECURITY-REVIEW-aiapi.md, L1).
 */
const UNPAID_A_DAY = 5;
const UNPAID_AI_EDITS_A_DAY = 10;
/** The small one-step jobs, which make no clip: a change to one clip's edit document (aiedit.ts, broll.ts, hooks.ts), a script (faceless.ts). */
export const EDIT_KINDS = ["ai_edit", "broll", "hooks", "faceless_script"];
export const EDIT_KINDS_SQL = `('${EDIT_KINDS.join("', '")}')`;
/** The kinds a person has only one of at work at a time. */
const ONE_AT_A_TIME = [...EDIT_KINDS, "faceless"];
const ONE_AT_A_TIME_SQL = `('${ONE_AT_A_TIME.join("', '")}')`;
/** `?3` is 1 to count the AI edits and b-roll, 0 to count everything else. */
const UNPAID_SQL = `SELECT COUNT(*) AS n FROM jobs j WHERE j.user_id = ?1 AND j.status IN ('failed', 'cancelled') AND j.finished_at > ?2
  AND (j.kind IN ${EDIT_KINDS_SQL}) = ?3
  AND COALESCE(json_extract(j.error_json, '$.code'), '') NOT IN (${OURS_ALONE.map((code) => `'${code}'`).join(", ")})
  AND EXISTS (SELECT 1 FROM job_events e WHERE e.job_id = j.id AND e.cost_microusd > 0)
  AND (j.kind IN ${EDIT_KINDS_SQL} OR NOT EXISTS (SELECT 1 FROM credit_ledger l WHERE l.job_id = j.id AND l.kind = 'charge')
    OR (j.kind = 'clips' AND j.status = 'cancelled' AND NOT EXISTS (SELECT 1 FROM job_events e WHERE e.job_id = j.id AND e.type = 'step_done' AND e.step = 'pick')))`;

/** Of the last purchase, this share may be lost to jobs that are never charged, on top of `UNPAID_BUDGET_USD`. */
const UNPAID_PURCHASE_SHARE = 0.1;

/**
 * Whether the account has cost us, in jobs that failed or were cancelled and it did not pay for, all it may (SECURITY
 * review round 2, M4 and L5). Unlike the daily counts, this does not renew by itself: it starts again only with credits
 * bought (or given by us), or when the founder resets it (adminActions.ts, `unpaid`). What counts is what ended after
 * that row of the ledger. A purchase that was given back in full starts nothing. An account that never bought any has its
 * waiting and running jobs counted too, so that it cannot line them up and cancel them together; a cancelled one the
 * engine has not yet answered for counts as its estimate.
 */
async function lostTooMuch(env: Env, userId: string): Promise<boolean> {
  const { margin, unpaidBudgetUsd } = limits(env);
  const microPerCredit = Math.round(10_000 / (margin || 1));
  const row = (await env.DB.prepare(
    `WITH grants AS (SELECT id, key, delta, detail_json AS detail FROM credit_ledger
         WHERE user_id = ?1 AND kind = 'grant' AND json_extract(detail_json, '$.refund') IS NULL),
       total AS (SELECT COALESCE(SUM(delta), 0) AS credits FROM grants),
       -- The last purchase that still stands: a payment (all its rows) or what the founder added by hand.
       purchase AS (SELECT MIN(id) AS id, SUM(delta) AS credits FROM grants WHERE (SELECT credits FROM total) > 0
         GROUP BY COALESCE(json_extract(detail, '$.payment'), key) HAVING SUM(delta) > 0 ORDER BY 1 DESC LIMIT 1),
       since AS (SELECT MAX(COALESCE((SELECT id FROM purchase), 0),
         COALESCE((SELECT MAX(id) FROM grants WHERE json_extract(detail, '$.unpaidReset') IS NOT NULL), 0)) AS id)
     SELECT
       (SELECT COALESCE(SUM(MAX(0,
           MAX(MIN(COALESCE((SELECT SUM(cost_microusd) FROM job_events WHERE job_id = j.id), 0), ${MAX_JOB_MICRO_USD}),
               CASE WHEN j.stopping_until > ?3 THEN j.estimate_credits * ?2 ELSE 0 END)
           - (SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE job_id = j.id AND kind = 'charge') * ?2)), 0)
         FROM jobs j WHERE j.user_id = ?1 AND j.status IN ('failed', 'cancelled')
           AND COALESCE(json_extract(j.error_json, '$.code'), '') NOT IN (${OURS_ALONE.map((code) => `'${code}'`).join(", ")})
           -- It ended, and gave back its hold, after that row.
           AND COALESCE((SELECT MAX(id) FROM credit_ledger WHERE job_id = j.id AND kind IN ('release', 'charge')), 0) > (SELECT id FROM since)) AS lost,
       (SELECT COALESCE(SUM(estimate_credits), 0) * ?2 FROM jobs WHERE user_id = ?1 AND status IN ${ACTIVE}) AS waiting,
       (SELECT credits FROM total) AS bought,
       COALESCE((SELECT credits FROM purchase), 0) AS last`,
  )
    .bind(userId, microPerCredit, now())
    .first<{ lost: number; waiting: number; bought: number; last: number }>())!;
  // A credit is a cent: 10,000 millionths of a dollar.
  const budget = unpaidBudgetUsd * 1_000_000 + Math.max(0, Math.min(row.last, row.bought)) * 10_000 * UNPAID_PURCHASE_SHARE;
  return row.lost > 0 && row.lost + (row.bought > 0 ? 0 : row.waiting) >= budget;
}
/** The credits this person has used or set aside in the day since `since` (SQL). `?1` is the user. */
const todaySql = (since: string) => `(${HELD_SQL} +
  (SELECT COALESCE(-SUM(delta), 0) FROM credit_ledger WHERE user_id = ?1 AND kind = 'charge' AND created_at > ${since}))`;

/** Everything that stops a person getting a new job: a video's clips, an edited clip's render, an AI edit or b-roll. */
export async function mayStartJob(env: Env, userId: string, kind: NewJob["kind"] = "clips"): Promise<void> {
  const { dailyCostCapUsd } = limits(env);
  if (env.ADMISSION_PAUSED === "1") throw paused();
  if (!secretIsGood(env.MODAL_START_TOKEN) || !secretIsGood(env.ENGINE_EVENTS_SECRET)) {
    console.error("MODAL_START_TOKEN or ENGINE_EVENTS_SECRET is missing or shorter than 32 characters");
    throw new Problem(503, "service_down", "Clipkit cannot make clips right now.", "Try again later.");
  }
  const usd = await spentToday(env);
  if (usd >= dailyCostCapUsd) {
    console.warn("the daily cost cap is reached", JSON.stringify({ usd }));
    throw paused();
  }
  const ai = EDIT_KINDS.includes(kind);
  const unpaid = await env.DB.prepare(UNPAID_SQL).bind(userId, now() - 24 * 60 * 60, ai ? 1 : 0).first<{ n: number }>();
  if (unpaid!.n >= (ai ? UNPAID_AI_EDITS_A_DAY : UNPAID_A_DAY)) {
    const what = ai ? "Several AI edits or scripts today were cancelled or could not be made." : "Several of your videos today were cancelled or could not be made.";
    throw new Problem(429, "busy", what, "Try again tomorrow.");
  }
  if (await userAtCap(env, userId)) throw new Problem(429, "busy", "You have used today's limit of video work.", "Try again tomorrow.");
  if (await lostTooMuch(env, userId)) {
    throw new Problem(402, "unpaid_limit", "Too many of your jobs were cancelled or could not be made.", "Buy credits, or write to us, to go on.");
  }
  await collectOwed(env, userId);
  const owed = await owedCredits(env, userId);
  if (owed > 0) {
    throw new Problem(402, "payment_reversed", "A payment of yours was refunded or disputed after its credits were used.", `${owed} credits are still owed. Write to us if this is a mistake.`, { owed });
  }
}

export interface NewJob {
  id: string;
  kind: "clips" | "edit_full" | "edit" | "ai_edit" | "broll" | "hooks" | "faceless" | "faceless_script";
  /**
   * An edit's render says which edit and rev it is of in `source.edit` (edits.ts), an AI edit in `source.ai` (aiedit.ts),
   * b-roll in `source.broll`, hooks in `source.hooks`, a faceless video and its script in `source.faceless` (faceless.ts).
   */
  source: object;
  options: object;
  credits: number;
  runSeconds: number;
  /** The upload the engine makes for the job, of the files it joins: its row, which is there only if the job is. */
  joined?: { key: string; name: string; size: number };
}

/**
 * Puts a job in line and takes its hold, in one transaction. False when the same rev of the same edit is already being
 * rendered or has been, or when a job of the same kind is already working on an edit: nothing is made or held then.
 */
export async function queueJob(env: Env, userId: string, job: NewJob): Promise<boolean> {
  const { maxQueuedPerUser, dailyCap } = limits(env);
  const { id, credits, runSeconds } = job;
  const source = JSON.stringify(job.source);
  const at = now();
  let made: D1Result;
  try {
    [made] = (await env.DB.batch([
      env.DB.prepare(
        `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, estimate_credits, estimate_seconds, kind)
         SELECT ?2, ?1, ?3, ?4, 'queued', ${LANE_SQL}, ?5, ?5, ?6, ?7, ?10
         WHERE (SELECT COUNT(*) FROM jobs WHERE user_id = ?1 AND status = 'queued') < ?8
           AND (?9 IS NULL OR ${todaySql("?5 - 86400")} + ?6 <= ?9)
           AND NOT EXISTS (${sameRenderSql("?3")})
           AND (?10 NOT IN ${ONE_AT_A_TIME_SQL} OR NOT EXISTS (SELECT 1 FROM jobs WHERE user_id = ?1 AND kind = ?10 AND status IN ${ACTIVE}))`,
      ).bind(userId, id, source, JSON.stringify(job.options), at, credits, runSeconds, maxQueuedPerUser, dailyCap, job.kind),
      env.DB.prepare(
        `INSERT INTO credit_ledger (user_id, delta, kind, job_id, key, created_at)
         SELECT ?1, -?3, 'hold', ?2, 'job:' || ?2 || ':hold', ?4 WHERE EXISTS (SELECT 1 FROM jobs WHERE id = ?2)`,
      ).bind(userId, id, credits, at),
      // Kept and removed as any upload is; and with the job, if no video comes of that (lifecycle.ts).
      ...(job.joined
        ? [
            env.DB.prepare(
              `INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at)
               SELECT ?2, ?1, ?3, '', ?4, ?5, 'video/mp4', ?5, 'complete', ?6 WHERE EXISTS (SELECT 1 FROM jobs WHERE id = ?2)`,
            ).bind(userId, id, job.joined.key, job.joined.name, job.joined.size, at),
          ]
        : []),
    ])) as [D1Result];
  } catch (error) {
    if (!String(error).includes("insufficient_credits")) throw error;
    throw outOfCredits((await balances(env, userId)).free, credits);
  }
  if (made.meta.changes) return true;
  if (await sameRender(env, userId, job.source)) return false;
  if (ONE_AT_A_TIME.includes(job.kind) && (await env.DB.prepare(`SELECT 1 FROM jobs WHERE user_id = ?1 AND kind = ?2 AND status IN ${ACTIVE}`).bind(userId, job.kind).first())) return false;
  const queued = await env.DB.prepare("SELECT COUNT(*) AS n FROM jobs WHERE user_id = ?1 AND status = 'queued'").bind(userId).first<{ n: number }>();
  if (queued!.n >= maxQueuedPerUser) throw new Problem(429, "busy", "You have several videos waiting already.", "Wait for one to finish, or cancel one.");
  throw new Problem(402, "daily_cap", "The daily limit of credits is used up.", "Try again tomorrow.");
}

/**
 * A render of the same edit at the same rev, which is wanted no second time. `?1` is the user; `source` is the parameter
 * that holds the new job's source.
 */
const sameRenderSql = (source: string) => `SELECT id FROM jobs WHERE user_id = ?1 AND kind = 'edit' AND status IN ('queued', 'starting', 'running', 'done')
  AND purged_at IS NULL AND json_extract(source_json, '$.edit.id') = json_extract(${source}, '$.edit.id')
  AND json_extract(source_json, '$.edit.rev') = json_extract(${source}, '$.edit.rev')`;

export async function sameRender(env: Env, userId: string, source: object): Promise<string | null> {
  const row = await env.DB.prepare(sameRenderSql("?2")).bind(userId, JSON.stringify(source)).first<{ id: string }>();
  return row?.id ?? null;
}

/**
 * `POST /api/jobs {source,options}` → `{jobId}`. The hold, which is the estimate, is taken at once, in the same
 * transaction as the job, and is also the longest video the engine will take on (`maxSeconds`). A balance too small for
 * it is refused here, before anything is started.
 */
export async function createJob(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request, ctx } = context;
  await mayStartJob(env, user.id);

  const asked = await readRequest(env, user.id, request);
  const { credits, runSeconds } = asked.quote;
  // Cancelling gives the hold back, so the holds do not limit how often a job can be made.
  await limit(env.DB, `jobs:hour:${user.id}`, 20, 60 * 60);
  await limit(env.DB, `jobs:day:${user.id}`, 50, 24 * 60 * 60);
  const broll = asked.source.auto?.broll === true;
  if (broll) await findLimit(env, user.id);
  const id = randomHex(16);
  // Kept with the job: a template changed later does not change videos already made.
  const template = env.EDITOR_ENABLED === "true" ? await defaultTemplate(env, user.id) : null;
  // Several files are joined by the engine into an upload of its own, which the editor's exports then read.
  const joined = asked.source.takes ? `u/${user.id}/uploads/${id}/joined.mp4` : null;
  const source = { ...asked.source, ...(joined && { key: joined }), ...(template && { template }) };
  // (Its size is a guess from above: 16 Mbit/s, and no more than what went into it.)
  const made = joined ? { key: joined, name: asked.source.title, size: Math.min(asked.bytes, Math.ceil(asked.source.seconds! * 2_000_000)) } : undefined;
  // There before the job is, so that no engine can be started without it.
  const gallery = broll ? await putGallery(env, `u/${user.id}/j/${id}/`) : null;
  try {
    await queueJob(env, user.id, { id, kind: asked.kind, source, options: asked.options, credits, runSeconds, joined: made });
  } catch (error) {
    if (gallery) await env.FILES.delete(gallery);
    throw error;
  }
  ctx.waitUntil(admit(env));
  return json({ jobId: id });
}

interface JobRow {
  rowid: number;
  id: string;
  user_id: string;
  kind: string;
  source_json: string;
  status: "queued" | "starting" | "running" | "done" | "failed" | "cancelled";
  lane: number;
  created_at: number;
  admitted_at: number | null;
  started_at: number | null;
  estimate_seconds: number;
  error_json: string | null;
}

const JOB_COLUMNS = "rowid, id, user_id, kind, source_json, status, lane, created_at, admitted_at, started_at, estimate_seconds, error_json";

async function own(env: Env, userId: string, id: string): Promise<JobRow> {
  const job = await env.DB.prepare(`SELECT ${JOB_COLUMNS} FROM jobs WHERE id = ?1 AND user_id = ?2`).bind(id, userId).first<JobRow>();
  if (!job) throw notFound();
  return job;
}

/** What the website is told about a job, without its steps and clips. */
async function summary(env: Env, job: JobRow) {
  let queuePosition: number | null = null;
  let etaSeconds: number | null = null;
  if (job.status === "queued") {
    const row = await env.DB.prepare(
      `SELECT COUNT(*) AS n FROM jobs WHERE status = 'queued'
       AND (lane < ?1 OR (lane = ?1 AND (created_at < ?2 OR (created_at = ?2 AND rowid < ?3))))`,
    )
      .bind(job.lane, job.created_at, job.rowid)
      .first<{ n: number }>();
    queuePosition = row!.n + 1;
    etaSeconds = (await waitSeconds(env, job.user_id, row!.n)) + (await likelySeconds(env, job.kind, job.estimate_seconds));
  } else if (job.status === "starting" || job.status === "running") {
    etaSeconds = await secondsLeft(env, job, KIND_STEPS[job.kind] ?? STEPS);
  }
  const source = JSON.parse(job.source_json) as Source;
  return {
    jobId: job.id,
    // An export of a whole recording's edit is that video again, and is told of as one.
    kind: job.kind === "edit_full" || (job.kind === "edit" && source.auto) ? "edit_full" : job.kind.startsWith("faceless") ? job.kind : "clips",
    // For the website, admitted and not yet answered is already running.
    status: job.status === "starting" ? "running" : job.status,
    title: source.title,
    ...(job.kind === "edit" && { exported: true }),
    createdAt: job.created_at,
    queuePosition,
    etaSeconds,
  };
}

function stepStates(job: JobRow, events: { type: string; step: string | null; clip: number | null }[]) {
  const started = new Set<string>();
  const finished = new Set<string>();
  for (const event of events) {
    const step = event.type === "clip_ready" ? "render" : event.step;
    if (!step) continue;
    started.add(step);
    // One clip rendered is not the render step done.
    if (event.type === "step_done" && !(step === "render" && event.clip !== null)) finished.add(step);
  }
  let steps = KIND_STEPS[job.kind] ?? STEPS;
  // B-roll is found between the cutting and the render.
  if (job.kind === "edit_full" && (JSON.parse(job.source_json) as Source).auto?.broll) steps = steps.flatMap((name) => (name === "clean" ? [name, "broll"] : [name]));
  const reached = Math.max(-1, ...steps.map((name, at) => (started.has(name) ? at : -1)));
  return steps.map((name, at) => {
    let state: "waiting" | "running" | "done" | "failed" = "waiting";
    if (job.status === "done" || finished.has(name) || at < reached) state = "done";
    else if (at === reached) state = job.status === "failed" ? "failed" : "running";
    return { name, state };
  });
}

/** `charged`: the credits the job took, by the ledger (not by its clips, which are deleted after 30 days). */
function failure(job: JobRow, charged: number) {
  if (job.status !== "failed") return null;
  const code = job.error_json ? text((JSON.parse(job.error_json) as { code?: unknown }).code) : "";
  // The engine's one code for both of its limits, in words that fit a recording.
  if (code === "too_long" && job.kind === "edit_full") {
    return { code, message: "That recording is too long to edit: it may be 15 minutes, and 10 once cut.", fix: "Record it in shorter parts, and edit each." };
  }
  const words = failureWords(code);
  if (code !== "our_fault" || charged <= 0) return words;
  // Only a job that makes clips delivers them one by one; any other charged one thing it did give.
  return { ...words, fix: job.kind === "clips" ? "You paid only for the clips you got." : "You paid only for what you got." };
}

/** `GET /api/jobs`: the newest 50. */
export async function listJobs(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { results } = await context.env.DB.prepare(`SELECT ${JOB_COLUMNS} FROM jobs WHERE user_id = ?1 AND kind IN ('clips', 'edit_full', 'faceless', 'edit') ORDER BY created_at DESC, rowid DESC LIMIT 50`)
    .bind(user.id)
    .all<JobRow>();
  return json({ jobs: await Promise.all(results.map((job) => summary(context.env, job))) });
}

/** `GET /api/jobs/:id` */
export async function getJob(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env } = context;
  const job = await own(env, user.id, context.params.id!);
  // Its page is open: whoever has it needs no email when the job ends (ready.ts). A tab behind others that cannot tell its
  // person says `away`. Written at most every 10 seconds, and once more after the end.
  if (!context.url.searchParams.has("away")) {
    await env.DB.prepare("UPDATE jobs SET seen_at = ?2 WHERE id = ?1 AND (seen_at IS NULL OR seen_at < ?2 - 10 OR seen_at < finished_at)").bind(job.id, now()).run();
  }
  const { results: events } = await env.DB.prepare("SELECT type, step, clip FROM job_events WHERE job_id = ?1 ORDER BY seq")
    .bind(job.id)
    .all<{ type: string; step: string | null; clip: number | null }>();
  // Every clip here was charged for as it arrived (events.ts), so a job that failed or was cancelled keeps them.
  const { results: clips } = await env.DB.prepare("SELECT n, title, seconds, video_key, thumb_key, recording_seconds, reason, broll FROM clips WHERE job_id = ?1 AND user_id = ?2 ORDER BY n")
    .bind(job.id, user.id)
    .all<{ n: number; title: string; seconds: number; video_key: string; thumb_key: string; recording_seconds: number | null; reason: string | null; broll: number | null }>();
  // "Edit my video" ended where the recording's picture stops: how much of it the video is of, and how much there was.
  const kept = clips[0]?.recording_seconds;
  const { seconds: of, auto } = JSON.parse(job.source_json) as Source;
  return json({
    ...(await summary(env, job)),
    ...(typeof kept === "number" && of !== undefined && kept < of && { cutShort: { kept, of } }),
    // B-roll was asked for and the video made has none: the page says so (it is not charged, events.ts).
    // (An export of that video has its settings too, and is not what was asked for b-roll.)
    ...(job.kind === "edit_full" && auto?.broll && clips[0] && !clips[0].broll && { noBroll: true }),
    // Whether the website offers to edit these clips (not those of a render, which are edits already).
    editable: env.EDITOR_ENABLED === "true" && (job.kind === "clips" || job.kind === "edit_full"),
    steps: stepStates(job, events),
    clips: await Promise.all(
      clips.map(async (clip) => ({
        n: clip.n,
        title: clip.title,
        seconds: clip.seconds,
        previewUrl: await downloadUrl(env, clip.video_key),
        downloadUrl: await downloadUrl(env, clip.video_key, job.kind === "edit_full" || job.kind === "faceless" ? "my-video.mp4" : `clip-${clip.n}.mp4`),
        thumbnailUrl: await downloadUrl(env, clip.thumb_key),
        ...(clip.reason && { reason: clip.reason }),
      })),
    ),
    error: failure(job, job.status === "failed" ? (await env.DB.prepare(`SELECT ${CHARGED_SQL} AS credits`).bind(job.id).first<{ credits: number }>())!.credits : 0),
  });
}

/** `DELETE /api/jobs/:id`: cancel. Asking again is fine. The engine is told with the answer to its next event. */
export async function cancelJob(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, ctx } = context;
  const job = await own(env, user.id, context.params.id!);
  if (job.status === "done" || job.status === "failed") throw new Problem(409, "bad_input", "That video has already finished.");
  if (job.status !== "cancelled") {
    await finishJob(env, job.id, "cancelled");
    ctx.waitUntil(admit(env));
  }
  return json({ ok: true });
}
