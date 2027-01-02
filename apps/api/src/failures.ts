// Why a video could not be made into clips, in our own words. The engine sends a code; what else it writes is not shown.
import { Problem } from "./http";

/**
 * Who a failure is put on:
 * - "video": the video, the link or the balance. It raises no alert.
 * - "ours": our service or set-up, which no video brings about. It raises alerts, and is not one of the unpaid jobs a
 *   person gets only so many of a day (jobs.ts).
 * - "either": it may be our fault, but a video can bring it about. It raises alerts and counts among those unpaid jobs.
 */
type Blame = "video" | "ours" | "either";

const OUR_SIDE: [Blame, string, string] = ["ours", "Clipkit had a problem on its side.", "Try again later."];
const PART_WAY: [Blame, string, string] = ["ours", "A download or upload stopped part-way.", "Try again in a few minutes."];
const NOT_PUT_TOGETHER: [Blame, string, string] = ["either", "The clips could not be put together.", "Try again, or try another video."];

/** One entry for every code the engine can send (test/failures.test.ts). */
const FAILURES: Record<string, [Blame, string, string]> = {
  // A file the engine wrote itself was not right (crates/step): nothing is wrong with the video, and nothing is charged for
  // what was not delivered.
  our_fault: ["ours", "Something went wrong on our side.", "You were not charged. Try it again."],
  blocked: ["ours", "YouTube did not let us fetch that video.", "Upload the file instead."],
  private: ["video", "That video is private.", "Upload the file instead."],
  subscribers_only: ["video", "That video is for subscribers only.", "Upload the file instead."],
  age_restricted: ["video", "That video is age-restricted.", "Upload the file instead."],
  geo_blocked: ["video", "That video is not available where we fetch it from.", "Upload the file instead."],
  live_stream: ["video", "That stream is still live.", "Try again when it has ended."],
  not_found: ["video", "That video was not found.", "Check the link."],
  not_a_video: ["video", "That is not a video we can read.", "Try another file or link."],
  bad_file: ["video", "That file could not be read.", "Export it again as MP4."],
  cut_short: ["video", "That video has little or no picture for us to work with.", "Export it again as MP4 and upload that file."],
  bad_input: ["either", "That video or link could not be used.", "Check it, or try another video."],
  too_long: ["video", "That video is longer than Clipkit takes.", "Use a shorter video, or a part of it."],
  // A faceless video (docs/phase3-faceless.md, "Safety").
  not_allowed: ["video", "We cannot make a video from that.", "Leave out real people, brands, adult content and violence, and try again."],
  draft_dropped: ["either", "We could not use the script that was written. You were not charged.", "Try again, or word the idea differently."],
  no_speech: ["video", "No speech was found in this video.", "Try a video where people talk."],
  no_facecam: ["video", "No streamer camera could be found in this video.", "Try another video."],
  no_transcript: ["either", "The speech could not be written down.", "Try again, or try another video."],
  no_picks: ["either", "No clips worth posting were found.", "Try a longer video."],
  no_layouts: NOT_PUT_TOGETHER,
  no_captions: NOT_PUT_TOGETHER,
  too_long_for_credits: ["video", "This video is longer than your credits pay for.", "Use a shorter video, or add credits."],
  out_of_credits: ["video", "Your credits, or today's limit, ran out.", "Add credits, or try again tomorrow."],
  // Never "try again": the same video would cost us the same again.
  spend_limit: ["either", "This video needed more AI work than one video may use, so we stopped.", "Use a shorter video. You pay only for clips you got."],
  refused: ["either", "A service we rely on would not work on this video.", "Try another video."],
  bad_reply: ["either", "The AI gave an answer we could not use.", "Try again in a few minutes."],
  took_too_long: ["either", "This video took too long to process.", "Try a shorter one."],
  crashed: ["either", "Our machine stopped while working on this video.", "Try again, or try a shorter video."],
  out_of_memory: ["either", "This video needed more memory than our machine has.", "Try a shorter video, or a smaller file."],
  service_down: ["ours", "A service we rely on did not answer.", "Try again in a few minutes."],
  busy: ["ours", "A service we rely on is too busy right now.", "Try again in a few minutes."],
  no_internet: PART_WAY,
  interrupted: PART_WAY,
  no_space: ["ours", "We ran out of room while working on this video.", "Try again in a few minutes."],
  key_refused: OUR_SIDE,
  no_credit: OUR_SIDE,
  no_key: OUR_SIDE,
  not_signed_in: OUR_SIDE,
  no_speech_source: OUR_SIDE,
  not_downloaded: OUR_SIDE,
  not_installed: OUR_SIDE,
  // The picking failed after some clips were made: those are kept and paid for, the rest of the hold is given back.
  partial: ["either", "Only some of the clips could be made.", "You paid only for the ones you got."],
  cancelled: ["ours", "The work on this video was stopped.", "Start it again if you still want the clips."],
  // The catch-all: nothing says that no video brings it about.
  unexpected: ["either", "Something went wrong on our side.", "Try again."],
};

const blamed = (blame: Blame) => Object.keys(FAILURES).filter((code) => FAILURES[code]![0] === blame);

/** Failures that come from the video or the balance, not from a fault of ours: they raise no alert. */
export const NOT_OUR_FAULT = blamed("video");

/** Failures no video brings about: they do not count among a person's unpaid jobs. */
export const OURS_ALONE = blamed("ours");

/** No new work for the engine: the pause switch, or the day's cost cap. */
export const paused = () => new Problem(503, "busy", "Clipkit is not taking new videos right now.", "Try again later.");

/** Whose doing a failure is, in words. A code we do not know could be either. */
export function blameWords(code: string): "The video" | "Our side" | "Either" {
  const blame = Object.hasOwn(FAILURES, code) ? FAILURES[code]![0] : "either";
  return blame === "video" ? "The video" : blame === "ours" ? "Our side" : "Either";
}

export function failureWords(code: string): { code: string; message: string; fix: string } {
  const known = Object.hasOwn(FAILURES, code) ? FAILURES[code] : undefined;
  const [, message, fix] = known ?? ["either", "This video could not be processed.", "Try again, or try another video."];
  return { code: known ? code : "job_failed", message, fix };
}

export function failureProblem(status: number, code: string): Problem {
  const words = failureWords(code);
  return new Problem(status, words.code, words.message, words.fix);
}
