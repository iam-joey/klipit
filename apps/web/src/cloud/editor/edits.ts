// What the editor asks of whoever keeps its documents: the edit endpoints of the API (docs/phase2-editing.md), one method each. A change names the rev it
// was made on, and a stale one is refused (`stale_edit`). Every failure is thrown as a `CloudError`. httpEdits.ts asks the API; mockEdits.ts stands in for it.

import type { EditDoc, Patch } from "@editdoc/index.ts";

export interface Edit {
  id: string;
  jobId: string;
  clip: number;
  rev: number;
  doc: EditDoc;
  canUndo: boolean;
  canRedo: boolean;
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
  /** `DELETE /api/edits/:id/ai/:jobId`: the suggestion is not wanted. */
  discardAi?(docId: string, jobId: string): Promise<void>;
}
