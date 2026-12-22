import { askPath } from "../lib/askPath";
import { fileUrl } from "../lib/platform";
import { toProblem } from "../lib/problem";
import { authHeaders, notifyUnauthorized } from "../lib/token";
import { chooseAndUpload, listenForDrops } from "../lib/upload";
import { commandMethods, type Ask } from "./commands";
import { createEventHub, type HubOptions } from "./events";
import type { Bridge, ChatMessage, EngineEvent, Problem, Screen } from "./types";

const VIDEO = ".mp4,.mov,.m4v,.mkv,.webm,.avi,.mp3,.m4a,.wav";

const unreachable = (detail: string): Problem => ({
  code: "server_unreachable",
  message: "Cannot reach the Clipkit server.",
  fix: "Check that it is running, then try again.",
  subject: null,
  detail,
});

/** Reads a response's body as JSON; an empty body is null. */
async function bodyOf(response: Response): Promise<unknown> {
  const text = await response.text();
  if (!text) return null;
  try {
    return JSON.parse(text);
  } catch {
    return text;
  }
}

/** One request to the engine over HTTP. Whatever goes wrong comes back as a Problem, the same shape the desktop app gets. */
export const ask: Ask = async <T>(command: string, args?: Record<string, unknown>): Promise<T> => {
  let response: Response;
  try {
    response = await fetch(`/api/cmd/${command}`, {
      method: "POST",
      headers: { "Content-Type": "application/json", ...authHeaders() },
      body: JSON.stringify(args ?? {}),
    });
  } catch (thrown) {
    throw unreachable(thrown instanceof Error ? thrown.message : String(thrown));
  }
  if (response.status === 401) {
    notifyUnauthorized();
    throw { code: "unauthorized", message: "The server needs your Clipkit token.", fix: "Paste it and try again.", subject: null, detail: null } satisfies Problem;
  }
  const body = await bodyOf(response);
  if (!response.ok) {
    if (typeof body === "object" && body !== null && "code" in body && "message" in body) throw toProblem(body);
    throw { code: "server_error", message: "The server could not do that.", fix: "Try again. If it keeps happening, press Send report.", subject: null, detail: `HTTP ${response.status}${typeof body === "string" ? `: ${body.slice(0, 300)}` : ""}` } satisfies Problem;
  }
  return body as never;
};

function download(url: string, name: string) {
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  document.body.appendChild(link);
  link.click();
  link.remove();
}

/** Opens a link the server asked for in a new tab; when the browser blocks the pop-up, offers it as a link to click. */
export function openOrOffer(url: string) {
  if (window.open(url, "_blank", "noopener,noreferrer")) return;
  document.getElementById("clipkit-open-link")?.remove();
  const box = document.createElement("div");
  box.id = "clipkit-open-link";
  box.setAttribute("role", "alert");
  box.style.cssText = "position:fixed;left:50%;bottom:24px;transform:translateX(-50%);z-index:9999;background:#222;color:#fff;padding:12px 16px;border-radius:10px;display:flex;gap:12px;align-items:center";
  const link = document.createElement("a");
  link.href = url;
  link.target = "_blank";
  link.rel = "noopener noreferrer";
  link.textContent = "Open the Facebook login";
  link.style.color = "#8ab4ff";
  link.addEventListener("click", () => box.remove());
  const text = document.createElement("span");
  text.textContent = "Your browser blocked a new tab.";
  box.append(text, link);
  document.body.append(box);
}

/** The Bridge for the web app: the same commands as the desktop app over `POST /api/cmd/<name>`, events over one shared server-sent stream, files by `/api/file`. */
export function createHttpBridge(options: HubOptions = {}): Bridge {
  const hub = createEventHub("/api/events", options);
  const subscribe = <T,>(name: string) => (listener: (message: T) => void) => Promise.resolve(hub.listen(name, listener));
  // The server cannot open a browser, so it asks the page to (the Facebook login for Instagram and Boost).
  if (options.create || typeof EventSource !== "undefined") hub.listen("web", (message: { type?: string; url?: string }) => {
    if (message?.type === "open_url" && typeof message.url === "string" && /^https?:\/\//.test(message.url)) openOrOffer(message.url);
  });
  return {
    ...commandMethods(ask),
    // A page in a browser opens a link in a new tab itself, and copies with the browser's clipboard.
    openUrl: async (url) => void window.open(url, "_blank", "noopener,noreferrer"),
    copyText: (text) => navigator.clipboard.writeText(text),
    // The server has no app updates to offer.
    updateStatus: async () => ({ state: "idle" }),
    checkForUpdate: async () => ({ state: "idle" }),
    installUpdate: async () => {},
    async saveCover(key, clip, suggestedName) {
      const file = await ask<string>("make_cover", { key, clip });
      download(fileUrl(file, true), suggestedName);
      return true;
    },
    assetUrl: (path) => fileUrl(path),
    chooseFile: () => chooseAndUpload(VIDEO),
    chooseSubtitles: () => chooseAndUpload(".srt,.vtt"),
    chooseImage: () => chooseAndUpload(".png,.jpg,.jpeg,.webp"),
    onFileDrop: async (listener) => listenForDrops(listener),
    showPicture: async (path) => fileUrl(path),
    chooseFolder: (start) => askPath(start),
    onEvent: subscribe<EngineEvent>("engine"),
    onNavigate: subscribe<Screen>("navigate"),
    onChat: subscribe<ChatMessage>("chat"),
  };
}
