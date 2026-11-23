import type { JobView } from "../../bridge/types";
import { minutesLeftText } from "../../lib/format";
import { isActive } from "../../lib/results";
import { Button, Card, ProgressBar, Tick } from "../../ui";

const TITLES = { find: "Finding your clips", restyle: "Changing the look of your clips", more: "Making more clips", camera: "Moving the facecam", export: "Exporting your clips" } as const;

/** The steps of a job, each with the time left, and the line that says it can be left running. */
export function JobPanel({ job, onCancel }: { job: JobView; onCancel: () => void }) {
  const showAll = job.kind === "find";
  const steps = showAll ? job.steps : job.steps.filter((step) => step.id === "rendering");
  return (
    <Card>
      <div className="stack" style={{ gap: 14 }}>
        <div className="row spread">
          <h2>{TITLES[job.kind]}</h2>
          {job.clips_total !== null && job.kind === "find" ? (
            <span className="muted small">
              {job.clips_done} of {job.clips_total} clips ready
            </span>
          ) : null}
        </div>
        <ol className="steps" aria-label="Steps">
          {steps.map((step) => (
            <li key={step.id} className={`job-step ${step.state}`} data-step={step.id} data-state={step.state}>
              <Tick state={step.state === "done" ? "done" : step.state === "running" ? "working" : "todo"} />
              <span className="step-label">
                <strong>{step.label}</strong>
              </span>
              <span className="muted small">{step.state === "running" ? minutesLeftText(step.minutes_left) : step.state === "done" ? "Done" : ""}</span>
              {step.state === "running" && step.fraction !== null ? <ProgressBar value={step.fraction * 100} label={step.label} /> : null}
            </li>
          ))}
        </ol>
        {isActive(job) ? (
          <div className="row spread">
            <span className="muted small">You can leave this running. If you close the app, it carries on from the same step when you open it again.</span>
            <Button onClick={onCancel}>Cancel</Button>
          </div>
        ) : null}
      </div>
    </Card>
  );
}
