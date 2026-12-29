// A job as the engine reports it, for tests that need one in a state the mock does not reach.

import type { JobView, StepId, StepView } from "./bridge/types";

const LABELS: Record<StepId, string> = { download: "Download the video", transcript: "Write the transcript", picking: "Pick the best moments", rendering: "Make the clips" };
const ORDER: StepId[] = ["download", "transcript", "picking", "rendering"];

/** `done` is how many of the four steps are finished; the next one is "running" unless `idle`, and the rest wait. */
export function steps(done: number, idle = false): StepView[] {
  return ORDER.map((id, index) => ({ id, label: LABELS[id], state: index < done ? "done" : index === done && !idle ? "running" : "waiting", fraction: null, minutes_left: null, note: null }));
}

export function jobView(patch: Partial<JobView> = {}): JobView {
  return { id: 1, kind: "find", video_key: null, title: "https://youtu.be/abc", state: "running", steps: steps(0), note: null, problem: null, clips_done: 0, clips_total: null, results_ready: false, waiting: null, started_at: 0, finished_at: null, ...patch };
}
