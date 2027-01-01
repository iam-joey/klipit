// Personal data and secrets taken out of text before it is logged or sent to Sentry (logging rule L1): error messages can
// quote what a person typed, a file's name, an address or a signed link. Too much is taken out rather than too little.
import type { Env } from "./env";

/** Settings whose value must never be written anywhere, whatever text it turns up in. */
const SECRETS = [
  "R2_ACCESS_KEY_ID",
  "R2_SECRET_ACCESS_KEY",
  "MODAL_START_TOKEN",
  "ENGINE_EVENTS_SECRET",
  "ENGINE_EVENTS_SECRET_PREVIOUS",
  "SIGNUP_HASH_SECRET",
  "DELETION_NOTE_KEY",
  "DELETION_NOTE_KEY_PREVIOUS",
  "TURNSTILE_SECRET_KEY",
  "RESEND_API_KEY",
  "ADMIN_SECRET",
  "DODO_API_KEY",
  "DODO_WEBHOOK_SECRET",
  "YOUTUBE_CLIENT_SECRET",
  "TIKTOK_CLIENT_SECRET",
  "FACEBOOK_APP_SECRET",
  "POSTING_TOKEN_KEY",
  "FRONT_SECRET",
] as const;

const MOST_IN = 2000;
const MOST_OUT = 500;

// Brackets and apostrophes are part of many a file's name, so only what ends a phrase or a path stops it.
const FILE_NAME = /[^\n:="`/\\{}<>|]*?[^\s:="`/\\{}<>|]\.(?:mp4|mov|webm|mkv|avi|m4v|mp3|m4a|wav|aac|flac|jpe?g|png|gif|heic|srt|vtt|txt|json|pdf|zip)\b/giu;

const PATTERNS: [RegExp, string | ((...found: string[]) => string)][] = [
  // A link keeps only its host: the rest of it can hold a signature, a token, a file's name or a video.
  [/\b([a-z][a-z0-9+.-]*):\/\/(?:[^\s"'`<>/?#@]*@)?([^\s"'`<>/?#]*)[^\s"'`<>]*/gi, (_all, scheme, host) => `${scheme}://${host}`],
  // The bucket's keys: whose it is, and the name of an upload.
  [/\bu\/[^/\s"'`]+\/uploads\/[^"'`\n]*/g, "u/[id]/uploads/[file]"],
  [/\bcache\/yt\/[^\s"'`]*/g, "cache/yt/[video]"],
  [/[^\s"'`<>(),;:=[\]{}@]{1,64}(?:@|%40)[^\s"'`<>(),;:=[\]{}%@]{1,255}\.\p{L}{2,}/gu, "[email]"],
  [/\bBearer\s+[^\s,;"']+/gi, "Bearer [redacted]"],
  [/\b((?:__Host-)?clipkit_session|authorization|set-cookie|cookie|password|passwd|secret|token|api[_-]?key|signature|x-amz-[a-z-]+)(["']?\s*[=:]\s*)(?!\[|Bearer )[^\s,;&"']+/gi, "$1$2[redacted]"],
  // What is quoted is often what was typed. A plain name of one word (a column, a property) is left, as it says where.
  [/(?<![\p{L}\p{N}])(["'`])((?:(?!\1)[^\n])*)\1/gu, (all, quote, inside) => (/^[A-Za-z_$][\w$]{0,30}$/.test(inside!) ? all! : `${quote}…${quote}`)],
  [FILE_NAME, (all) => `${/^\s*/.exec(all!)![0]}[file]`],
  [/(?<![\d.])(?:\d{1,3}\.){3}\d{1,3}(?![\d.])/g, "[ip]"],
  // IPv6: with `::`, or with at least five groups, so that a time of day is not one.
  [/(?<![\w:])(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}(?![\w:])/gi, (all) => (all!.includes("::") || all!.split(":").length >= 5 ? "[ip]" : all!)],
  // Long random strings (session and email tokens, keys). Our ids are 32 characters and stay.
  [/[A-Za-z0-9_-]{40,}/g, (all) => (/\d/.test(all!) ? "[token]" : all!)],
];

export function scrub(value: unknown, env?: Partial<Env>): string {
  let text = String(value);
  // Secrets before anything is cut, so that no half of one is left.
  for (const name of SECRETS) {
    const secret = env?.[name];
    if (secret && secret.length >= 8) text = text.replaceAll(secret, "[redacted]");
  }
  // A word cut in two would no longer look like what it is, so it goes altogether.
  if (text.length > MOST_IN) text = text.slice(0, MOST_IN).replace(/\S*$/, "");
  // A parser's complaint quotes a piece of what it was given, cut off anywhere.
  if (/is not valid JSON|in JSON at position/.test(text)) return "not valid JSON";
  for (const [pattern, put] of PATTERNS) text = text.replace(pattern, put as string);
  return text.slice(0, MOST_OUT);
}

export interface Frame {
  function: string;
  filename: string;
  lineno: number;
  colno: number;
}

/** Where an error was thrown: the names of our own code and line numbers, taken from the stack's `at` lines only. */
function frames(stack: string): Frame[] {
  const found: Frame[] = [];
  for (const line of stack.split("\n")) {
    const at = /^\s+at (?:(.*?) \()?(.*?):(\d+):(\d+)\)?$/.exec(line);
    if (!at) continue;
    const name = /^[\w$.<>#[\] ]{1,100}$/.test(at[1] ?? "") ? at[1]! : "?";
    found.push({ function: name, filename: at[2]!.split("/").at(-1)!.slice(0, 60), lineno: Number(at[3]), colno: Number(at[4]) });
  }
  return found.slice(0, 20);
}

/** The stack without the message at its head, which can hold lines made to look like frames. None when unsure. */
function afterMessage({ stack = "", message }: Error): string {
  const at = stack.indexOf(message);
  return at < 0 ? "" : stack.slice(at + message.length);
}

export function errorInfo(error: unknown, env?: Partial<Env>): { type: string; message: string; frames: Frame[] } {
  const thrown = error instanceof Error ? error : null;
  return {
    type: /^\w{1,60}$/.test(thrown?.name ?? "") ? thrown!.name : "Error",
    message: scrub(thrown ? thrown.message : error, env),
    frames: thrown ? frames(afterMessage(thrown)) : [],
  };
}
