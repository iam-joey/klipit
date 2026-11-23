import { Button, ErrorNotice, ProgressBar } from "./index";
import type { DownloadView } from "../context";
import { formatBytes, minutesLeftText, percent } from "../lib/format";

/** A model's download: the bar, the minutes left, and Pause or Resume. Used on Setup and in the Library. */
export function DownloadControls({ view, onStart, onPause, startLabel }: { view: DownloadView; onStart: () => void; onPause: () => void; startLabel: string }) {
  const { state, done, total, problem, minutes } = view;
  if (state === "idle") {
    return (
      <div className="row">
        <Button variant="primary" onClick={onStart}>
          {startLabel}
        </Button>
      </div>
    );
  }
  if (state === "done") return null;
  const failed = state === "failed";
  return (
    <div className="stack" style={{ gap: 8 }}>
      <ProgressBar value={percent(done, total)} tone={failed ? "stuck" : state === "paused" ? "paused" : "accent"} label="Download progress" />
      <div className="row spread">
        <span className="muted small">
          {state === "running" ? `${minutesLeftText(minutes)} · ${formatBytes(done)} of ${formatBytes(total)}` : `${formatBytes(done)} of ${formatBytes(total)} saved`}
        </span>
        {state === "running" ? (
          <Button onClick={onPause}>Pause</Button>
        ) : (
          <Button variant="primary" onClick={onStart}>
            Resume
          </Button>
        )}
      </div>
      {failed && problem ? <ErrorNotice problem={problem} tone="warn" /> : null}
    </div>
  );
}
