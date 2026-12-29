import { useCallback, useEffect, useRef, useState } from "react";
import type { JobView, Problem, Results } from "../../bridge/types";
import { useBridge, useEngineEvents } from "../../context";
import { toProblem } from "../../lib/problem";
import { isActive } from "../../lib/results";

const RELOAD_WITHIN_MS = 400;

/**
 * Everything the Results screen knows about one video: its clips from the library, the job that is making or changing
 * them, and the transcript as it is written. The same code serves a video that is being made now and one opened later.
 */
export function useResults(target: { key: string | null; jobId: number | null }) {
  const bridge = useBridge();
  const [key, setKey] = useState(target.key);
  const [results, setResults] = useState<Results | null>(null);
  const [job, setJob] = useState<JobView | null>(null);
  const [transcript, setTranscript] = useState("");
  const [problem, setProblem] = useState<Problem | null>(null);
  const latestJob = useRef<JobView | null>(null);
  latestJob.current = job;

  const reload = useCallback(
    async (videoKey: string | null = key) => {
      if (!videoKey) return;
      try {
        const loaded = await bridge.openVideo(videoKey);
        setResults(loaded);
        // A newer job than the one being followed (another screen started it) is followed from now on.
        setJob((now) => (loaded.job && (!now || loaded.job.id >= now.id) ? loaded.job : now));
      } catch (thrown) {
        setProblem(toProblem(thrown));
      }
    },
    [bridge, key],
  );

  // Clips arrive one after another: the reloads they ask for are run together.
  const soon = useRef<ReturnType<typeof setTimeout>>(undefined);
  const reloadSoon = () => {
    clearTimeout(soon.current);
    soon.current = setTimeout(() => void reload(key), RELOAD_WITHIN_MS);
  };
  useEffect(() => () => clearTimeout(soon.current), []);

  useEffect(() => {
    if (key) {
      void reload(key);
      void bridge.transcriptText(key).then(setTranscript, () => {});
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bridge, key]);

  // The job says which video it is about (not known in the first seconds of a download) and how it is going. Asked on
  // opening, and again every few seconds while it runs, so that a message that came before this screen was listening
  // cannot leave it showing an old state.
  const jobId = job?.id ?? target.jobId;
  const running = job === null || isActive(job);
  useEffect(() => {
    if (jobId === null || !running) return;
    const look = () =>
      bridge.getJob(jobId).then((now) => {
        if (!now) return;
        setJob(now);
        if (now.video_key) setKey((was) => was ?? now.video_key);
        if (!isActive(now)) void reload(now.video_key);
      }, (thrown) => setProblem(toProblem(thrown)));
    void look();
    const every = setInterval(() => void look(), 3000);
    return () => clearInterval(every);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bridge, jobId, running]);

  useEngineEvents((event) => {
    if (event.type === "job") {
      const mine = event.job.id === target.jobId || event.job.id === latestJob.current?.id || (key !== null && event.job.video_key === key && event.job.id > (latestJob.current?.id ?? 0));
      if (!mine) return;
      setJob(event.job);
      if (event.job.video_key && !key) setKey(event.job.video_key);
      if (!isActive(event.job)) void reload(event.job.video_key ?? key);
    } else if ((event.type === "clip" || event.type === "camera") && event.video_key === key) {
      reloadSoon();
    } else if (event.type === "transcript" && event.video_key === key) {
      setTranscript((now) => now + event.text);
    }
  });

  /** Follows a job this screen just started. */
  const follow = useCallback((started: JobView) => {
    setJob(started);
    setProblem(null);
  }, []);

  return { results, job, transcript, problem, setProblem, follow, reload };
}
