// "Type an idea, get a faceless video" (docs/phase3-faceless.md). Two jobs of the engine's, each held for, queued and
// capped like any other: `faceless_script` writes a script from the idea, which the person reads and may change, and
// `faceless` makes the video of the script they approved (voice, pictures, captions). What the engine writes as a script
// is looked at here before anyone sees it.
import { admit } from "./admission";
import { audit } from "./audit";
import { randomHex } from "./crypto";
import { type Env } from "./env";
import { failureWords } from "./failures";
import { badInput, json, jsonObject, notFound, Problem, readJson, text, type Context } from "./http";
import { mayStartJob, queueJob } from "./jobs";
import { ACTIVE, GOING } from "./lifecycle";
import { FACELESS_LENGTHS, FACELESS_SCRIPT_USD, facelessPrice, scriptPrice, type FacelessSeconds } from "./pricing";
import { limit } from "./ratelimit";
import { requireUser } from "./session";

const LANGUAGES = ["en", "hi", "hinglish"];
const LEAST_IDEA = 3;
const MOST_IDEA = 300;
const LEAST_LINES = 3;
/** The longest of each part of a line, in characters: what is read on screen, what the voice reads, what is drawn. */
const MOST_TEXT = 200;
const MOST_SAY = 300;
const MOST_PICTURE = 400;
const MOST_TITLE = 100;
const MOST_SCRIPT_BYTES = 64 * 1024;

/**
 * E-mail, web and street addresses and phone numbers: nothing of a video may point at somebody. Only the plain forms, and
 * narrow ones, as a title or a line is often in capitals ("5 Ways To Drive Better"); the engine's filter is what refuses
 * the rest (docs/phase3-faceless.md, "Safety").
 */
const NAME = "(?:(?!(?:The|To|Of|A|An|And|In|On|For)\\s)\\p{Lu}[\\p{L}'.-]*\\s+){1,3}";
const CONTACT = [
  /[\p{L}\p{N}._%+-]+@[\p{L}\p{N}-]+\.\p{L}{2,}/u,
  /(?:https?:\/\/|www\.)\S/iu,
  // In small letters only, so that a missed space after a full stop ("home.In the") is not a web address.
  /[a-z0-9-]{2,}\.(?:com|net|org|in|io|co|me|ly|app|info|xyz)(?![\p{L}\p{N}])/u,
  // A number, a name in capitals and a street word. "St" may be a saint ("St Paul's"), "Drive" a verb ("To Drive Better").
  new RegExp(
    `(?<![\\p{L}\\p{N}])\\p{Nd}{1,5}[A-Za-z]?,?\\s+${NAME}(?:(?:[Ss]treet|[Rr]oad|Rd|[Aa]venue|[Ll]ane|[Bb]oulevard|[Nn]agar|[Mm]arg|[Cc]olony|[Gg]ali)(?![\\p{L}'’])|St(?![\\p{L}'’]|\\s+\\p{Lu})|[Dd]rive(?=\\s*(?:[,.;:!?)]|$)))`,
    "u",
  ),
  /(?<![\p{L}])(?:house|flat|plot)\s+(?:no\.?|number)\s*\p{Nd}/iu,
];
const YEARS = /(?<!\p{Nd})(?:1\d{3}|20\d{2})\s*[-–]\s*(?:1\d{3}|20\d{2})(?!\p{Nd})/gu;

/** Five pairs in a row, as some write a number. */
const PAIRS = /(?:(?<!\p{Nd})\p{Nd}{2}(?!\p{Nd})[\s.-]?){5}/u;
/** A digit's value in any script: the ten of a script follow one another, zero first. */
function digit(value: string): number {
  const point = value.codePointAt(0)!;
  let zero = point;
  while (/\p{Nd}/u.test(String.fromCodePoint(zero - 1))) zero--;
  return (point - zero) % 10;
}
/** Whether the numbers written count up or down, one at a time. */
function counting(run: string): boolean {
  const numbers = (run.match(/\p{Nd}+/gu) ?? []).map((group) => [...group].reduce((sum, one) => sum * 10 + digit(one), 0));
  // Four or more of them: one long number alone counts nothing.
  return numbers.length > 3 && numbers.every((number, at) => at === 0 || Math.abs(number - numbers[at - 1]!) === 1);
}
/**
 * Ten digits or more, written as a number is: after a "+", with a group of three, or in pairs. Spans of years and a
 * count up or down are none of these.
 */
const hasPhone = (value: string) =>
  (value.replace(YEARS, ",").match(/\+?(?:\p{Nd}[\s().-]{0,2}){10,}/gu) ?? []).some((run) => run.startsWith("+") || (!counting(run) && (/\p{Nd}{3}/u.test(run) || PAIRS.test(run))));

export const hasContact = (...values: (string | undefined)[]) =>
  values.some((value) => value !== undefined && (hasPhone(value) || CONTACT.some((form) => form.test(value))));
const noContacts = () => badInput("Leave out addresses, phone numbers and e-mail or web addresses.");

export interface Line {
  text: string;
  /** What the voice reads, in the language's own letters; the engine makes it from `text` where it is not there. */
  say?: string;
  /** What is drawn for this line, in English; the engine makes it where it is not there. */
  picture?: string;
}

export interface Script {
  title: string;
  lines: Line[];
}

/** What a faceless job's `source_json.faceless` says. */
export interface FacelessJob {
  language: string;
  seconds: FacelessSeconds;
  /** The longest video the engine may make, and the most it may spend. */
  maxSeconds: number;
  maxUsd: number;
  /** A script job's: what was typed (gone with the job's files). */
  idea?: string;
  /** A video job's: the script job it was made from. */
  scriptJobId?: string;
}

/** `start_job`'s `faceless`: a script job is told what to write and within what, a video job where its script is. */
export function engineFaceless(job: FacelessJob, prefix: string): object {
  const { language, seconds, idea, scriptJobId } = job;
  const { lines: maxLines, words: maxWords, chars: maxChars } = FACELESS_LENGTHS[seconds];
  return { language, seconds, maxLines, maxWords, maxChars, ...(scriptJobId ? { scriptKey: `${prefix}script.json` } : { idea }) };
}

const scriptKey = (userId: string, jobId: string) => `u/${userId}/j/${jobId}/script.json`;

async function person(context: Context): Promise<string> {
  const user = await requireUser(context);
  // After the sign-in check, so a stranger learns nothing.
  if (context.env.FACELESS_ENABLED !== "true") throw new Problem(503, "not_yet", "Videos from an idea are not open yet.");
  return user.id;
}

/**
 * One line of text with no control characters or broken letters, no longer than `most`; null when it is anything else, too
 * long, or holds nothing that can be seen (joiners and fillers only).
 */
function plain(value: unknown, most: number): string | null {
  if (typeof value !== "string") return null;
  const out = value.replace(/\p{Cs}/gu, "\ufffd").replace(/[\p{Cc}\p{Cf}]+/gu, (found) => (/^[\u200c\u200d]+$/.test(found) ? found : " ")).replace(/\s+/g, " ").trim();
  if (out && !/[\p{L}\p{N}]/u.test(out.replace(/\p{Default_Ignorable_Code_Point}/gu, ""))) return null;
  return [...out].length <= most ? out : null;
}

const words = (value: string) => value.split(/\s+/).filter(Boolean).length;

/** The lines of a script within the limits of its length, or null. Anything else a line carries is dropped. */
function lines(value: unknown, seconds: FacelessSeconds): Line[] | null {
  const most = FACELESS_LENGTHS[seconds];
  if (!Array.isArray(value) || value.length < LEAST_LINES || value.length > most.lines) return null;
  const out: Line[] = [];
  let total = 0;
  let characters = 0;
  for (const given of value as unknown[]) {
    const line = (given ?? {}) as Record<string, unknown>;
    const shown = plain(line.text, MOST_TEXT);
    const say = line.say === undefined ? "" : plain(line.say, MOST_SAY);
    const picture = line.picture === undefined ? "" : plain(line.picture, MOST_PICTURE);
    if (!shown || say === null || picture === null) return null;
    // The voice is held to the same length as what is read: it is what costs.
    total += Math.max(words(shown), words(say));
    characters += Math.max([...shown].length, [...say].length);
    out.push({ text: shown, ...(say && { say }), ...(picture && { picture }) });
  }
  return total <= most.words && characters <= most.chars ? out : null;
}

/** The script a script job wrote, checked; null when there is none that can be used. */
async function readScript(env: Env, userId: string, jobId: string, seconds: FacelessSeconds): Promise<Script | null> {
  const file = await env.FILES.get(scriptKey(userId, jobId));
  if (!file || file.size > MOST_SCRIPT_BYTES) return null;
  const body = jsonObject(new Uint8Array(await file.arrayBuffer()));
  const title = plain(body?.title, MOST_TITLE);
  const checked = lines(body?.lines, seconds);
  if (!title || !checked || hasContact(title, ...checked.flatMap((line) => [line.text, line.say, line.picture]))) return null;
  return { title, lines: checked };
}

/**
 * For the `done` of a job of either kind (events.ts): null fails it, as it delivered nothing that can be used. A script our
 * own check drops is not charged (`draft_dropped`, lifecycle.ts).
 */
export async function keepFaceless(env: Env, job: { id: string; user_id: string; kind: string; source_json: string }): Promise<D1PreparedStatement[] | null> {
  if (job.kind === "faceless_script") {
    const { faceless } = JSON.parse(job.source_json) as { faceless: FacelessJob };
    return (await readScript(env, job.user_id, job.id, faceless.seconds)) ? [] : null;
  }
  if (job.kind === "faceless") return (await env.DB.prepare("SELECT 1 FROM clips WHERE job_id = ?1").bind(job.id).first()) ? [] : null;
  return [];
}

/** `GET /api/faceless`: the lengths offered, what each holds at the most, and the price of a script. */
export async function facelessOptions(context: Context): Promise<Response> {
  await person(context);
  const { env } = context;
  return json({
    languages: LANGUAGES,
    scriptCredits: scriptPrice(env).credits,
    lengths: Object.entries(FACELESS_LENGTHS).map(([seconds, most]) => ({
      seconds: Number(seconds),
      credits: facelessPrice(env, Number(seconds) as FacelessSeconds).credits,
      maxLines: most.lines,
      maxWords: most.words,
      maxChars: most.chars,
    })),
  });
}

/** The job of this kind the person has at work: asked again (a second click, a lost answer), it is the same one. */
const going = (env: Env, userId: string, kind: "faceless" | "faceless_script") =>
  env.DB.prepare(`SELECT id, source_json FROM jobs WHERE user_id = ?1 AND kind = ?2 AND status IN ${ACTIVE}`).bind(userId, kind).first<{ id: string; source_json: string }>();

const busy = (what: string) => new Problem(429, "busy", what, "Wait for it to finish, or cancel it.");

/** `POST /api/faceless/scripts {idea, language?, seconds?}` → `{jobId, credits}` */
export async function askScript(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request, ctx } = context;
  const body = await readJson(request);
  const idea = plain(body.idea, MOST_IDEA);
  if (!idea || [...idea].length < LEAST_IDEA) throw badInput(`Say what the video is about in ${LEAST_IDEA} to ${MOST_IDEA} characters.`);
  if (hasContact(idea)) throw noContacts();
  const { language = "en", seconds = 60 } = body;
  if (typeof language !== "string" || !LANGUAGES.includes(language)) throw badInput("The language is en, hi or hinglish.");
  if (typeof seconds !== "number" || !Object.hasOwn(FACELESS_LENGTHS, seconds)) throw badInput("A video is 30, 45 or 60 seconds.");
  await limit(env.DB, `faceless:ask:${userId}`, 60, 60 * 60);

  const faceless: FacelessJob = { language, seconds: seconds as FacelessSeconds, maxSeconds: seconds, maxUsd: FACELESS_SCRIPT_USD, idea };
  const same = async () => {
    const job = await going(env, userId, "faceless_script");
    if (!job) return null;
    const other = (JSON.parse(job.source_json) as { faceless: FacelessJob }).faceless;
    if (other.idea !== idea || other.language !== language || other.seconds !== seconds) throw busy("Your last script is still being written.");
    return json({ jobId: job.id, credits: 0 });
  };
  const already = await same();
  if (already) return already;

  await mayStartJob(env, userId, "faceless_script");
  const { credits, runSeconds } = scriptPrice(env);
  await limit(env.DB, `script:hour:${userId}`, 15, 60 * 60);
  await limit(env.DB, `script:day:${userId}`, 40, 24 * 60 * 60);
  const id = randomHex(16);
  const source = { type: "faceless", title: "Video script", faceless };
  if (!(await queueJob(env, userId, { id, kind: "faceless_script", source, options: { language, maxClips: 1 }, credits, runSeconds }))) {
    const other = await same();
    if (other) return other;
    throw busy("Your last script has only just been written.");
  }
  await audit(env, "faceless_script", userId);
  ctx.waitUntil(admit(env));
  return json({ jobId: id, credits });
}

/** The caller's script job, with its files still there; 404 for any other. */
async function scriptJob(env: Env, userId: string, id: string) {
  const job = await env.DB.prepare(
    "SELECT status, source_json, error_json FROM jobs WHERE id = ?1 AND user_id = ?2 AND kind = 'faceless_script' AND purged_at IS NULL",
  )
    .bind(id, userId)
    .first<{ status: string; source_json: string; error_json: string | null }>();
  if (!job) throw notFound();
  return { ...job, faceless: (JSON.parse(job.source_json) as { faceless: FacelessJob }).faceless };
}

/** `GET /api/faceless/scripts/:jobId` → `{status: "working" | "ready" | "failed", language, seconds, title?, lines?, error?}` */
export async function getScript(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, params } = context;
  const job = await scriptJob(env, userId, params.jobId!);
  const { language, seconds } = job.faceless;
  const answer = (status: "working" | "ready" | "failed", more: object = {}) => json({ jobId: params.jobId, status, language, seconds, ...more });
  if (GOING.includes(job.status)) return answer("working");
  const script = job.status === "done" ? await readScript(env, userId, params.jobId!, seconds) : null;
  if (script) return answer("ready", script);
  const code = job.status === "cancelled" ? "cancelled" : text((JSON.parse(job.error_json ?? "{}") as { code?: unknown }).code);
  return answer("failed", { error: failureWords(code) });
}

/**
 * `POST /api/faceless/videos {scriptJobId, lines: [{text, picture?}]}` → `{jobId, credits}`. `lines` is the script as the
 * person approved it. A line whose words are the draft's keeps what the voice was to read for it; a changed one does not,
 * so that the voice says nothing the person has not seen.
 */
export async function makeVideo(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request, ctx } = context;
  const body = await readJson(request);
  const scriptJobId = text(body.scriptJobId);
  if (!/^[0-9a-f]{32}$/.test(scriptJobId)) throw badInput("Say which script.");
  await limit(env.DB, `faceless:make:${userId}`, 60, 60 * 60);
  const job = await scriptJob(env, userId, scriptJobId);
  const { language, seconds } = job.faceless;
  const draft = job.status === "done" ? await readScript(env, userId, scriptJobId, seconds) : null;
  if (!draft) throw new Problem(409, "script_not_ready", "That script is not ready.", "Wait for it, or write a new one.");

  const said = new Map(draft.lines.map((line) => [line.text, line.say]));
  const asked = Array.isArray(body.lines)
    ? (body.lines as unknown[]).map((given) => {
        const { text: shown, picture } = (given ?? {}) as Record<string, unknown>;
        const say = said.get(plain(shown, MOST_TEXT) ?? "");
        return { text: shown, picture, ...(say && { say }) };
      })
    : null;
  const approved = lines(asked, seconds);
  const most = FACELESS_LENGTHS[seconds];
  if (!approved) {
    throw badInput(
      `A video of ${seconds} seconds takes ${LEAST_LINES} to ${most.lines} lines, ${most.words} words and ${most.chars} characters in all, and ${MOST_TEXT} characters a line.`,
    );
  }
  if (hasContact(...approved.flatMap((line) => [line.text, line.picture]))) throw noContacts();
  const script = JSON.stringify({ title: draft.title, lines: approved });

  const same = async () => {
    const other = await going(env, userId, "faceless");
    if (!other) return null;
    const { faceless } = JSON.parse(other.source_json) as { faceless: FacelessJob };
    if (faceless.scriptJobId !== scriptJobId || (await (await env.FILES.get(scriptKey(userId, other.id)))?.text()) !== script) {
      throw busy("Your last video is still being made.");
    }
    return json({ jobId: other.id, credits: 0 });
  };
  const already = await same();
  if (already) return already;

  await mayStartJob(env, userId, "faceless");
  const { credits, runSeconds } = facelessPrice(env, seconds);
  await limit(env.DB, `faceless:hour:${userId}`, 6, 60 * 60);
  await limit(env.DB, `faceless:day:${userId}`, 15, 24 * 60 * 60);
  const id = randomHex(16);
  // There before the job is, so that no engine can be started without it.
  await env.FILES.put(scriptKey(userId, id), script);
  // A quarter to spare: the voice's pace is not known until it has spoken.
  const faceless: FacelessJob = { language, seconds, maxSeconds: Math.round(seconds * 1.25), maxUsd: most.usd, scriptJobId };
  let queued = false;
  try {
    const source = { type: "faceless", title: draft.title, faceless };
    queued = await queueJob(env, userId, { id, kind: "faceless", source, options: { language, maxClips: 1 }, credits, runSeconds });
  } finally {
    if (!queued) await env.FILES.delete(scriptKey(userId, id));
  }
  if (!queued) {
    const other = await same();
    if (other) return other;
    throw busy("Your last video has only just been made.");
  }
  await audit(env, "faceless_video", userId);
  ctx.waitUntil(admit(env));
  return json({ jobId: id, credits });
}
