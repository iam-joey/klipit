// The stand-in for the edit API, in this browser: the same rules (the document is checked, a stale rev is refused, what the source is cannot be changed,
// an export refuses what cannot be drawn), with the documents kept in `storage`. Development and tests only; it is not part of a production build.

import { addMotionPatch, commit, history, insertBrollPatch, layout, logoPatch, parseEditDoc, range, redo, swapBrollPatch, toClipFile, undo, type Asset, type EditDoc, type History, type Patch } from "@editdoc/index.ts";
import { CloudError, type CloudApi } from "../../bridge/cloudApi";
import type { BrollApi, BrollClip, Edit, EditMedia, EditsApi, HooksApi, HooksOptions } from "./edits";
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

const MOCK_LOGO = `data:image/svg+xml,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="30" fill="#fff"/><text x="32" y="40" font-size="22" text-anchor="middle">LOGO</text></svg>')}`;

export function createMockEdits(api: Pick<CloudApi, "createJob">, options: MockEditsOptions = {}): EditsApi {
  const storage = options.storage ?? memory();
  const seed = options.seed ?? sampleDoc;

  function load(id: string): Stored {
    const text = storage.getItem(PREFIX + id);
    if (!text) throw notFound();
    const stored = JSON.parse(text) as Stored;
    // (What was kept by an older build may not be a good document any more.)
    if (!parseEditDoc(stored.history.doc, { reorder: true }).ok) {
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
    // Every piece of footage is the one stand-in video, and the logo a stand-in picture.
    const files = Object.fromEntries(Object.values(h.doc.overlays ?? {}).flatMap((overlay) => (overlay.asset === "brand_logo" ? [[overlay.asset, MOCK_LOGO]] : options.videoUrl ? [[overlay.asset, options.videoUrl]] : [])));
    const credits = Object.fromEntries(
      Object.values(h.doc.overlays ?? {}).flatMap((overlay) => {
        const made = mine.get(overlay.asset);
        return made && made.source !== "upload" ? [[overlay.asset, { source: made.source, author: made.author, page: made.page }]] : [];
      }),
    );
    return { id, jobId, clip, rev: h.doc.rev, doc: structuredClone(h.doc), canUndo: h.done.length > 0, canRedo: h.undone.length > 0, files, credits, motion: true };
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

  // The stand-in's footage: made-up videos of six seconds, kept while the page is open.
  const footage: Asset = { kind: "video", width: 1080, height: 1920, duration: 6, fps: 30 };
  const mine = new Map<string, BrollClip>();
  const shown = { source: "pixabay", author: "A stand-in", page: "https://pixabay.com/videos/", previewUrl: options.videoUrl ?? "" };
  const kept = (asset: string, from: Partial<BrollClip> = {}): BrollClip => {
    const clip = { ...shown, asset, duration: footage.duration!, ...from };
    mine.set(asset, clip);
    return clip;
  };
  let uploads = 0;

  /** A change of the server's own: it may bring a new asset, which a `patch` from the browser may not. */
  function made(id: string, rev: number, patch: Patch | null, label: string): Edit {
    const stored = at(id, rev);
    const changed = patch && commit(stored.history, patch, label);
    if (!changed || !changed.ok) throw new CloudError(422, "no_room", "That video does not fit there.", "Choose another moment, or a longer video.");
    return write(id, stored, changed.history);
  }

  const broll: BrollApi = {
    async search(query) {
      return [1, 2, 3].map((n) => ({ ...shown, id: n, words: query, duration: footage.duration! }));
    },
    async clips() {
      return [...mine.values()];
    },
    async add(result) {
      return kept(`broll_pixabay_${result.id}`);
    },
    async upload() {
      return kept(`broll_up_${++uploads}`, { source: "upload", author: "", page: "" });
    },
    async insert(id, rev, where) {
      const { doc } = at(id, rev).history;
      if (where.overlay) {
        const there = doc.overlays?.[where.overlay];
        const on = there && range(layout(doc, { frames: false }), there.from, there.to);
        return made(id, rev, on ? swapBrollPatch(doc, where.overlay, where.asset, footage, on.end - on.start) : null, "B-roll swapped");
      }
      return made(id, rev, insertBrollPatch(doc, where.asset, footage, where.at ?? 0, { corner: where.corner }), "B-roll added");
    },
    // One insert a second into the clip, whatever is said there.
    async find(id, stop) {
      const { rev } = load(id).history.doc;
      await new Promise((done) => setTimeout(done, options.aiDelayMs ?? 0));
      if (stop?.aborted) throw new CloudError(499, "stopped", "Stopped.");
      return { jobId: `broll-${rev}`, rev, summary: "Found 1 b-roll insert.", clips: [{ ...shown, asset: "broll_pixabay_9" }] };
    },
    async accept(id, _jobId, rev) {
      return made(id, rev, insertBrollPatch(at(id, rev).history.doc, "broll_pixabay_9", footage, 1), "B-roll");
    },
    async discard() {},
  };

  const suggested = new Map<string, HooksOptions>();
  const hooks: HooksApi = {
    async get(id) {
      return suggested.get(id) ?? { openings: [], titles: [], thumbnails: [] };
    },
    // The clip's own first words, as a model might pick them.
    async find(id, stop) {
      const { doc } = load(id).history;
      await new Promise((done) => setTimeout(done, options.aiDelayMs ?? 0));
      if (stop?.aborted) throw new CloudError(499, "stopped", "Stopped.");
      const said = Object.values(doc.captions.words).sort((a, b) => a.s - b.s).map((word) => word.show ?? word.text);
      const made = {
        openings: [0, 11, 21].map((from, n) => ({ words: said.slice(from, from + 5).join(" "), line: said.slice(from, from + 10).join(" "), at: n * 4 })),
        titles: ["Start before you feel ready", "The two minute rule", "Motivation comes second"],
        thumbnails: ["START NOW", "TWO MINUTES", "NOT READY?"],
      };
      suggested.set(id, made);
      return made;
    },
    async frames() {
      return [{ face: { across: 0.5, top: 0.2 } }, { face: { across: 0.35, top: 0.25 } }, { face: null }];
    },
    // A made-up frame: a head and shoulders, each picture in its own colour.
    async picture(_id, k) {
      const canvas = document.createElement("canvas");
      [canvas.width, canvas.height] = [1280, 720];
      const ctx = canvas.getContext("2d");
      if (!ctx) return new Blob();
      ctx.fillStyle = ["#2f4858", "#86422b", "#3d5a40"][k - 1]!;
      ctx.fillRect(0, 0, 1280, 720);
      ctx.fillStyle = "#d9b38c";
      ctx.beginPath();
      ctx.arc([640, 450, 640][k - 1]!, 300, 150, 0, 2 * Math.PI);
      ctx.fill();
      ctx.fillRect([440, 250, 440][k - 1]!, 480, 400, 240);
      return new Promise((done) => canvas.toBlob((png) => done(png ?? new Blob()), "image/png"));
    },
  };

  return {
    hooks,
    broll,
    async addLogo(id, rev, place) {
      return made(id, rev, logoPatch(at(id, rev).history.doc, { width: 64, height: 64 }, { place }), "Logo added");
    },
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
      // (As the API: the parts may be in another order than the source has them.)
      const changed = commit(stored.history, patch, label, "person", { reorder: true });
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
      const motion = /\bmotion graphics\b/i.test(said) ? addMotionPatch(doc, 0.5, "side_text") : null;
      const patch = title ? setTitle(doc, title) : captions ? { captions: { off: captions === "off" ? true : null } } : /\bremove the last part\b/i.test(said) ? remove(doc, parts(doc).at(-1)!.id) : motion;
      if (!patch) throw new CloudError(422, "ai_unsure", "The stand-in AI did not understand that.", 'Try "captions off", "title: My title" or "remove the last part".');
      return { patch, summary: title ? `Changed the title to "${title}".` : captions ? `Turned the captions ${captions}.` : motion ? "Added 1 motion graphic." : "Removed the last part.", rev: doc.rev, jobId: `ai-${doc.rev}` };
    },
    async discardAi() {},
  };
}

/** A fault of the document's check as a sentence for the person. */
const sentence = (message: string) => `${message.slice(0, 1).toUpperCase()}${message.slice(1)}.`;
