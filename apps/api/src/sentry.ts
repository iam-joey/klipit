// Errors of the Worker, sent to Sentry: nothing without `SENTRY_DSN`. No SDK, so that only what is written here leaves:
// no address, header, cookie, body or query, and the message with personal data taken out (docs/integrations/monitoring.md).
import type { Env } from "./env";
import { errorInfo } from "./scrub";

export interface About {
  where: "request" | "cron" | "queue";
  requestId?: string;
  /** The route's pattern (`/api/jobs/:id`), never the address asked for. */
  route?: string;
  method?: string;
}

/** The same error is sent once in this long by one isolate: a fault every minute must not use up the month's 5,000. */
const AGAIN_AFTER_MS = 10 * 60 * 1000;
const sent = new Map<string, number>();
export const forgetSent = () => sent.clear();

function endpoint(dsn: string): { url: string; key: string } | null {
  if (!URL.canParse(dsn)) return null;
  const { protocol, host, username, pathname } = new URL(dsn);
  const path = pathname.split("/");
  const project = path.pop();
  return username && project ? { url: `${protocol}//${host}${path.join("/")}/api/${project}/envelope/`, key: username } : null;
}

/** Never throws: reporting an error must not make another. */
export async function report(env: Env, error: unknown, about: About): Promise<void> {
  if (!env.SENTRY_DSN) return;
  try {
    const to = endpoint(env.SENTRY_DSN);
    if (!to) return console.error("SENTRY_DSN is not a Sentry address");
    const { type, message, frames } = errorInfo(error, env);
    const seen = `${type}:${message}:${frames[0]?.lineno}`;
    const at = Date.now();
    if (at - (sent.get(seen) ?? -AGAIN_AFTER_MS) < AGAIN_AFTER_MS) return;
    if (sent.size >= 100) sent.clear();
    sent.set(seen, at);

    const eventId = crypto.randomUUID().replaceAll("-", "");
    const event = JSON.stringify({
      event_id: eventId,
      timestamp: at / 1000,
      platform: "javascript",
      level: "error",
      environment: URL.canParse(env.APP_URL) ? new URL(env.APP_URL).hostname : "unknown",
      transaction: about.route ? `${about.method} ${about.route}` : about.where,
      tags: { where: about.where, request_id: about.requestId, route: about.route, method: about.method },
      // Sentry wants the frame that threw last.
      exception: { values: [{ type, value: message, stacktrace: { frames: frames.map((frame) => ({ ...frame, in_app: true })).reverse() } }] },
    });
    const header = JSON.stringify({ event_id: eventId, sent_at: new Date(at).toISOString() });
    const item = JSON.stringify({ type: "event", content_type: "application/json", length: new TextEncoder().encode(event).byteLength });
    const response = await fetch(to.url, {
      method: "POST",
      headers: {
        "content-type": "application/x-sentry-envelope",
        "x-sentry-auth": `Sentry sentry_version=7, sentry_client=clipkit-api/1, sentry_key=${to.key}`,
      },
      body: `${header}\n${item}\n${event}\n`,
      signal: AbortSignal.timeout(3000),
    });
    await response.body?.cancel();
    if (!response.ok) console.warn("Sentry answered", response.status);
  } catch (failure) {
    console.warn("Sentry could not be reached", (failure as Error).name);
  }
}
