// The edit API itself (docs/design/edit-api.md), over the Cloud website's client: the same session, the same errors. What comes back is held to its shape
// before the editor works on it; the document itself was checked by the server with the same package.

import type { Patch } from "@editdoc/index.ts";
import { CloudError, webAddress, type ApiRequest } from "../../bridge/cloudApi";
import type { AiSuggestion, BrollApi, BrollClip, BrollFootage, BrollResult, BrollSuggestion, Edit, EditMedia, EditsApi, HooksApi, HooksOptions } from "./edits";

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
  const files = Object.fromEntries(Object.entries(isBody(body.files) ? body.files : {}).flatMap(([asset, url]) => (webAddress(url) ? [[asset, String(url)]] : [])));
  const credits = Object.fromEntries(
    Object.entries(isBody(body.credits) ? body.credits : {}).flatMap(([asset, credit]) =>
      isBody(credit) ? [[asset, { source: string(credit.source), author: string(credit.author), page: httpsPage(credit.page) }]] : [],
    ),
  );
  return { id: edit, jobId, clip, rev, doc: doc as unknown as Edit["doc"], canUndo: body.canUndo === true, canRedo: body.canRedo === true, ...(Object.keys(files).length > 0 && { files }), ...(Object.keys(credits).length > 0 && { credits }), ...(body.motion === true && { motion: true }) };
}

const string = (value: unknown) => (typeof value === "string" ? value : "");
const list = (value: unknown): Body[] => (Array.isArray(value) ? value.filter(isBody) : []);

/** A page is a link only when it is https. */
const httpsPage = (value: unknown) => (string(value).startsWith("https://") ? string(value) : "");

/** Footage as the server says it; null for one with no link to look at. */
function readFootage(body: Body): BrollFootage | null {
  if (!webAddress(body.previewUrl)) return null;
  return { source: string(body.source), author: string(body.author), page: httpsPage(body.page), previewUrl: String(body.previewUrl) };
}

function readClip(body: Body): BrollClip {
  const footage = readFootage(body);
  if (!footage || typeof body.asset !== "string" || !num(body.duration)) throw unknownAnswer();
  return { ...footage, asset: body.asset, duration: body.duration };
}

function readMedia(body: Body): EditMedia {
  const words = (Array.isArray(body.words) ? body.words : []).filter(isBody).flatMap((word) => (num(word.s) && num(word.e) && typeof word.text === "string" ? [{ s: word.s, e: word.e, text: word.text }] : []));
  const said = isBody(body.voice) ? body.voice : {};
  const voice = Object.fromEntries((["light", "strong"] as const).flatMap((name) => (webAddress(said[name]) ? [[name, String(said[name])]] : [])));
  return { videoUrl: webAddress(body.videoUrl) ? String(body.videoUrl) : null, start: num(body.start) ? body.start : 0, words, ...(Object.keys(voice).length ? { voice } : {}) };
}

/** What was suggested, held to its shape. */
function readHooks(body: Body): HooksOptions {
  const texts = (value: unknown) => (Array.isArray(value) ? value.filter((one): one is string => typeof one === "string" && !!one) : []);
  return {
    openings: list(body.openings).flatMap((one) => (typeof one.words === "string" && one.words && num(one.at) ? [{ words: one.words, line: string(one.line), at: one.at }] : [])),
    titles: texts(body.titles),
    thumbnails: texts(body.thumbnails),
  };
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
  send: typeof fetch = (...sent) => fetch(...sent),
  /** Where the API is, for the pictures that are read as bytes. */
  base = "",
): EditsApi {
  const call = (method: string, path: string, body?: unknown, options?: Parameters<ApiRequest>[3]) =>
    request(method, path, body, options).catch((error) => {
      throw explained(error);
    });
  // The rev each edit was last answered with: what this page shows, and so what "start over" is said about.
  const seen = new Map<string, number>();
  // Said when an edit is opened, and not with each change to it.
  const recipes = new Map<string, Edit["recipe"]>();
  const one = (editId: string) => `/api/edits/${id(editId)}`;
  // With `keepalive`: a job is also stopped by a tab that is being closed.
  const discardJob = async (kind: "ai" | "broll" | "hooks", editId: string, jobId: string) => void (await call("DELETE", `${one(editId)}/${kind}/${id(jobId)}`, undefined, { keepalive: true }));
  const discardAi = (editId: string, jobId: string) => discardJob("ai", editId, jobId);

  /** Waits for the job that answers, and reads its answer. */
  async function awaited<T>(kind: "ai" | "broll" | "hooks", editId: string, jobId: string, stop: AbortSignal | undefined, read: (body: Body) => T): Promise<T> {
    // Stop is acted on in the very turn it is said (a closing tab has no later one): the job is stopped, so that it costs no more and the next request is
    // not refused.
    const cancel = () => void discardJob(kind, editId, jobId).catch(() => {});
    if (stop?.aborted) cancel();
    else stop?.addEventListener("abort", cancel, { once: true });
    const aborted = new Promise<void>((done) => stop?.addEventListener("abort", () => done(), { once: true }));
    try {
      for (let look = 0; look < AI_LOOKS; look++) {
        if (!stop?.aborted) await Promise.race([wait(AI_EVERY_MS), aborted]);
        if (stop?.aborted) throw stopped();
        const body = await call("GET", `${one(editId)}/${kind}/${id(jobId)}`);
        if (body.status === "ready") return read(body);
        if (body.status === "working") continue;
        const error = isBody(body.error) ? body.error : {};
        if (body.status !== "failed" || typeof error.message !== "string") throw unknownAnswer();
        throw new CloudError(422, typeof error.code === "string" ? error.code : "job_failed", error.message, typeof error.fix === "string" ? error.fix : null);
      }
      await discardJob(kind, editId, jobId);
      throw new CloudError(504, "took_too_long", "This took too long.", "Try again in a few minutes.");
    } finally {
      stop?.removeEventListener("abort", cancel);
    }
  }

  /** Asks the server, and waits for the job that answers. */
  async function aiEdit(editId: string, instruction: string, stop?: AbortSignal): Promise<AiSuggestion> {
    if (stop?.aborted) throw stopped();
    const rev = seen.get(editId)!;
    const started = await call("POST", `${one(editId)}/ai`, { instruction, rev });
    // What needs no model is answered at once.
    if (started.patch !== undefined) return readSuggestion(started, rev, null);
    const { jobId } = started;
    if (typeof jobId !== "string" || !jobId) throw unknownAnswer();
    return awaited("ai", editId, jobId, stop, (body) => readSuggestion(body, rev, jobId));
  }

  const broll: BrollApi = {
    search: async (query) =>
      list((await call("GET", `/api/broll/search?q=${id(query)}`)).results).flatMap((body): BrollResult[] => {
        const footage = readFootage(body);
        return footage && num(body.id) && num(body.duration)
          ? [{ ...footage, id: body.id, words: string(body.words), duration: body.duration, ...(typeof body.hash === "string" && { hash: body.hash }) }]
          : [];
      }),
    clips: async () => list((await call("GET", "/api/broll/clips")).clips).map(readClip),
    add: async (result, query) => readClip(await call("POST", "/api/broll/clips", result.hash ? { hash: result.hash } : { source: result.source, id: result.id, q: query })),
    async upload(file) {
      const link = await call("POST", "/api/broll/upload", { type: file.type, size: file.size });
      if (!webAddress(link.url) || typeof link.asset !== "string") throw unknownAnswer();
      let sent: Response;
      try {
        sent = await send(String(link.url), { method: "PUT", headers: link.headers as Record<string, string>, body: file, credentials: "omit" });
      } catch {
        throw new CloudError(0, "offline", "The video did not arrive.", "Check your connection and try again.");
      }
      if (!sent.ok) throw new CloudError(sent.status, "upload_incomplete", "The video did not arrive.", "Try again.");
      return readClip(await call("POST", `/api/broll/upload/${id(link.asset)}/complete`, {}));
    },
    insert: (editId, rev, where) => edit("POST", `${one(editId)}/inserts`, { rev, ...where }),
    async find(editId, stop) {
      if (stop?.aborted) throw stopped();
      const started = await call("POST", `${one(editId)}/broll`, { rev: seen.get(editId) });
      const { jobId, rev } = started;
      if (typeof jobId !== "string" || !jobId || !num(rev)) throw unknownAnswer();
      return awaited("broll", editId, jobId, stop, (body): BrollSuggestion => ({
        jobId,
        rev,
        summary: string(body.summary),
        clips: list(body.clips).flatMap((clip) => {
          const footage = readFootage(clip);
          return footage && typeof clip.asset === "string" ? [{ ...footage, asset: clip.asset }] : [];
        }),
      }));
    },
    accept: (editId, jobId, rev) => edit("POST", `${one(editId)}/broll/${id(jobId)}/accept`, { rev }),
    discard: (editId, jobId) => discardJob("broll", editId, jobId),
  };

  const hooks: HooksApi = {
    get: async (editId) => readHooks(await call("GET", `${one(editId)}/hooks`)),
    async find(editId, stop) {
      if (stop?.aborted) throw stopped();
      const { jobId } = await call("POST", `${one(editId)}/hooks`, { rev: seen.get(editId) });
      if (typeof jobId !== "string" || !jobId) throw unknownAnswer();
      return awaited("hooks", editId, jobId, stop, readHooks);
    },
    frames: async (editId) =>
      list((await call("GET", `${one(editId)}/thumbs`)).frames).map(({ face }) => ({ face: isBody(face) && num(face.across) && num(face.top) ? { across: face.across, top: face.top } : null })),
    // Read as bytes with the session, and not shown by its address: a picture from another origin could not be drawn on and saved.
    async picture(editId, k) {
      const answer = await send(`${base}${one(editId)}/thumbs/${k}`, { credentials: "include" }).catch(() => null);
      if (!answer?.ok) throw new CloudError(answer?.status ?? 0, "no_picture", "The picture could not be had.", "Reload the page and try again.");
      return answer.blob();
    },
  };

  const api: EditsApi = {
    open: (jobId, clip) => edit("POST", "/api/edits", { jobId, clip }),
    get: (editId) => edit("GET", one(editId)),
    patch: (editId, rev, patch, label) => edit("PATCH", one(editId), { rev, patch, label }),
    undo: (editId, rev) => edit("POST", `${one(editId)}/undo`, { rev }),
    redo: (editId, rev) => edit("POST", `${one(editId)}/redo`, { rev }),
    addLogo: (editId, rev, place) => edit("POST", `${one(editId)}/logo`, { rev, place }),
    reset: async (editId) => void (await call("DELETE", one(editId), { rev: seen.get(editId) })),
    async render(editId, rev) {
      const body = await call("POST", `${one(editId)}/render`, { rev });
      if (typeof body.jobId !== "string" || !body.jobId) throw unknownAnswer();
      return { jobId: body.jobId, credits: num(body.credits) ? body.credits : 0 };
    },
    media: async (of) => readMedia(await call("GET", `${one(of.id)}/media`)),
  };
  // The editor shows a box only where `aiEdit`, `broll` or `hooks` is there: each answer says whether the server does it.
  async function edit(method: string, path: string, body?: unknown): Promise<Edit> {
    const raw = await call(method, path, body);
    const answer = readEdit(raw);
    seen.set(answer.id, answer.rev);
    if (isBody(raw.recipe)) recipes.set(answer.id, raw.recipe as unknown as Edit["recipe"]);
    const recipe = recipes.get(answer.id);
    if (raw.ai === true) Object.assign(api, { aiEdit, discardAi });
    else {
      delete api.aiEdit;
      delete api.discardAi;
    }
    if (raw.broll === true) api.broll = broll;
    else delete api.broll;
    if (raw.hooks === true) api.hooks = hooks;
    else delete api.hooks;
    return recipe ? { ...answer, recipe } : answer;
  }
  return api;
}
