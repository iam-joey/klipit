import { askAi, discardAi, getAi } from "./aiedit";
import { deleteMe, forgot, getMe, patchMe, reset, signin, signout, signup, verify } from "./accounts";
import { metrics } from "./admin";
import { admit } from "./admission";
import { getCredits } from "./credits";
import { randomHex, sameSecret } from "./crypto";
import { localOnlySettings, type AdmitMessage, type Env } from "./env";
import {
  acceptBroll, addClip, completeClip, discardBroll, findBroll, getBroll, insertBroll, listClips, previewStock, removeClip, searchBroll, uploadClip,
} from "./broll";
import { addLogo, completeLogo, getBrand, removeLogo, setBrand, uploadLogo } from "./brand";
import { askHooks, discardHooks, getFrame, getHooks, listFrames, listHooks } from "./hooks";
import { createEdit, deleteEdit, editMedia, getEdit, patchEdit, redoEdit, renderEdit, undoEdit } from "./edits";
import { jobEvent } from "./events";
import { exportMe } from "./export";
import { askScript, facelessOptions, getScript, makeVideo } from "./faceless";
import { health } from "./health";
import { notFound, Problem, Router } from "./http";
import { cancelJob, createJob, estimate, getJob, listJobs } from "./jobs";
import { maintain } from "./maintenance";
import { createCheckout, dodoWebhook } from "./payments";
import { accountOptions, callback, connect, disconnect, listAccounts } from "./posting/accounts";
import { answerPost, createPost, deletePost, listPosts, retryPost } from "./posting/posts";
import { postDue } from "./posting/worker";
import { unsubscribe } from "./ready";
import { adminAction } from "./adminActions";
import { adminGrant, adminLookup, adminOverview, adminUnpaid } from "./adminWeb";
import { errorInfo } from "./scrub";
import { report, type About } from "./sentry";
import { createTemplate, deleteTemplate, listTemplates, updateTemplate } from "./templates";
import { hooksAllowed, isLocal, outbox, setCredits } from "./testhooks";
import { completeUpload, createUpload, deleteUpload, getUpload } from "./uploads";
import { watch } from "./watch";

export const router = new Router()
  .on("GET", "/api/health", health)
  .on("POST", "/internal/admin/:action", adminAction)
  .on("POST", "/api/auth/signup", signup)
  .on("POST", "/api/auth/verify", verify)
  .on("POST", "/api/auth/signin", signin)
  .on("POST", "/api/auth/signout", signout)
  .on("POST", "/api/auth/forgot", forgot)
  .on("POST", "/api/auth/reset", reset)
  .on("GET", "/api/me", getMe)
  .on("PATCH", "/api/me", patchMe)
  .on("POST", "/api/unsubscribe", unsubscribe)
  .on("DELETE", "/api/me", deleteMe)
  .on("POST", "/api/me/export", exportMe)
  .on("GET", "/api/credits", getCredits)
  .on("POST", "/api/payments/checkout", createCheckout)
  .on("POST", "/internal/payments/dodo", dodoWebhook)
  .on("POST", "/api/uploads", createUpload)
  .on("GET", "/api/uploads/:id", getUpload)
  .on("POST", "/api/uploads/:id/complete", completeUpload)
  .on("DELETE", "/api/uploads/:id", deleteUpload)
  .on("POST", "/api/jobs/estimate", estimate)
  .on("POST", "/api/jobs", createJob)
  .on("GET", "/api/jobs", listJobs)
  .on("GET", "/api/jobs/:id", getJob)
  .on("DELETE", "/api/jobs/:id", cancelJob)
  .on("GET", "/api/faceless", facelessOptions)
  .on("POST", "/api/faceless/scripts", askScript)
  .on("GET", "/api/faceless/scripts/:jobId", getScript)
  .on("POST", "/api/faceless/videos", makeVideo)
  .on("POST", "/api/edits", createEdit)
  .on("GET", "/api/edits/:id", getEdit)
  .on("GET", "/api/edits/:id/media", editMedia)
  .on("PATCH", "/api/edits/:id", patchEdit)
  .on("DELETE", "/api/edits/:id", deleteEdit)
  .on("POST", "/api/edits/:id/undo", undoEdit)
  .on("POST", "/api/edits/:id/redo", redoEdit)
  .on("POST", "/api/edits/:id/render", renderEdit)
  .on("POST", "/api/edits/:id/logo", addLogo)
  .on("POST", "/api/edits/:id/inserts", insertBroll)
  .on("POST", "/api/edits/:id/hooks", askHooks)
  .on("GET", "/api/edits/:id/hooks", listHooks)
  .on("GET", "/api/edits/:id/hooks/:jobId", getHooks)
  .on("DELETE", "/api/edits/:id/hooks/:jobId", discardHooks)
  .on("GET", "/api/edits/:id/thumbs", listFrames)
  .on("GET", "/api/edits/:id/thumbs/:k", getFrame)
  .on("POST", "/api/edits/:id/broll", findBroll)
  .on("GET", "/api/edits/:id/broll/:jobId", getBroll)
  .on("DELETE", "/api/edits/:id/broll/:jobId", discardBroll)
  .on("POST", "/api/edits/:id/broll/:jobId/accept", acceptBroll)
  .on("GET", "/api/broll/search", searchBroll)
  .on("GET", "/api/broll/preview/:source/:id", previewStock)
  .on("GET", "/api/broll/clips", listClips)
  .on("POST", "/api/broll/clips", addClip)
  .on("DELETE", "/api/broll/clips/:asset", removeClip)
  .on("POST", "/api/broll/upload", uploadClip)
  .on("POST", "/api/broll/upload/:asset/complete", completeClip)
  .on("GET", "/api/brand", getBrand)
  .on("PATCH", "/api/brand", setBrand)
  .on("POST", "/api/brand/logo", uploadLogo)
  .on("POST", "/api/brand/logo/complete", completeLogo)
  .on("DELETE", "/api/brand/logo", removeLogo)
  .on("GET", "/api/templates", listTemplates)
  .on("POST", "/api/templates", createTemplate)
  .on("PATCH", "/api/templates/:id", updateTemplate)
  .on("DELETE", "/api/templates/:id", deleteTemplate)
  .on("POST", "/api/edits/:id/ai", askAi)
  .on("GET", "/api/edits/:id/ai/:jobId", getAi)
  .on("DELETE", "/api/edits/:id/ai/:jobId", discardAi)
  .on("GET", "/api/social", listAccounts)
  .on("POST", "/api/social/:platform/connect", connect)
  .on("GET", "/api/social/:platform/callback", callback)
  .on("GET", "/api/social/accounts/:id/options", accountOptions)
  .on("DELETE", "/api/social/accounts/:id", disconnect)
  .on("GET", "/api/posts", listPosts)
  .on("POST", "/api/posts", createPost)
  .on("DELETE", "/api/posts/:id", deletePost)
  .on("POST", "/api/posts/:id/retry", retryPost)
  .on("POST", "/api/posts/:id/answer", answerPost)
  .on("POST", "/internal/jobs/:id/events", jobEvent)
  .on("GET", "/api/admin/metrics", metrics)
  .on("GET", "/api/admin/overview", adminOverview)
  .on("POST", "/api/admin/lookup", adminLookup)
  .on("POST", "/api/admin/grant", adminGrant)
  .on("POST", "/api/admin/unpaid", adminUnpaid)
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
  // So that the website can show which request failed.
  out.headers.set("access-control-expose-headers", "x-request-id");
  out.headers.append("vary", "origin");
  return out;
}

/**
 * The test server's website is only on a private network, and its front there passes `/api` on with a secret. Without it
 * this public address answers nothing under `/api`. (`/internal` stays open: the engine is outside that network, and what
 * it sends is signed.)
 */
async function fromElsewhere(request: Request, env: Env, url: URL): Promise<boolean> {
  if (!env.FRONT_SECRET || !url.pathname.startsWith("/api/")) return false;
  return !(await sameSecret(request.headers.get("x-clipkit-front") ?? "", env.FRONT_SECRET));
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

/** An error nobody expected: a line in the log and a report to Sentry, both without personal data. */
async function unexpected(env: Env, error: unknown, about: About): Promise<void> {
  console.error(JSON.stringify({ msg: "unexpected", ...about, ...errorInfo(error, env) }));
  await report(env, error, about);
}

export async function handle(request: Request, bindings: Env, ctx: ExecutionContext): Promise<Response> {
  const began = Date.now();
  const requestId = randomHex(8);
  const url = new URL(request.url);
  // The test hooks exist only for requests to this machine.
  const env = hooksAllowed(bindings, url) ? bindings : { ...bindings, TEST_HOOKS: undefined };
  const found = router.match(request.method, url.pathname);
  // What the log calls this request: a route we have, never the address as asked.
  const route = found?.route ?? "unmatched";
  let code: string | undefined;

  async function answer(): Promise<Response> {
    const unsafe = isLocal(url) ? [] : localOnlySettings(env);
    if (unsafe.length) {
      console.error("refusing to serve:", unsafe.join("; "));
      throw new Problem(503, "service_down", "Clipkit is not set up properly.", "Try again later.");
    }
    if (await fromElsewhere(request, env, url)) throw notFound();
    if (request.method === "OPTIONS") {
      return new Response(null, {
        status: 204,
        headers: {
          "access-control-allow-methods": "GET, POST, PATCH, DELETE",
          "access-control-allow-headers": "content-type, if-match",
          "access-control-max-age": "86400",
        },
      });
    }
    sameSite(request, env, url);
    if (!found) throw notFound();
    return found.handler({ request, env, ctx, url, params: found.params });
  }

  let response: Response;
  try {
    response = await answer();
  } catch (error) {
    let problem: Problem;
    if (error instanceof Problem) problem = error;
    else {
      ctx.waitUntil(unexpected(env, error, { where: "request", requestId, route, method: request.method }));
      problem = new Problem(500, "unexpected", "Something went wrong on our side.", "Try again.");
    }
    code = problem.code;
    response = problem.response();
  }
  const allowed = withCors(response, request, env, url);
  const out = new Response(allowed.body, allowed);
  out.headers.set("x-request-id", requestId);
  console.log(JSON.stringify({ msg: "request", requestId, method: request.method, route, status: out.status, ms: Date.now() - began, code }));
  return out;
}

/**
 * Cron and queue work: what goes wrong is reported, and still counts as a failed run. The platform writes what is thrown
 * into its log, so it gets the scrubbed words and not the error itself.
 */
async function watched(env: Env, where: "cron" | "queue", work: () => Promise<unknown>): Promise<void> {
  try {
    await work();
  } catch (error) {
    await unexpected(env, error, { where });
    const { type, message } = errorInfo(error, env);
    throw Object.assign(new Error(message), { name: type });
  }
}

export default {
  fetch: handle,
  // Retries of start_job; see admission.ts.
  async queue(batch, env) {
    await watched(env, "queue", () => admit(env));
    batch.ackAll();
  },
  async scheduled(_controller, env) {
    // A clip going up takes minutes: it holds up neither the tidying nor the watchdog.
    const posting = watched(env, "cron", () => postDue(env));
    // The watchdog looks even when the tidying failed: that may be what it has to tell.
    try {
      await watched(env, "cron", () => maintain(env));
    } finally {
      try {
        await watched(env, "cron", () => watch(env));
      } finally {
        await posting;
      }
    }
  },
} satisfies ExportedHandler<Env, AdmitMessage>;
