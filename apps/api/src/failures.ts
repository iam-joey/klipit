// Why a video could not be made into clips, in our own words. The engine sends a code; what else it writes is not shown.
import { Problem } from "./http";

const FAILURES: Record<string, [string, string]> = {
  blocked: ["YouTube did not let us fetch that video.", "Upload the file instead."],
  private: ["That video is private.", "Upload the file instead."],
  subscribers_only: ["That video is for subscribers only.", "Upload the file instead."],
  age_restricted: ["That video is age-restricted.", "Upload the file instead."],
  geo_blocked: ["That video is not available where we fetch it from.", "Upload the file instead."],
  live_stream: ["That stream is still live.", "Try again when it has ended."],
  not_found: ["That video was not found.", "Check the link."],
  not_a_video: ["That is not a video we can read.", "Try another file or link."],
  bad_file: ["That file could not be read.", "Export it again as MP4."],
  no_speech: ["No speech was found in this video.", "Try a video where people talk."],
  no_transcript: ["The speech could not be written down.", "Try again, or try another video."],
  no_picks: ["No clips worth posting were found.", "Try a longer video."],
  too_long_for_credits: ["This video is longer than your credits pay for.", "Use a shorter video, or add credits."],
  took_too_long: ["This video took too long to process.", "Try a shorter one."],
  service_down: ["A service we rely on did not answer.", "Try again in a few minutes."],
};

/** Failures that come from the video or the balance, not from a fault of ours: they raise no alert. */
export const NOT_OUR_FAULT = [
  "private",
  "subscribers_only",
  "age_restricted",
  "geo_blocked",
  "live_stream",
  "not_found",
  "not_a_video",
  "bad_file",
  "no_speech",
  "too_long_for_credits",
];

/** No new work for the engine: the pause switch, or the day's cost cap. */
export const paused = () => new Problem(503, "busy", "Clipkit is not taking new videos right now.", "Try again later.");

export function failureWords(code: string): { code: string; message: string; fix: string } {
  const known = Object.hasOwn(FAILURES, code) ? FAILURES[code] : undefined;
  const [message, fix] = known ?? ["This video could not be processed.", "Try again, or try another video."];
  return { code: known ? code : "job_failed", message, fix };
}

export function failureProblem(status: number, code: string): Problem {
  const words = failureWords(code);
  return new Problem(status, words.code, words.message, words.fix);
}
