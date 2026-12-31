import type { Env } from "./env";
import { Problem } from "./http";
import { DUMMY_TURNSTILE } from "./testhooks";

/** Asks Cloudflare whether the widget's token is good. Anything unclear is a no. */
export async function checkTurnstile(env: Env, token: string, ip: string): Promise<void> {
  const failed = new Problem(400, "turnstile_failed", "The check that you are a person did not pass.", "Try it again.");
  if (!token || token.length > 2048) throw failed;
  if (env.TEST_HOOKS === "1" && token === DUMMY_TURNSTILE) return;
  let result: { success?: boolean; hostname?: string };
  try {
    const response = await fetch(env.TURNSTILE_VERIFY_URL ?? "https://challenges.cloudflare.com/turnstile/v0/siteverify", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ secret: env.TURNSTILE_SECRET_KEY, response: token, remoteip: ip }),
      signal: AbortSignal.timeout(10_000),
    });
    result = await response.json();
  } catch (error) {
    console.error("turnstile could not be asked", (error as Error).name);
    throw new Problem(503, "service_down", "The check that you are a person could not be done.", "Try again in a moment.");
  }
  // Cloudflare's test secrets (1x, 2x, 3x) always answer with a made-up hostname.
  const testSecret = /^[123]x0{20}/.test(env.TURNSTILE_SECRET_KEY);
  if (result.success !== true || (!testSecret && result.hostname && result.hostname !== new URL(env.APP_URL).hostname)) throw failed;
}
