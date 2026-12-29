// The stand-in for the checklist's engine part and for "Send report" (see mock.ts).

import type { Bridge, Health, Problem } from "./types";

const TOOLS = ["node", "ffmpeg", "ffprobe", "whisper-cli", "yt-dlp", "captions"];

/** ?scenario=low_disk (6 GB free) or tools_broken (ffmpeg will not start); anything else is a healthy Mac. */
export function createHealthMock(scenario: string, delay: (ms: number) => Promise<unknown>): Pick<Bridge, "healthCheck" | "sendReport"> {
  const health: Health = {
    disk: scenario === "low_disk" ? { free_gb: 6.2, low: true } : { free_gb: 214.6, low: false },
    tools: TOOLS.map((name) => ({ name, ok: !(scenario === "tools_broken" && name === "ffmpeg"), version: name === "captions" ? "" : "1.0" })),
  };
  return {
    async healthCheck() {
      await delay(500);
      return health;
    },
    async sendReport() {
      await delay(900);
      if (scenario === "report_fails") throw { code: "no_space", message: "This Mac's disk is full.", fix: "Free some space (empty the Trash, delete big files), then try again.", subject: null, detail: null } satisfies Problem;
      return { path: "/Users/you/.clipkit/reports/Clipkit report 2026-11-26.zip", how: "saved" };
    },
  };
}
