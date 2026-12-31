import { deleteMe, forgot, getMe, reset, signin, signout, signup, verify } from "./accounts";
import { metrics } from "./admin";
import { admit } from "./admission";
import { getCredits } from "./credits";
import { localOnlySettings, type AdmitMessage, type Env } from "./env";
import { jobEvent } from "./events";
import { json, notFound, Problem, Router } from "./http";
import { cancelJob, createJob, estimate, getJob, listJobs } from "./jobs";
import { maintain } from "./maintenance";
import { adminAction } from "./adminActions";
import { hooksAllowed, isLocal, outbox, setCredits } from "./testhooks";
import { completeUpload, createUpload, deleteUpload, getUpload } from "./uploads";

export const router = new Router()
  .on("GET", "/api/health", async () => json({ ok: true }))
  .on("POST", "/internal/admin/:action", adminAction)
  .on("POST", "/api/auth/signup", signup)
  .on("POST", "/api/auth/verify", verify)
  .on("POST", "/api/auth/signin", signin)
  .on("POST", "/api/auth/signout", signout)
  .on("POST", "/api/auth/forgot", forgot)
  .on("POST", "/api/auth/reset", reset)
  .on("GET", "/api/me", getMe)
  .on("DELETE", "/api/me", deleteMe)
  .on("GET", "/api/credits", getCredits)
  .on("POST", "/api/uploads", createUpload)
  .on("GET", "/api/uploads/:id", getUpload)
  .on("POST", "/api/uploads/:id/complete", completeUpload)
  .on("DELETE", "/api/uploads/:id", deleteUpload)
  .on("POST", "/api/jobs/estimate", estimate)
  .on("POST", "/api/jobs", createJob)
  .on("GET", "/api/jobs", listJobs)
  .on("GET", "/api/jobs/:id", getJob)
  .on("DELETE", "/api/jobs/:id", cancelJob)
  .on("POST", "/internal/jobs/:id/events", jobEvent)
  .on("GET", "/api/admin/metrics", metrics)
  .on("GET", "/__test/outbox", outbox)
  .on("POST", "/__test/credits", setCredits);

/** The website's own origin, when it is not the API's. */
function appOrigin(env: Env): string {
  return new URL(env.APP_URL).origin;
}

function withCors(response: Response, request: Request, env: Env, url: URL): Response {
  const origin = request.headers.get("origin");
  if (!origin || origin === url.origin || origin !== appOrigin(env)) return response;
  const out = new Response(response.body, response);
  out.headers.set("access-control-allow-origin", origin);
  out.headers.set("access-control-allow-credentials", "true");
  out.headers.append("vary", "origin");
  return out;
}

/**
 * A change asked by the browser must come from our own pages: the cookie is SameSite=Lax, and this is the second lock.
 * A body must be JSON, which another site's plain form cannot send. /internal is signed instead.
 */
function sameSite(request: Request, env: Env, url: URL): void {
  if (!url.pathname.startsWith("/api/") || request.method === "GET" || request.method === "HEAD") return;
  const origin = request.headers.get("origin");
  const ours = origin ? origin === url.origin || origin === appOrigin(env) : request.headers.get("sec-fetch-site") === "same-origin";
  if (!ours) throw new Problem(403, "bad_input", "Another site may not ask this.");
  const body = request.body && request.headers.get("content-length") !== "0";
  if (body && !request.headers.get("content-type")?.toLowerCase().startsWith("application/json")) throw new Problem(415, "bad_input", "Send JSON.");
}

export async function handle(request: Request, bindings: Env, ctx: ExecutionContext): Promise<Response> {
  const url = new URL(request.url);
  // The test hooks exist only for requests to this machine.
  const env = hooksAllowed(bindings, url) ? bindings : { ...bindings, TEST_HOOKS: undefined };
  try {
    const unsafe = isLocal(url) ? [] : localOnlySettings(env);
    if (unsafe.length) {
      console.error("refusing to serve:", unsafe.join("; "));
      throw new Problem(503, "service_down", "Clipkit is not set up properly.", "Try again later.");
    }
    if (request.method === "OPTIONS") {
      const preflight = new Response(null, {
        status: 204,
        headers: {
          "access-control-allow-methods": "GET, POST, DELETE",
          "access-control-allow-headers": "content-type",
          "access-control-max-age": "86400",
        },
      });
      return withCors(preflight, request, env, url);
    }
    sameSite(request, env, url);
    const found = router.match(request.method, url.pathname);
    if (!found) throw notFound();
    return withCors(await found.handler({ request, env, ctx, url, params: found.params }), request, env, url);
  } catch (error) {
    if (error instanceof Problem) return withCors(error.response(), request, env, url);
    console.error("unexpected", request.method, url.pathname, (error as Error).stack ?? error);
    return withCors(new Problem(500, "unexpected", "Something went wrong on our side.", "Try again.").response(), request, env, url);
  }
}

export default {
  fetch: handle,
  // Retries of start_job; see admission.ts.
  async queue(batch, env) {
    await admit(env);
    batch.ackAll();
  },
  async scheduled(_controller, env) {
    await maintain(env);
  },
} satisfies ExportedHandler<Env, AdmitMessage>;
