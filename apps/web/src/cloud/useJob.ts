// One job, asked about every 2 seconds while it waits or runs (the contract's way of showing progress in Phase 1).

import { useCallback, useEffect, useState } from "react";
import { CloudError, type Job, type JobStatus } from "../bridge/cloudApi";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { creditsChanged } from "./credits";
import { canNotify } from "./notify";
import { useServices } from "./services";

export const active = (status: JobStatus): boolean => status === "queued" || status === "running";

/** Links in a finished job's answer are presigned and run out, so a page come back to after this long asks again. */
const STALE_MS = 5 * 60_000;

export function useJob(jobId: string) {
  const { api, pollMs } = useServices();
  const [job, setJob] = useState<Job | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [reconnecting, setReconnecting] = useState(false);
  const [asked, setAsked] = useState(0);
  const refresh = useCallback(() => setAsked((n) => n + 1), []);

  useEffect(() => {
    let gone = false;
    let timer: ReturnType<typeof setTimeout>;
    let answeredAt = 0;
    let finished = false;
    let running = false;
    let away = false;
    // One request at a time: the next is timed from the last answer.
    const poll = async () => {
      try {
        away = document.visibilityState === "hidden" && !canNotify();
        const next = await api.job(jobId, away);
        if (gone) return;
        answeredAt = Date.now();
        setJob(next);
        setProblem(null);
        setReconnecting(false);
        finished = !active(next.status);
        if (!finished) {
          running = true;
          timer = setTimeout(poll, pollMs);
        } else if (running) creditsChanged();
      } catch (thrown) {
        if (gone) return;
        // A refusal is final; a dropped connection or a server's bad moment is not.
        const status = thrown instanceof CloudError ? thrown.status : 0;
        if (status >= 400 && status < 500 && status !== 408 && status !== 429) return setProblem(toProblem(thrown));
        setReconnecting(true);
        timer = setTimeout(poll, pollMs);
      }
    };
    // (An end learnt of unseen is asked about again, so that the API knows it has been seen.)
    const back = () => document.visibilityState === "visible" && finished && (away || Date.now() - answeredAt > STALE_MS) && void poll();
    document.addEventListener("visibilitychange", back);
    void poll();
    return () => {
      gone = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", back);
    };
  }, [api, jobId, pollMs, asked]);

  return { job, problem, reconnecting, refresh };
}
