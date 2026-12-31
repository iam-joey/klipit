// The edit API itself (docs/design/edit-api.md), over the Cloud website's client: the same session, the same errors. What comes back is held to its shape
// before the editor works on it; the document itself was checked by the server with the same package.

import { CloudError, webAddress, type ApiRequest } from "../../bridge/cloudApi";
import type { Edit, EditMedia, EditsApi } from "./edits";

type Body = Record<string, unknown>;
const isBody = (value: unknown): value is Body => typeof value === "object" && value !== null && !Array.isArray(value);
const num = (value: unknown): value is number => typeof value === "number" && Number.isFinite(value);
const id = encodeURIComponent;

const unknownAnswer = () => new CloudError(502, "server_error", "Clipkit answered in a way this page does not know.", "Reload the page and try again.");

function readEdit(body: Body): Edit {
  const { id: edit, jobId, clip, rev, doc } = body;
  if (typeof edit !== "string" || typeof jobId !== "string" || !num(clip) || !num(rev) || !isBody(doc) || doc.format !== "clipkit.edit" || doc.version !== 1) throw unknownAnswer();
  return { id: edit, jobId, clip, rev, doc: doc as unknown as Edit["doc"], canUndo: body.canUndo === true, canRedo: body.canRedo === true };
}

function readMedia(body: Body): EditMedia {
  const words = (Array.isArray(body.words) ? body.words : []).filter(isBody).flatMap((word) => (num(word.s) && num(word.e) && typeof word.text === "string" ? [{ s: word.s, e: word.e, text: word.text }] : []));
  return { videoUrl: webAddress(body.videoUrl) ? String(body.videoUrl) : null, start: num(body.start) ? body.start : 0, words };
}

/** What the document's check found wrong, as a sentence for the person. */
function explained(error: unknown): unknown {
  if (!(error instanceof CloudError) || error.code !== "bad_edit" || error.fix) return error;
  const first: unknown = Array.isArray(error.extra.errors) ? error.extra.errors[0] : null;
  if (!isBody(first) || typeof first.message !== "string" || !first.message) return error;
  return new CloudError(error.status, error.code, error.message, `${first.message.slice(0, 1).toUpperCase()}${first.message.slice(1)}.`, error.requestId, error.extra);
}

export function createHttpEdits(request: ApiRequest): EditsApi {
  const call = (method: string, path: string, body?: unknown) =>
    request(method, path, body).catch((error) => {
      throw explained(error);
    });
  // The rev each edit was last answered with: what this page shows, and so what "start over" is said about.
  const seen = new Map<string, number>();
  const edit = async (method: string, path: string, body?: unknown) => {
    const answer = readEdit(await call(method, path, body));
    seen.set(answer.id, answer.rev);
    return answer;
  };
  const one = (editId: string) => `/api/edits/${id(editId)}`;
  return {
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
}
