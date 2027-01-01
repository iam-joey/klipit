// The stand-in for the edit API, in this browser: the same rules (the document is checked, a stale rev is refused, what the source is cannot be changed,
// an export refuses what cannot be drawn), with the documents kept in `storage`. Development and tests only; it is not part of a production build.

import { commit, history, parseEditDoc, redo, toClipFile, undo, type EditDoc, type History, type Patch } from "@editdoc/index.ts";
import { CloudError, type CloudApi } from "../../bridge/cloudApi";
import type { Edit, EditMedia, EditsApi } from "./edits";
import { parts, remove, setTitle } from "./model";
import { sampleDoc } from "./sample";

export interface MockEditsOptions {
  storage?: Pick<Storage, "getItem" | "setItem" | "removeItem">;
  /** A video file for the preview to show, standing for the source from its first second. */
  videoUrl?: string | null;
  /** Sound files standing for the cleaned sound of that video. */
  voice?: EditMedia["voice"];
  /** The document a clip starts as. */
  seed?: (id: string) => EditDoc;
  /** How long the stand-in's AI is "working". */
  aiDelayMs?: number;
}

interface Stored {
  jobId: string;
  clip: number;
  history: History;
}

const memory = () => {
  const kept = new Map<string, string>();
  return { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => void kept.set(key, value), removeItem: (key: string) => void kept.delete(key) };
};

const PREFIX = "clipkit.edit.";
const notFound = () => new CloudError(404, "not_found", "That edit is not there.");

export function createMockEdits(api: Pick<CloudApi, "createJob">, options: MockEditsOptions = {}): EditsApi {
  const storage = options.storage ?? memory();
  const seed = options.seed ?? sampleDoc;

  function load(id: string): Stored {
    const text = storage.getItem(PREFIX + id);
    if (!text) throw notFound();
    const stored = JSON.parse(text) as Stored;
    // (What was kept by an older build may not be a good document any more.)
    if (!parseEditDoc(stored.history.doc).ok) {
      storage.removeItem(PREFIX + id);
      throw notFound();
    }
    return stored;
  }
  const save = (id: string, stored: Stored) => storage.setItem(PREFIX + id, JSON.stringify(stored));
  // The rev this window was last answered with, which "start over" is said about (httpEdits.ts).
  const seen = new Map<string, number>();
  const view = (id: string, { jobId, clip, history: h }: Stored): Edit => {
    seen.set(id, h.doc.rev);
    return { id, jobId, clip, rev: h.doc.rev, doc: structuredClone(h.doc), canUndo: h.done.length > 0, canRedo: h.undone.length > 0 };
  };

  /** The stored edit, when it is still at the rev the caller saw. */
  function at(id: string, rev: number): Stored {
    const stored = load(id);
    if (stored.history.doc.rev !== rev) throw new CloudError(409, "stale_edit", "This clip was changed somewhere else.", "Load it again.");
    return stored;
  }

  function write(id: string, stored: Stored, next: History): Edit {
    const made = { ...stored, history: next };
    save(id, made);
    return view(id, made);
  }

  function move(id: string, rev: number, way: typeof undo, nothing: string): Edit {
    const stored = at(id, rev);
    const next = way(stored.history);
    if (next === stored.history) throw new CloudError(409, "bad_edit", nothing);
    return write(id, stored, next);
  }

  return {
    async open(jobId, clip) {
      const id = `edit-${jobId}-${clip}`.replace(/[^A-Za-z0-9_-]/g, "_").slice(0, 64);
      try {
        return view(id, load(id));
      } catch {
        const stored = { jobId, clip, history: history(seed(id)) };
        save(id, stored);
        return view(id, stored);
      }
    },
    async get(id) {
      return view(id, load(id));
    },
    async patch(id, rev, patch: Patch, label) {
      const stored = at(id, rev);
      const canvas = patch.canvas;
      if (Object.hasOwn(patch, "assets") || canvas === null || (typeof canvas === "object" && Object.hasOwn(canvas, "fps"))) throw new CloudError(400, "bad_edit", "What the source video is cannot be changed.");
      const changed = commit(stored.history, patch, label);
      if (!changed.ok) throw new CloudError(400, "bad_edit", "That change cannot be made.", sentence(changed.errors[0]!.message));
      return write(id, stored, changed.history);
    },
    async undo(id, rev) {
      return move(id, rev, undo, "There is nothing to undo.");
    },
    async redo(id, rev) {
      return move(id, rev, redo, "There is nothing to redo.");
    },
    async reset(id) {
      at(id, seen.get(id)!);
      storage.removeItem(PREFIX + id);
    },
    async render(id, rev) {
      const { history: h } = at(id, rev);
      const main = h.doc.assets[h.doc.video.segments[h.doc.video.order[0]!]!.asset]!;
      const lowered = toClipFile(h.doc, { key: id, origin: "mock", title: "Clip", language: "en", transcript: "mock", width: main.width!, height: main.height!, duration: main.duration! });
      if (lowered.unsupported.length) throw new CloudError(422, "unsupported", "Some of this edit cannot be exported yet.", "Undo those changes.");
      // The stand-in's own made-up job, so that the job page has something to show.
      const { jobId } = await api.createJob({ source: { type: "youtube", url: "https://www.youtube.com/watch?v=dQw4w9WgXcQ" }, options: { contentType: "auto", language: "auto", maxClips: 1 } });
      return { jobId, credits: 1 };
    },
    async media(): Promise<EditMedia> {
      return { videoUrl: options.videoUrl ?? null, start: 0, ...(options.voice ? { voice: options.voice } : {}) };
    },
    // The stand-in for the AI: a few sentences it knows, so that the box can be tried. No model is asked.
    async aiEdit(id, instruction, stop) {
      const { doc } = load(id).history;
      await new Promise((done) => setTimeout(done, options.aiDelayMs ?? 0));
      if (stop?.aborted) throw new CloudError(499, "stopped", "Stopped.");
      const said = instruction.trim();
      const title = /^(?:title|call it)\b:?\s*(.+)$/i.exec(said)?.[1];
      const captions = /\bcaptions (on|off)\b/i.exec(said)?.[1]?.toLowerCase();
      const patch = title ? setTitle(doc, title) : captions ? { captions: { off: captions === "off" ? true : null } } : /\bremove the last part\b/i.test(said) ? remove(doc, parts(doc).at(-1)!.id) : null;
      if (!patch) throw new CloudError(422, "ai_unsure", "The stand-in AI did not understand that.", 'Try "captions off", "title: My title" or "remove the last part".');
      return { patch, summary: title ? `Changed the title to "${title}".` : captions ? `Turned the captions ${captions}.` : "Removed the last part.", rev: doc.rev, jobId: `ai-${doc.rev}` };
    },
    async discardAi() {},
  };
}

/** A fault of the document's check as a sentence for the person. */
const sentence = (message: string) => `${message.slice(0, 1).toUpperCase()}${message.slice(1)}.`;
