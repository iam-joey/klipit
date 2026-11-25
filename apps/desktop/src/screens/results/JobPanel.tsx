import type { JobView, StepView } from "../../bridge/types";
import { minutesLeftText } from "../../lib/format";
import { isActive, isWaiting, waitingText } from "../../lib/results";
import { Button, Card, ProgressBar, Tick } from "../../ui";

/** "97% · About 2 minutes left": the percentage when the engine knows it, the time left when it can tell. */
export function progressText(step: Pick<StepView, "fraction" | "minutes_left">): string {
  const percent = step.fraction === null ? null : `${Math.min(99, Math.floor(step.fraction * 100))}%`;
  const left = step.minutes_left === null ? null : minutesLeftText(step.minutes_left);
  return [percent, left].filter(Boolean).join(" · ") || "Starting…";
}

const TITLES = { find: "Finding your clips", restyle: "Changing the look of your clips", more: "Making more clips", camera: "Moving the facecam", export: "Exporting your clips" } as const;

/**
 * The steps of a job, each with the time left, and the line that says it can be left running. `background` is for a find whose
 * best clips are already on screen: it only says how the rest are coming.
 */
export function JobPanel({ job, onCancel, background = false }: { job: JobView; onCancel: () => void; background?: boolean }) {
  const showAll = job.kind === "find" && !background;
  const steps = showAll ? job.steps : job.steps.filter((step) => step.id === "rendering");
  const waiting = waitingText(job);
  // A job in line has nothing running: its steps that are not done wait quietly, with no spinner.
  const idle = isWaiting(job);
  return (
    <Card>
      <div className="stack" style={{ gap: 14 }}>
        <div className="row spread">
          <h2>{background ? "Making the rest of your clips" : TITLES[job.kind]}</h2>
          {job.clips_total !== null && job.kind === "find" ? (
            <span className="muted small">
              {job.clips_done} of {job.clips_total} clips ready
            </span>
          ) : null}
        </div>
        {waiting ? (
          <div className="notice" role="status" style={{ background: "var(--surface-sunken)", borderColor: "var(--border)" }}>
            <div className="notice-title">{waiting}</div>
          </div>
        ) : null}
        <ol className="steps" aria-label="Steps">
          {steps.map((item) => {
            const step = idle && item.state !== "done" ? { ...item, state: "waiting" as const } : item;
            return (
              <li key={step.id} className={`job-step ${step.state}`} data-step={step.id} data-state={step.state}>
                <Tick state={step.state === "done" ? "done" : step.state === "running" ? "working" : "todo"} />
                <span className="step-label">
                  <strong>{step.label}</strong>
                  {step.state === "running" && step.note ? <span className="muted small step-note">{step.note}</span> : null}
                </span>
                <span className="muted small step-progress">{step.state === "done" ? "Done" : step.state === "running" ? progressText(step) : ""}</span>
                {step.state === "running" && step.fraction !== null ? <ProgressBar value={step.fraction * 100} label={step.label} /> : null}
              </li>
            );
          })}
        </ol>
        {isActive(job) ? (
          <div className="row spread">
            <span className="muted small">
              {background ? "They appear below as they are ready. " : ""}You can leave this running. If you close the app, it carries on from the same step when you open it again.
            </span>
            <Button onClick={onCancel}>{idle ? "Remove from line" : "Cancel"}</Button>
          </div>
        ) : null}
      </div>
    </Card>
  );
}
