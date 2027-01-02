// What a video costs and, the other way round, how long a video an amount pays for.
import shared from "../../../crates/engine/limits.json";
import { limits, type Env } from "./env";

// What the engine reports, and so what is charged: speech and AI (docs/cloud-ai-and-credits.md) and the machines on Modal
// (deploy/modal/README.md, "Compute cost": taken at its dearest, a source above 1080p, so that a charge stays in its hold).
/** Dollars for an hour of video: speech and AI, then machines. */
const USD_AN_HOUR = 0.45 + 0.05;
/** Dollars for any job: speech and AI, then machines (a short video still renders its clips). */
const USD_A_JOB = 0.02 + 0.02;
export const MAX_SECONDS = 4 * 3600;
/** The most one job is taken to have cost, whatever its events add up to: far above any real one. */
export const MAX_JOB_USD = 20;
export const MAX_JOB_MICRO_USD = MAX_JOB_USD * 1_000_000;

// What a link fetched through the proxy downloads: the sound of the whole video, then each clip's part of the picture, and
// the video's page once for the job and once a clip (docs/integrations/youtube-fetch.md, "In the quote").
/** The small sound stream the engine takes through a proxy: 28 MB an hour, measured. */
const SOUND_BYTES_A_SECOND = 8_000;
/** 1080p H.264 with its sound, 3.6 Mbit/s. Parts of three videos measured 139 to 668 kB/s (60 frames a second). */
const PICTURE_BYTES_A_SECOND = 450_000;
/** A clip's part: the longest usual clip (60 s) and the 10 s fetched either side of it. */
const PART_SECONDS = 80;
/** No more clips than one for every so many seconds are taken to be made of a short video. */
const SECONDS_A_CLIP = 45;
const PAGE_BYTES = 1_500_000;
/** For second tries and the sources above the rate. */
const PROXY_SAFETY = 1.3;
/** The engine bills no job more (`PROXY_GB_PER_JOB`). */
const PROXY_GB_MOST = 4;

/** The GB a link of `seconds` with up to `maxClips` clips is expected to take through the proxy, with room to spare. */
export function proxyGb(seconds: number, maxClips: number): number {
  const clips = Math.min(maxClips, Math.max(1, Math.ceil(seconds / SECONDS_A_CLIP)));
  const bytes = seconds * SOUND_BYTES_A_SECOND + clips * Math.min(seconds, PART_SECONDS) * PICTURE_BYTES_A_SECOND + (1 + clips) * PAGE_BYTES;
  return Math.min(PROXY_GB_MOST, (bytes * PROXY_SAFETY) / 1e9);
}

/**
 * What a job is expected to cost us and the person pays for, in dollars. `linkClips` is the most clips asked for when the
 * video is a link, which alone goes through the proxy; an upload has none.
 */
function expectedUsd(env: Env, seconds: number, linkClips?: number): number {
  return usdFor(env, seconds, linkClips === undefined ? 0 : proxyGb(seconds, linkClips));
}

/** `seconds` of video worked on, and `gb` fetched through the proxy (paid for only where there is one). */
function usdFor(env: Env, seconds: number, gb: number): number {
  const { youtubeProxy, proxyCostToUser, proxyUsdPerGb } = limits(env);
  const proxy = youtubeProxy && proxyCostToUser ? gb * proxyUsdPerGb : 0;
  return (seconds / 3600) * USD_AN_HOUR + USD_A_JOB + proxy;
}

const creditsFor = (env: Env, usd: number) => Math.max(1, Math.ceil(usd * limits(env).margin * 100 - 1e-9));

/** What a job is expected to cost, times the margin, and how long it is expected to run. */
export function price(env: Env, minutes: number, linkClips?: number): { credits: number; runSeconds: number } {
  const usd = expectedUsd(env, minutes * 60, linkClips);
  return { credits: creditsFor(env, usd), runSeconds: Math.min(600, Math.round(60 + minutes * 2.5)) };
}

/** What the engine fetches either side of a clip's stretch (`SECTION_PADDING`). */
const PADDING_SECONDS = 10;

/**
 * A render of an edited clip, priced as a job is: the machines for the longer of what is fetched and what is made, and for
 * a link the proxy. `window` is the stretch of the source from the first kept moment to the last, which the engine fetches
 * in one piece; `seconds` is how long the finished video is.
 */
export function renderPrice(env: Env, window: number, seconds: number, link: boolean): { credits: number; runSeconds: number } {
  const fetched = window + 2 * PADDING_SECONDS;
  const gb = link ? Math.min(PROXY_GB_MOST, ((fetched * PICTURE_BYTES_A_SECOND + PAGE_BYTES) * PROXY_SAFETY) / 1e9) : 0;
  return { credits: creditsFor(env, usdFor(env, Math.max(fetched, seconds), gb)), runSeconds: Math.min(600, Math.round(60 + seconds)) };
}

/** What one change asked of the AI is expected to cost (docs/phase2-editing.md, "AI edit": 0.01 to 0.02, at most 0.17). */
const AI_EDIT_USD = 0.025;

/** The hold of an AI edit; what is charged is what it cost, times the margin. */
export function aiEditPrice(env: Env): { credits: number; runSeconds: number } {
  return { credits: creditsFor(env, AI_EDIT_USD), runSeconds: 60 };
}

// "AI edit my video": the founder's price, by the recording's length alone. It is all charged when the video arrives,
// whatever the video cost us (lifecycle.ts, `chargeStatements`).
const WHOLE_CREDITS_PER_10_MINUTES = 120;
const WHOLE_SECONDS_A_CREDIT = 600 / WHOLE_CREDITS_PER_10_MINUTES;
/** A recording of a few seconds still costs the model's and the machines' starts. */
const WHOLE_LEAST_CREDITS = 10;
/**
 * The longest recording that is taken, which is also the longest stretch of one that an export may need. From the file the
 * engine and the orchestrator read too (`crates/engine/limits.json`).
 */
export const LONGEST_RECORDING_SECONDS: number = shared.mostRecordingSeconds + shared.recordingSpareSeconds;

/** The most files one recording is joined from. */
export const MOST_TAKES: number = shared.mostTakes;

/** The price of an edit of a whole recording, and how long it is expected to run. */
export function wholePrice(seconds: number): { credits: number; runSeconds: number } {
  return { credits: Math.max(WHOLE_LEAST_CREDITS, Math.ceil(seconds / WHOLE_SECONDS_A_CREDIT - 1e-9)), runSeconds: Math.round(120 + seconds) };
}

/** The longest recording these credits pay for, with a tenth to spare, and never more than is edited. */
export function wholePaidSeconds(credits: number): number {
  return Math.min(LONGEST_RECORDING_SECONDS, Math.max(60, Math.ceil(credits * WHOLE_SECONDS_A_CREDIT * 1.1 - 0.01)));
}

/** What finding b-roll for a clip is expected to cost: one request to the model and a few downloads. */
const BROLL_USD = 0.04;

/** The hold of a b-roll job; what is charged is what it cost, times the margin. */
export function brollPrice(env: Env): { credits: number; runSeconds: number } {
  return { credits: creditsFor(env, BROLL_USD), runSeconds: 90 };
}

// "Type an idea, get a faceless video" (docs/phase3-faceless.md, "Price"). By the video's length: the most it may cost us
// (the engine spends no more than `usd`), and what its script may hold, in words and (so that words cannot be run
// together) in characters.
export const FACELESS_LENGTHS = {
  30: { usd: 0.12, lines: 8, words: 85, chars: 600 },
  45: { usd: 0.15, lines: 12, words: 125, chars: 900 },
  60: { usd: 0.17, lines: 15, words: 170, chars: 1200 },
} as const;
export type FacelessSeconds = keyof typeof FACELESS_LENGTHS;
export const FACELESS_SCRIPT_USD = 0.03;

/** The hold of a faceless video: the most the person pays. What is charged is what it cost, times the margin. */
export function facelessPrice(env: Env, seconds: FacelessSeconds): { credits: number; runSeconds: number } {
  return { credits: creditsFor(env, FACELESS_LENGTHS[seconds].usd), runSeconds: 120 + 2 * seconds };
}

/** The same for writing its script. */
export function scriptPrice(env: Env): { credits: number; runSeconds: number } {
  return { credits: creditsFor(env, FACELESS_SCRIPT_USD), runSeconds: 45 };
}

/** What suggesting hooks, titles and thumbnail words is expected to cost: one short request to the model. */
const HOOKS_USD = 0.03;

/** The hold of a hooks job; what is charged is what it cost, times the margin. */
export function hooksPrice(env: Env): { credits: number; runSeconds: number } {
  return { credits: creditsFor(env, HOOKS_USD), runSeconds: 45 };
}

/** The longest video these credits pay for, with a tenth to spare. The engine refuses a longer one (`maxSeconds`). */
export function paidSeconds(env: Env, credits: number, linkClips?: number): number {
  const usd = credits / (limits(env).margin * 100);
  // The price only rises with the length, in steps where there is a proxy: the longest one covered is searched for.
  let [covered, over] = [0, 2 * MAX_SECONDS];
  while (over - covered > 0.001) {
    const middle = (covered + over) / 2;
    if (expectedUsd(env, middle, linkClips) <= usd + 1e-9) covered = middle;
    else over = middle;
  }
  return Math.min(MAX_SECONDS, Math.max(60, Math.ceil(covered * 1.1 - 0.01)));
}
