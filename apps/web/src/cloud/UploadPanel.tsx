// The chosen files: how far each has got, what went wrong, and the way out. Several are listed in the order they will be joined, which the person
// changes by dragging or with the arrows (a finger does not drag).

import { useRef, type DragEvent, type ReactNode } from "react";
import { formatBytes } from "../lib/format";
import { Button, ProgressBar } from "../ui";
import { FormError } from "./form";
import { useUploads, type Upload } from "./uploads";
import { timeLeft } from "./words";

/** What a dragged row carries, so that it is not taken for a file dropped on the page. */
const ROW = "application/x-clipkit-take";

export function UploadPanel() {
  const { uploads, move } = useUploads();
  const dragged = useRef<number | null>(null);
  if (!uploads.length) return null;
  if (uploads.length === 1)
    return (
      <section className="upload" aria-label="Upload">
        <File upload={uploads[0]} />
      </section>
    );
  const over = (event: DragEvent) => event.dataTransfer.types.includes(ROW) && event.preventDefault();
  const drop = (event: DragEvent, at: number) => {
    if (!event.dataTransfer.types.includes(ROW) || dragged.current === null) return;
    event.preventDefault();
    event.stopPropagation();
    move(dragged.current, at);
    dragged.current = null;
  };
  return (
    <ol className="takes" aria-label="Files to join, in order">
      {uploads.map((upload, at) => (
        <li
          key={upload.id}
          className="upload take"
          draggable
          onDragStart={(event) => {
            dragged.current = upload.id;
            event.dataTransfer.setData(ROW, String(upload.id));
            event.dataTransfer.effectAllowed = "move";
          }}
          onDragOver={over}
          onDrop={(event) => drop(event, at)}
        >
          <File upload={upload} number={at + 1}>
            <Button variant="plain" aria-label={`Move ${upload.file.name} up`} disabled={at === 0} onClick={() => move(upload.id, at - 1)}>
              ↑
            </Button>
            <Button variant="plain" aria-label={`Move ${upload.file.name} down`} disabled={at === uploads.length - 1} onClick={() => move(upload.id, at + 1)}>
              ↓
            </Button>
          </File>
        </li>
      ))}
    </ol>
  );
}

/** One file: its name, how far it has got, and what can be done. `number`: its place, when there are several. */
function File({ upload, number, children }: { upload: Upload; number?: number; children?: ReactNode }) {
  const { uploads, resume, cancel } = useUploads();
  const { id, file, status, key, problem } = upload;
  const fraction = key ? 1 : status && status.total ? status.sent / status.total : 0;
  // A file that cannot be uploaded at all has nothing to resume.
  const hopeless = problem && ["bad_type", "too_big", "empty_file", "bad_input", "bad_file", "not_a_video", "no_speech"].includes(problem.code);
  // Several go one at a time: one that has not begun is waiting for the one before it.
  const going = uploads.filter((one) => !one.key && !one.problem);
  const queued = !status && (going.find((one) => one.status) ?? going[0])?.id !== id;
  const line = key
    ? "Uploaded"
    : problem
      ? "Upload stopped"
      : queued
        ? "Waiting for its turn"
        : !status || status.phase === "preparing"
          ? "Getting ready…"
          : status.phase === "waiting"
            ? "Connection lost. The upload goes on by itself."
            : status.phase === "finishing"
              ? "Finishing…"
              : `${Math.floor(fraction * 100)}%${status.secondsLeft === null ? "" : ` · ${timeLeft(status.secondsLeft).toLowerCase()}`}`;
  const of = number === undefined ? "" : ` ${file.name}`;
  return (
    <>
      <div className="row spread">
        <div className="grow">
          <strong className="upload-name">
            {number === undefined ? "" : `${number}. `}
            {file.name}
          </strong>
          <div className="muted small">
            {formatBytes(file.size)} · <span role="status">{line}</span>
          </div>
        </div>
        {children}
        {problem && !hopeless ? (
          <Button variant="primary" aria-label={`Resume${of}`} onClick={() => resume(id)}>
            Resume
          </Button>
        ) : null}
        <Button variant="plain" aria-label={number === undefined ? undefined : `Remove ${file.name}`} onClick={() => cancel(id)}>
          {key || hopeless || number !== undefined ? "Remove" : "Cancel upload"}
        </Button>
      </div>
      {hopeless ? null : <ProgressBar value={fraction * 100} tone={problem ? "stuck" : status?.phase === "waiting" ? "paused" : "accent"} label={`Uploading ${file.name}`} />}
      <FormError problem={problem} />
    </>
  );
}
