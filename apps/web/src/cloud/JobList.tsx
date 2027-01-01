import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import type { JobStatus, JobSummary } from "../bridge/cloudApi";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { Badge, Button } from "../ui";
import { FormError } from "./form";
import { paths } from "./paths";
import { useServices } from "./services";
import { active } from "./useJob";

const WORDS: Record<JobStatus, [string, "good" | "warn" | "plain" | undefined]> = {
  queued: ["In line", "plain"],
  running: ["Working", undefined],
  done: ["Ready", "good"],
  failed: ["Failed", "warn"],
  canceled: ["Canceled", "plain"],
};

const day = (seconds: number) => new Date(seconds * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" });

/** The videos of this account; asked again while one is still being made. */
export function JobList() {
  const { api, pollMs } = useServices();
  const [jobs, setJobs] = useState<JobSummary[] | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [tries, setTries] = useState(0);

  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout>;
    const load = () =>
      void api.jobs().then(
        (next) => {
          if (gone) return;
          setJobs(next);
          setProblem(null);
          if (next.some((job) => active(job.status))) timer = setTimeout(load, pollMs * 3);
        },
        (thrown) => !gone && setProblem(toProblem(thrown)),
      );
    load();
    return () => {
      gone = true;
      clearTimeout(timer);
    };
  }, [api, pollMs, tries]);

  return (
    <section className="stack">
      <h2>Your videos</h2>
      <FormError problem={problem} />
      {problem ? (
        <div>
          <Button onClick={() => (setProblem(null), setTries((n) => n + 1))}>Try again</Button>
        </div>
      ) : null}
      {jobs?.length === 0 ? <p className="muted">Nothing yet. What you make will be listed here.</p> : null}
      {jobs?.map((job) => (
        <Link key={job.jobId} to={paths.job(job.jobId)} className="video-row">
          <span className="grow job-title">{job.title ?? "Video"}</span>
          {job.exported ? <span className="muted small">Exported edit</span> : job.kind === "edit_full" ? <span className="muted small">Edited video</span> : null}
          {job.kind === "faceless" ? <span className="muted small">Made with AI</span> : null}
          {job.createdAt ? <span className="muted small">{day(job.createdAt)}</span> : null}
          <Badge tone={WORDS[job.status][1]}>{WORDS[job.status][0]}</Badge>
        </Link>
      ))}
    </section>
  );
}
