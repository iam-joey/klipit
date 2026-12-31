// What a video costs and, the other way round, how long a video an amount pays for.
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

/** What a job is expected to cost, times the margin, and how long it is expected to run. */
export function price(env: Env, minutes: number): { credits: number; runSeconds: number } {
  const usd = (minutes / 60) * USD_AN_HOUR + USD_A_JOB;
  return {
    credits: Math.max(1, Math.ceil(usd * limits(env).margin * 100 - 1e-9)),
    runSeconds: Math.min(600, Math.round(60 + minutes * 2.5)),
  };
}

/**
 * A render of an edited clip: no speech and no AI, one machine for the clip's stretch of the source and, for a link, its
 * download through the proxy. `seconds` is how long the finished video is.
 */
export function renderPrice(env: Env, seconds: number): { credits: number; runSeconds: number } {
  const usd = 0.02 + (seconds / 60) * 0.02;
  return { credits: Math.max(1, Math.ceil(usd * limits(env).margin * 100 - 1e-9)), runSeconds: Math.min(600, Math.round(60 + seconds)) };
}

/** The longest video these credits pay for, with a tenth to spare. The engine refuses a longer one (`maxSeconds`). */
export function paidSeconds(env: Env, credits: number): number {
  const hours = (credits / (limits(env).margin * 100) - USD_A_JOB) / USD_AN_HOUR;
  return Math.min(MAX_SECONDS, Math.max(60, Math.ceil(hours * 3600 * 1.1)));
}
