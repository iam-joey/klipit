// The chosen file: how far it has got, what went wrong, and the way out.

import { formatBytes } from "../lib/format";
import { Button, ProgressBar } from "../ui";
import { FormError } from "./form";
import { useUploads } from "./uploads";
import { timeLeft } from "./words";

export function UploadPanel() {
  const { upload, resume, cancel } = useUploads();
  if (!upload) return null;
  const { file, status, key, problem } = upload;
  const fraction = key ? 1 : status && status.total ? status.sent / status.total : 0;
  // A file that cannot be uploaded at all has nothing to resume.
  const hopeless = problem && ["bad_type", "too_big", "empty_file", "bad_input", "bad_file", "not_a_video", "no_speech"].includes(problem.code);
  const line = key
    ? "Uploaded"
    : problem
      ? "Upload stopped"
      : !status || status.phase === "preparing"
        ? "Getting ready…"
        : status.phase === "waiting"
          ? "Connection lost. The upload goes on by itself."
          : status.phase === "finishing"
            ? "Finishing…"
            : `${Math.floor(fraction * 100)}%${status.secondsLeft === null ? "" : ` · ${timeLeft(status.secondsLeft).toLowerCase()}`}`;
  return (
    <section className="upload" aria-label="Upload">
      <div className="row spread">
        <div className="grow">
          <strong className="upload-name">{file.name}</strong>
          <div className="muted small">
            {formatBytes(file.size)} · <span role="status">{line}</span>
          </div>
        </div>
        {problem && !hopeless ? (
          <Button variant="primary" onClick={resume}>
            Resume
          </Button>
        ) : null}
        <Button variant="plain" onClick={cancel}>
          {key || hopeless ? "Remove" : "Cancel upload"}
        </Button>
      </div>
      {hopeless ? null : <ProgressBar value={fraction * 100} tone={problem ? "stuck" : status?.phase === "waiting" ? "paused" : "accent"} label={`Uploading ${file.name}`} />}
      <FormError problem={problem} />
    </section>
  );
}
