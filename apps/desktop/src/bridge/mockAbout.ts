// The stand-in for the About part of the engine: the version, the licences, the stats and the updates (see mock.ts).

import type { About, Bridge, EngineEvent, Licences, UpdateStatus } from "./types";

const about: About = { name: "Clipkit", version: "0.1.0" };

const licences: Licences = {
  intro: "Clipkit ships with the programs below inside the app so that nothing has to be installed on the Mac. Clipkit runs each of them as a separate program; it is not linked with any of them.",
  notices: [
    { name: "FFmpeg 9.1 (ffmpeg and ffprobe)", licence: "GNU General Public Licence, version 3 (this is a GPL build, with libx264, libx265 and other GPL parts)", details: "Licence text: licenses/ffmpeg-COPYING.GPLv3.txt\nSource code: https://ffmpeg.org/releases/ffmpeg-9.1.tar.xz" },
    { name: "whisper.cpp 1.9.5 and ggml (whisper-cli)", licence: "MIT", details: "Source: https://github.com/ggml-org/whisper.cpp\nThe speech model is not part of Clipkit: it is downloaded on first use." },
    { name: "Node.js 26.13.1 (node)", licence: "MIT, with the licences of the libraries inside it (V8, OpenSSL, ICU and others)", details: "Source: https://github.com/nodejs/node" },
    { name: "yt-dlp 2026.10.26 (yt-dlp)", licence: "The Unlicense (public domain)", details: "Source: https://github.com/yt-dlp/yt-dlp" },
    { name: "Certificate authorities (tools/cacert.pem)", licence: "MPL-2.0", details: "Mozilla's list of trusted certificate authorities, as published by curl." },
    { name: "Caption drawing program (captions/)", licence: "MIT and BSD-3-Clause (@napi-rs/canvas and Skia)", details: "https://github.com/Brooooooklyn/canvas" },
    { name: "Caption fonts (captions/fonts)", licence: "SIL Open Font Licence 1.1", details: "Inter, Nunito Sans, League Gothic and Gelasio." },
    { name: "YuNet face model (built into the program)", licence: "MIT", details: "From OpenCV Zoo. https://github.com/opencv/opencv_zoo" },
    { name: "Starter sound effects (built into the program)", licence: "none needed", details: "The seven sounds are made by code, not recorded or taken from anywhere." },
    { name: "Clipkit's own program and its libraries", licence: "MIT and Apache-2.0 (Tauri) and many Rust libraries under the MIT, Apache-2.0 and similar licences", details: "" },
  ],
  texts_folder: "/Applications/Clipkit.app/Contents/Resources/licenses",
};

const STATS = "Clipkit 0.1.0 stats (times and counts only: no video names, links or text)\nMac: macOS 26.1, Apple M2, 16 GB\nJobs: 1 (1 done, 0 failed, 0 stopped)\n";

export function createAboutMock({ ready, say, delay }: { ready: boolean; say: (event: EngineEvent) => void; delay: (ms: number) => Promise<unknown> }): Pick<Bridge, "about" | "licences" | "statsText" | "clearStats" | "copyText" | "updateStatus" | "checkForUpdate" | "installUpdate"> {
  let update: UpdateStatus = ready ? { state: "ready", version: "0.1.1", notes: null } : { state: "idle" };
  const set = (status: UpdateStatus) => {
    update = status;
    say({ type: "update", status });
  };
  return {
    about: async () => about,
    licences: async () => licences,
    statsText: async () => STATS,
    clearStats: async () => {},
    copyText: async (text) => void navigator.clipboard?.writeText(text).catch(() => {}),
    updateStatus: async () => update,
    async checkForUpdate() {
      if (update.state === "ready") return update;
      set({ state: "checking" });
      void delay(900).then(() => set({ state: "up_to_date" }));
      return { state: "checking" };
    },
    installUpdate: async () => {},
  };
}
