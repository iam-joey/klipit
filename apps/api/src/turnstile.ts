import type { Env } from "./env";
import { Problem } from "./http";

/** Asks Cloudflare whether the widget's token is good. Anything unclear is a no. */
export async function checkTurnstile(env: Env, token: string, ip: string): Promise<void> {
  const failed = new Problem(400, "bad_input", "The check that you are a person did not pass.", "Try it again.");
  if (!token || token.length > 2048) throw failed;
  let success = false;
  try {
    const response = await fetch(env.TURNSTILE_VERIFY_URL ?? "https://challenges.cloudflare.com/turnstile/v0/siteverify", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ secret: env.TURNSTILE_SECRET_KEY, response: token, remoteip: ip }),
      signal: AbortSignal.timeout(10_000),
    });
    success = ((await response.json()) as { success?: boolean }).success === true;
  } catch (error) {
    console.error("turnstile", error);
    throw new Problem(503, "service_down", "The check that you are a person could not be done.", "Try again in a moment.");
  }
  if (!success) throw failed;
}
