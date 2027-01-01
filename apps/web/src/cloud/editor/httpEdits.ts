// The edit API itself (docs/design/edit-api.md), over the Cloud website's client: the same session, the same errors. What comes back is held to its shape
// before the editor works on it; the document itself was checked by the server with the same package.

import type { Patch } from "@editdoc/index.ts";
import { CloudError, webAddress, type ApiRequest } from "../../bridge/cloudApi";
import type { AiSuggestion, Edit, EditMedia, EditsApi } from "./edits";

type Body = Record<string, unknown>;
const isBody = (value: unknown): value is Body => typeof value === "object" && value !== null && !Array.isArray(value);
const num = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value);
const id = encodeURIComponent;

const unknownAnswer = () => new CloudError(502, "server_error", "Clipkit answered in a way this page does not know.", "Reload the page and try again.");

/** How often an AI edit is looked for, and for how long (it may wait in line behind other work). */
const AI_EVERY_MS = 2000;
const AI_LOOKS = 150;

/** A suggestion as the server says it. One that changes nothing is the AI saying why, and is shown as such. */
function readSuggestion(body: Body, asked: number, jobId: string | null): AiSuggestion {
  const { patch, summary, rev } = body;
  if (!isBody(patch) || typeof summary !== "string") throw unknownAnswer();
  if (!Object.keys(patch).length) throw new CloudError(422, "ai_unsure", summary || "Nothing was changed.", null);
  return { patch: patch as Patch, summary, rev: num(rev) ? rev : asked, jobId };
}

const stopped = () => new CloudError(499, "stopped", "Stopped.", null);

function readEdit(body: Body): Edit {
  const { id: edit, jobId, clip, rev, doc } = body;
  if (typeof edit !== "string" || typeof jobId !== "string" || !num(clip) || !num(rev) || !isBody(doc) || doc.format !== "clipkit.edit" || doc.version !== 1) throw unknownAnswer();
  return { id: edit, jobId, clip, rev, doc: doc as unknown as Edit["doc"], canUndo: body.canUndo === true, canRedo: body.canRedo === true };
}

function readMedia(body: Body): EditMedia {
  const words = (Array.isArray(body.words) ? body.words : []).filter(isBody).flatMap((word) => (num(word.s) && num(word.e) && typeof word.text === "string" ? [{ s: word.s, e: word.e, text: word.text }] : []));
  const said = isBody(body.voice) ? body.voice : {};
  const voice = Object.fromEntries((["light", "strong"] as const).flatMap((name) => (webAddress(said[name]) ? [[name, String(said[name])]] : [])));
  return { videoUrl: webAddress(body.videoUrl) ? String(body.videoUrl) : null, start: num(body.start) ? body.start : 0, words, ...(Object.keys(voice).length ? { voice } : {}) };
}

/** What the document's check found wrong, as a sentence for the person. */
function explained(error: unknown): unknown {
  if (!(error instanceof CloudError) || error.code !== "bad_edit" || error.fix) return error;
  const first: unknown = Array.isArray(error.extra.errors) ? error.extra.errors[0] : null;
  if (!isBody(first) || typeof first.message !== "string" || !first.message) return error;
  return new CloudError(error.status, error.code, error.message, `${first.message.slice(0, 1).toUpperCase()}${first.message.slice(1)}.`, error.requestId, error.extra);
}

export function createHttpEdits(
  request: ApiRequest,
  wait: (ms: number) => Promise<void> = (ms) => new Promise((done) => setTimeout(done, ms)),
): EditsApi {
  const call = (method: string, path: string, body?: unknown, options?: Parameters<ApiRequest>[3]) =>
    request(method, path, body, options).catch((error) => {
      throw explained(error);
    });
  // The rev each edit was last answered with: what this page shows, and so what "start over" is said about.
  const seen = new Map<string, number>();
  const one = (editId: string) => `/api/edits/${id(editId)}`;
  // With `keepalive`: a job is also stopped by a tab that is being closed.
  const discardAi = async (editId: string, jobId: string) => void (await call("DELETE", `${one(editId)}/ai/${id(jobId)}`, undefined, { keepalive: true }));
  /** Asks the server, and waits for the job that answers. */
  async function aiEdit(editId: string, instruction: string, stop?: AbortSignal): Promise<AiSuggestion> {
    if (stop?.aborted) throw stopped();
    const rev = seen.get(editId)!;
    const started = await call("POST", `${one(editId)}/ai`, { instruction, rev });
    // What needs no model is answered at once.
    if (started.patch !== undefined) return readSuggestion(started, rev, null);
    const { jobId } = started;
    if (typeof jobId !== "string" || !jobId) throw unknownAnswer();
    // Stop is acted on in the very turn it is said (a closing tab has no later one): the job is stopped, so that it costs no more and the next request is
    // not refused.
    const cancel = () => void discardAi(editId, jobId).catch(() => {});
    if (stop?.aborted) cancel();
    else stop?.addEventListener("abort", cancel, { once: true });
    const aborted = new Promise<void>((done) => stop?.addEventListener("abort", () => done(), { once: true }));
    try {
      for (let look = 0; look < AI_LOOKS; look++) {
        if (!stop?.aborted) await Promise.race([wait(AI_EVERY_MS), aborted]);
        if (stop?.aborted) throw stopped();
        const body = await call("GET", `${one(editId)}/ai/${id(jobId)}`);
        if (body.status === "ready") return readSuggestion(body, rev, jobId);
        if (body.status === "working") continue;
        const error = isBody(body.error) ? body.error : {};
        if (body.status !== "failed" || typeof error.message !== "string") throw unknownAnswer();
        throw new CloudError(422, typeof error.code === "string" ? error.code : "job_failed", error.message, typeof error.fix === "string" ? error.fix : null);
      }
      await discardAi(editId, jobId);
      throw new CloudError(504, "took_too_long", "The AI took too long.", "Try again in a few minutes.");
    } finally {
      stop?.removeEventListener("abort", cancel);
    }
  }

  const api: EditsApi = {
    open: (jobId, clip) => edit("POST", "/api/edits", { jobId, clip }),
    get: (editId) => edit("GET", one(editId)),
    patch: (editId, rev, patch, label) => edit("PATCH", one(editId), { rev, patch, label }),
    undo: (editId, rev) => edit("POST", `${one(editId)}/undo`, { rev }),
    redo: (editId, rev) => edit("POST", `${one(editId)}/redo`, { rev }),
    reset: async (editId) => void (await call("DELETE", one(editId), { rev: seen.get(editId) })),
    async render(editId, rev) {
      const body = await call("POST", `${one(editId)}/render`, { rev });
      if (typeof body.jobId !== "string" || !body.jobId) throw unknownAnswer();
      return { jobId: body.jobId, credits: num(body.credits) ? body.credits : 0 };
    },
    media: async (of) => readMedia(await call("GET", `${one(of.id)}/media`)),
  };
  // The editor shows its box only where `aiEdit` is there: each answer says whether the server does it.
  const edit = async (method: string, path: string, body?: unknown) => {
    const raw = await call(method, path, body);
    const answer = readEdit(raw);
    seen.set(answer.id, answer.rev);
    if (raw.ai === true) Object.assign(api, { aiEdit, discardAi });
    else {
      delete api.aiEdit;
      delete api.discardAi;
    }
    return answer;
  };
  return api;
}
