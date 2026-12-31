// What the editor asks of whoever keeps its documents: the edit endpoints of the API (docs/phase2-editing.md), one method each. A change names the rev it
// was made on, and a stale one is refused (`stale_edit`). Every failure is thrown as a `CloudError`. Today only the stand-in (mockEdits.ts) answers.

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

/** What the preview shows behind the words. Not in the API yet: a small video of the clip's stretch of the source is still to be made by the engine. */
export interface EditMedia {
  videoUrl: string | null;
  /** The moment of the source video at the file's time zero. */
  start: number;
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
  /** `DELETE /api/edits/:id`: the clip starts over. */
  reset(id: string): Promise<void>;
  /** `POST /api/edits/:id/render {rev}`; the job is read like any other. */
  render(id: string, rev: number): Promise<{ jobId: string; credits: number }>;
  media(edit: Edit): Promise<EditMedia>;
}
