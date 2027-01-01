// What the three platforms have in common: what a connector does, and what can go wrong. None of them ever writes a
// platform's answer into the log or shows it to anyone: only its status and short reason codes.
import type { Env } from "../env";

export const PLATFORMS = ["youtube", "tiktok", "facebook"] as const;
export type PlatformName = (typeof PLATFORMS)[number];

export interface Tokens {
  access: string;
  refresh?: string;
  /** When `access` stops working, in seconds since 1970; 0: never. */
  expires: number;
}

/** An account or Page a login gave us. */
export interface Found {
  externalId: string;
  name: string;
  tokens: Tokens;
}

/** What the person chose for one post, beyond its title and text. */
export interface Options {
  privacy: string;
  /** Use the clip's own cover picture (YouTube, Facebook). */
  cover: boolean;
  /** The second of the video that is the cover (TikTok). */
  coverSecond: number;
  /** Made or changed with AI, and said to be. */
  ai: boolean;
  madeForKids?: boolean;
  comment?: boolean;
  duet?: boolean;
  stitch?: boolean;
  yourBrand?: boolean;
  branded?: boolean;
  hashtags: string[];
  /** Of the clip, noted when the post was made. */
  seconds: number;
  wide: boolean;
}

/** How far a post got. Saved (sealed) before every step that cannot be taken back. */
export interface Progress {
  uploadUrl?: string;
  videoId?: string;
  publishId?: string;
  /** Facebook: the file arrived. */
  uploaded?: boolean;
  /** Everything the platform needs to publish may have reached it. */
  sent?: boolean;
  /** TikTok: how many chunks arrived. */
  chunk?: number;
  /** When the upload began, and when the waiting for the platform began. */
  started?: number;
  waiting?: number;
  username?: string;
}

export interface Video {
  /** The size of the clip's file; throws Rejected when it is no longer there. */
  size(): Promise<number>;
  /** The whole file from `offset`, as a stream. */
  from(offset: number): Promise<ReadableStream>;
  part(offset: number, length: number): Promise<ArrayBuffer>;
  /** The clip's cover picture (JPEG); null when there is none. */
  cover(): Promise<ArrayBuffer | null>;
}

export interface Run {
  env: Env;
  token: string;
  externalId: string;
  title: string;
  text: string;
  options: Options;
  progress: Progress;
  video: Video;
  now: number;
  /** Writes `progress` down; throws when the post was removed meanwhile. */
  save(): Promise<void>;
  /**
   * Called before a new upload is begun: counts it, or throws Later when the day's are used up. What it returns takes
   * the count back, for a start the platform refused before spending anything of its limits.
   */
  begin(): Promise<() => Promise<void>>;
}

export type Step = { done: true; url: string | null; note?: string } | { done: false; wait: number };

export interface Platform {
  /** The platform's name as people write it. */
  label: string;
  enabled(env: Env): boolean;
  authorizeUrl(env: Env, redirect: string, state: string, verifier: string): Promise<string>;
  connect(env: Env, redirect: string, code: string, verifier: string): Promise<Found[]>;
  /** New tokens from the old ones; platforms whose tokens do not end have none. */
  refresh?(env: Env, tokens: Tokens): Promise<Tokens>;
  /** The account's name now; throws Reconnect when the token no longer works. */
  check(env: Env, token: string, externalId: string): Promise<string>;
  revoke?(env: Env, tokens: Tokens): Promise<void>;
  /** Takes the post as far as it can go now. */
  step(run: Run): Promise<Step>;
}

/** The login no longer works: the person has to connect again. */
export class Reconnect extends Error {
  override name = "Reconnect";
}
/** The platform will not publish it; `message` is shown to the person. */
export class Rejected extends Error {
  override name = "Rejected";
}
/** Passing trouble: try again, not sooner than `seconds`. */
export class Later extends Error {
  override name = "Later";
  constructor(
    message: string,
    readonly seconds = 0,
  ) {
    super(message);
  }
}
/** It may or may not be published: only the person can see which. */
export class Unsure extends Error {
  override name = "Unsure";
}

const SHORT = 30_000;
/** A whole clip goes up in one request. */
export const LONG = 10 * 60_000;

/** `fetch` to a platform. A redirect is never followed: it could carry the token elsewhere. */
export async function send(label: string, url: string, init: RequestInit, timeout = SHORT): Promise<Response> {
  try {
    return await fetch(url, { ...init, redirect: "manual", signal: AbortSignal.timeout(timeout) });
  } catch {
    throw new Later(`${label} could not be reached.`);
  }
}

export async function jsonOf(response: Response): Promise<Record<string, any>> {
  try {
    const value: unknown = await response.json();
    return value && typeof value === "object" ? (value as Record<string, any>) : {};
  } catch {
    return {};
  }
}

/** A reason code of a platform, fit to be shown. */
export const code = (value: unknown, otherwise: string | number): string =>
  (typeof value === "string" || typeof value === "number") && /^[\w.-]{1,80}$/.test(String(value)) ? String(value) : String(otherwise);

/** What a refusal by status means. */
export function refused(label: string, status: number, reason: unknown): Error {
  if (status === 401) return new Reconnect(`${label} no longer takes this login.`);
  if (status === 429 || status >= 500) return new Later(`${label} is busy.`);
  return new Rejected(`${label} refused it (${code(reason, status)}).`);
}

/** An address a platform gave us to send the video, and the token, to: only its own, over https. */
export function theirs(label: string, address: unknown, domain: string): string {
  if (typeof address === "string" && URL.canParse(address)) {
    const url = new URL(address);
    if (url.protocol === "https:" && (url.hostname === domain || url.hostname.endsWith(`.${domain}`))) return address;
  }
  throw new Later(`${label} did not say where to send the video.`);
}

export const form = (fields: Record<string, string>): RequestInit => ({
  method: "POST",
  headers: { "content-type": "application/x-www-form-urlencoded" },
  body: new URLSearchParams(fields).toString(),
});

/** The title or caption with the hashtags under it. */
export const withHashtags = (text: string, hashtags: string[]): string => [text, hashtags.map((tag) => `#${tag}`).join(" ")].filter(Boolean).join("\n\n");
