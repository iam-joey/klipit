// What the editor asks of whoever keeps its documents: the edit endpoints of the API (docs/phase2-editing.md), one method each. A change names the rev it
// was made on, and a stale one is refused (`stale_edit`). Every failure is thrown as a `CloudError`. httpEdits.ts asks the API; mockEdits.ts stands in for it.

import type { EditDoc, LogoPlace, Patch } from "@editdoc/index.ts";
import type { PreviewClip } from "../../lib/studio";

export interface Edit {
  id: string;
  jobId: string;
  clip: number;
  rev: number;
  doc: EditDoc;
  canUndo: boolean;
  canRedo: boolean;
  /** Links to the b-roll and logo the overlays show, by asset, for the preview. */
  files?: Record<string, string>;
  /** Who made each stock video among them, by asset; `page` is empty where there is no link. */
  credits?: Record<string, { source: string; author: string; page: string }>;
  /** The style of the clip as it was made: what of it a document cannot say is exported, and so is drawn. */
  recipe?: NonNullable<PreviewClip["recipe"]>;
  /** Motion graphics may be added (`MOTION_ENABLED`): the editor shows their box only then. */
  motion?: boolean;
}

/** What the preview shows behind the words (`GET /api/edits/:id/media`): the engine's small video of the clip's stretch of the source, when it made one. */
export interface EditMedia {
  videoUrl: string | null;
  /** The moment of the source video at the file's time zero. */
  start: number;
  /** The words said around the clip, in seconds of the source. */
  words?: { s: number; e: number; text: string }[];
  /** The same stretch's sound with "Clean voice" done to it (level evened too), in the video's own time: those the engine made. */
  voice?: { light?: string; strong?: string };
}

/** What the AI suggests for an instruction: not a change until it is sent as one. */
export interface AiSuggestion {
  patch: Patch;
  summary: string;
  /** The version it was made on: it is applied on that one only. */
  rev: number;
  /** The job that made it, to discard it by; null when none was needed. */
  jobId: string | null;
}

/** A piece of footage as it is listed: where it came from, who made it, and a link to look at it. */
export interface BrollFootage {
  /** "pexels", "pixabay", or "upload" for the person's own. */
  source: string;
  author: string;
  /** Its page on the service, or "". */
  page: string;
  previewUrl: string;
}

/** One of the person's own videos. */
export interface BrollClip extends BrollFootage {
  asset: string;
  duration: number;
}

/** A search's result: from our gallery (`hash`) or from a service. */
export interface BrollResult extends BrollFootage {
  id: number;
  hash?: string;
  words: string;
  duration: number;
}

/** What the server found for the clip: applied only by `accept`, on the version `rev`. */
export interface BrollSuggestion {
  jobId: string;
  rev: number;
  summary: string;
  clips: (BrollFootage & { asset: string })[];
}

/** Where footage goes: at a second of the video, or (`overlay`) in place of an insert's. `corner`: small, over the speaker. */
export interface BrollPlace {
  asset: string;
  at?: number;
  overlay?: string;
  corner?: boolean;
}

export interface BrollApi {
  /** `GET /api/broll/search?q=`: our gallery first, then the stock services. */
  search(query: string): Promise<BrollResult[]>;
  /** `GET /api/broll/clips` */
  clips(): Promise<BrollClip[]>;
  /** `POST /api/broll/clips`: a result becomes one of the person's own. */
  add(result: BrollResult, query: string): Promise<BrollClip>;
  /** `POST /api/broll/upload`, the file to where it says, then `.../complete`. */
  upload(file: File): Promise<BrollClip>;
  /** `POST /api/edits/:id/inserts {rev, ...}` */
  insert(editId: string, rev: number, where: BrollPlace): Promise<Edit>;
  /** `POST /api/edits/:id/broll`, then `GET .../broll/:jobId` until it has answered. `stop` gives up and stops the job. */
  find(editId: string, stop?: AbortSignal): Promise<BrollSuggestion>;
  accept(editId: string, jobId: string, rev: number): Promise<Edit>;
  discard(editId: string, jobId: string): Promise<void>;
}

/** What was suggested for the clip: lines that could open it with the words to show, titles, and words for a thumbnail. */
export interface HooksOptions {
  openings: { words: string; line: string; at: number }[];
  titles: string[];
  thumbnails: string[];
}

/** A frame the clip's render saved for a thumbnail: where the face is in it, as shares of the picture. */
export interface ThumbnailFrame {
  face: { across: number; top: number } | null;
}

export interface HooksApi {
  /** `GET /api/edits/:id/hooks`: what was suggested before, if anything. */
  get(editId: string): Promise<HooksOptions>;
  /** `POST /api/edits/:id/hooks`, then `GET .../hooks/:jobId` until it has answered. `stop` gives up and stops the job. */
  find(editId: string, stop?: AbortSignal): Promise<HooksOptions>;
  /** `GET /api/edits/:id/thumbs` */
  frames(editId: string): Promise<ThumbnailFrame[]>;
  /** `GET /api/edits/:id/thumbs/:k`, `k` from 1. */
  picture(editId: string, k: number): Promise<Blob>;
}

export interface EditsApi {
  /** `POST /api/edits {jobId, clip}`: the clip's document, made the first time it is asked for. */
  open(jobId: string, clip: number): Promise<Edit>;
  /** `GET /api/edits/:id` */
  get(id: string): Promise<Edit>;
  /** `PATCH /api/edits/:id {rev, patch, label}` */
  patch(id: string, rev: number, patch: Patch, label: string): Promise<Edit>;
  /** `POST /api/edits/:id/undo {rev}` */
  undo(id: string, rev: number): Promise<Edit>;
  /** `POST /api/edits/:id/redo {rev}` */
  redo(id: string, rev: number): Promise<Edit>;
  /** `DELETE /api/edits/:id {rev}`: the clip starts over. The rev sent is the newest this window has been answered with: `stale_edit` when there is a newer one. */
  reset(id: string): Promise<void>;
  /** `POST /api/edits/:id/render {rev}`; the job is read like any other. */
  render(id: string, rev: number): Promise<{ jobId: string; credits: number }>;
  media(edit: Edit): Promise<EditMedia>;
  /**
   * `POST /api/edits/:id/ai`, then `GET .../ai/:jobId` until the job has answered. The suggestion is applied with `patch`, to the letter, on its `rev`.
   * `stop` gives up and stops the job. There only where the server does it (`AI_EDIT_ENABLED`): the editor shows its box only then.
   */
  aiEdit?(docId: string, instruction: string, stop?: AbortSignal): Promise<AiSuggestion>;
  /** `POST /api/edits/:id/logo {rev, place}`: the person's logo over the whole video, or moved there. Taking it off is a `patch`. */
  addLogo(editId: string, rev: number, place: LogoPlace): Promise<Edit>;
  /** `DELETE /api/edits/:id/ai/:jobId`: the suggestion is not wanted. */
  discardAi?(docId: string, jobId: string): Promise<void>;
  /** There only where the server does it (`BROLL_ENABLED`). */
  broll?: BrollApi;
  /** There only where the server does it (`HOOKS_ENABLED`). */
  hooks?: HooksApi;
}
