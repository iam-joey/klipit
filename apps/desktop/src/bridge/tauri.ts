import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { toProblem } from "../lib/problem";
import { commandMethods } from "./commands";
import type { Bridge, ChatMessage, EngineEvent, Screen } from "./types";

/** One request to the engine. Whatever goes wrong comes back as a Problem. */
async function ask<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (thrown) {
    throw toProblem(thrown);
  }
}

export const tauriBridge: Bridge = {
  ...commandMethods(ask),
  async saveCover(key, clip, suggestedName) {
    const chosen = await save({ title: "Save the cover", defaultPath: suggestedName, filters: [{ name: "Picture", extensions: ["jpg"] }] });
    if (!chosen) return false;
    await ask("save_cover", { key, clip, dest: chosen });
    return true;
  },
  assetUrl: (path) => convertFileSrc(path),
  async chooseFile() {
    const chosen = await open({ multiple: false, title: "Choose a video", filters: [{ name: "Video", extensions: ["mp4", "mov", "m4v", "mkv", "webm", "avi", "mp3", "m4a", "wav"] }] });
    return typeof chosen === "string" ? chosen : null;
  },
  async chooseSubtitles() {
    const chosen = await open({ multiple: false, title: "Choose a subtitle file", filters: [{ name: "Subtitles", extensions: ["srt", "vtt"] }] });
    return typeof chosen === "string" ? chosen : null;
  },
  onFileDrop: (listener) => getCurrentWebview().onDragDropEvent((event) => {
    if (event.payload.type === "drop" && event.payload.paths[0]) listener(event.payload.paths[0]);
  }),
  async chooseImage() {
    const chosen = await open({ multiple: false, title: "Choose a picture", filters: [{ name: "Picture", extensions: ["png", "jpg", "jpeg", "webp"] }] });
    return typeof chosen === "string" ? chosen : null;
  },
  async showPicture(path) {
    await ask("allow_picture", { path });
    return convertFileSrc(path);
  },
  async chooseFolder(start) {
    const chosen = await open({ directory: true, multiple: false, defaultPath: start ?? undefined, title: "Choose a folder" });
    return typeof chosen === "string" ? chosen : null;
  },
  onEvent: (listener) => listen<EngineEvent>("engine", (message) => listener(message.payload)),
  onNavigate: (listener) => listen<Screen>("navigate", (message) => listener(message.payload)),
  onChat: (listener) => listen<ChatMessage>("chat", (message) => listener(message.payload)),
};
