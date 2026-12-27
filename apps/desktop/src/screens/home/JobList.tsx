import { useCallback, useEffect, useState } from "react";
import type { JobView, Problem } from "../../bridge/types";
import { useBridge, useEngineEvents } from "../../context";
import { ordinal } from "../../lib/format";
import { toProblem } from "../../lib/problem";
import { isWaiting, slotPlace, slotText, stepName } from "../../lib/results";
import { Badge } from "../../ui";

/** Whether a job belongs in the list: finished jobs that never got a name are not worth a row. */
const listed = (job: JobView) => job.state !== "cancelled" && (job.title !== null || job.video_key !== null || job.state === "queued" || job.state === "running");

/** The videos being made or waiting in line, kept live. A finished one stays, marked, until Home is left. */
export function useJobLine(onProblem: (problem: Problem) => void, onFinished: () => void): JobView[] {
  const bridge = useBridge();
  const [jobs, setJobs] = useState<JobView[]>([]);

  useEffect(() => {
    void bridge.jobLine().then((line) => setJobs((now) => [...line, ...now.filter((job) => !line.some((l) => l.id === job.id))].sort((a, b) => a.id - b.id)), (thrown) => onProblem(toProblem(thrown)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bridge]);

  useEngineEvents(
    useCallback(
      (event) => {
        if (event.type !== "job") return;
        const { job } = event;
        setJobs((now) => {
          const others = now.filter((j) => j.id !== job.id);
          return job.state === "cancelled" ? others : [...others, job].sort((a, b) => a.id - b.id);
        });
        if (job.state === "done" || job.state === "failed" || job.state === "cancelled") onFinished();
      },
      [onFinished],
    ),
  );
  return jobs.filter(listed);
}

function badgeOf(job: JobView): { text: string; tone?: "good" | "warn" | "plain" } {
  if (job.state === "done") return { text: "Done", tone: "good" };
  if (job.state === "failed") return { text: "Stopped", tone: "warn" };
  const slot = slotPlace(job);
  if (slot !== null) return { text: slotText(slot), tone: "plain" };
  if (isWaiting(job)) return { text: job.waiting ? `Waiting · ${ordinal(job.waiting.place)} in line` : "Waiting to start", tone: "plain" };
  return { text: `Making · ${stepName(job)}` };
}

/** One row for each video in progress or in line. Clicking a row opens that video's screen. */
export function JobList({ jobs, onOpen }: { jobs: JobView[]; onOpen: (job: JobView) => void }) {
  if (jobs.length === 0) return null;
  return (
    <section className="stack" style={{ gap: 8 }} aria-label="Videos in progress">
      <h2>In progress</h2>
      {jobs.map((job) => {
        const badge = badgeOf(job);
        const clips = job.state === "running" && !isWaiting(job) && job.clips_total !== null ? `${job.clips_done} of ${job.clips_total} clips` : null;
        return (
          <button key={job.id} type="button" className="video-row" onClick={() => onOpen(job)}>
            <span className="grow stack" style={{ gap: 2, minWidth: 0 }}>
              <strong style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{job.title ?? job.video_key ?? "Getting started"}</strong>
              {clips ? <span className="muted small">{clips}</span> : null}
            </span>
            <Badge tone={badge.tone}>{badge.text}</Badge>
          </button>
        );
      })}
    </section>
  );
}
