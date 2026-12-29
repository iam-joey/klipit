import type { Problem } from "../bridge/types";
import { has } from "./cloud";

/** What the person can press to put a problem right. The words of the problem are the engine's; this says which buttons go with it. */
export type Fix =
  /** Start the same thing again: the connection, the service or the disk was the trouble, not the video. */
  | "retry"
  /** Open Setup, where the key, the model or the program is put right. */
  | "setup"
  /** Sign in to Claude Code or Codex in a terminal on the server's machine. */
  | "sign_in"
  /** Use a video file instead of the link. */
  | "file";

const RETRY = new Set(["interrupted", "took_too_long", "no_internet", "service_down", "busy", "no_space", "unexpected", "bad_reply", "refused"]);
const FILE = new Set(["blocked", "age_restricted", "private", "subscribers_only", "geo_blocked", "not_found"]);
const SETUP = new Set(["no_key", "key_refused", "no_credit", "no_speech_source", "not_downloaded"]);
/** The thinking programs, whose sign-in is theirs: not a program that ships inside the app. */
const THINKING = new Set(["claude", "codex"]);

/** The buttons that go with `problem`, best first. */
export function fixesFor(problem: Problem): Fix[] {
  const { code, subject } = problem;
  const fixes: Fix[] = [];
  if (code === "not_signed_in") fixes.push("sign_in", "retry");
  else if (SETUP.has(code) || (code === "not_installed" && subject !== null && THINKING.has(subject))) fixes.push("setup", ...(code === "no_credit" ? (["retry"] as Fix[]) : []));
  else if (RETRY.has(code)) fixes.push("retry");
  // A site turning downloads away for a while can be waited out, or skipped with a file.
  if (FILE.has(code) || (code === "busy" && subject === null)) fixes.push("file");
  // Clipkit Cloud: the keys and the sign-ins are the operator's, so the person has nothing to set up or sign in to.
  return fixes.filter((fix) => (fix !== "setup" || has("aiSetup")) && (fix !== "sign_in" || has("toolSignIn")));
}

/** Whether "Send report" belongs under the problem: not when the person only has to type or choose something else. */
export const reportable = (problem: Problem): boolean => !["bad_input", "cancelled", "no_speech", "not_a_video"].includes(problem.code);

/** The label of the Setup button for a problem: "Add key" for a missing key, "Open setup" otherwise. */
export function setupLabel(problem: Problem): string {
  switch (problem.code) {
    case "no_key":
      return "Add key";
    case "key_refused":
      return "Check key";
    case "no_credit":
      return "Open setup";
    case "not_downloaded":
    case "no_speech_source":
      return "Set up speech";
    default:
      return "Open setup";
  }
}
