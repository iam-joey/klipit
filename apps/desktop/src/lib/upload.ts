import { useSyncExternalStore } from "react";
import type { Problem } from "../bridge/types";
import { toProblem } from "./problem";
import { authHeaders, notifyUnauthorized } from "./token";

/** What the page shows while a file goes up to the server. */
export interface UploadState {
  name: string;
  /** 0 to 1. */
  fraction: number;
  problem: Problem | null;
}

let state: UploadState | null = null;
const listeners = new Set<() => void>();
const set = (next: UploadState | null) => {
  state = next;
  listeners.forEach((listener) => listener());
};

export function useUpload(): UploadState | null {
  return useSyncExternalStore(
    (listener) => (listeners.add(listener), () => void listeners.delete(listener)),
    () => state,
  );
}

/** Forgets a finished upload's message (the red note after a failure). */
export function clearUpload(): void {
  set(null);
}

const tooBig = (status: number): Problem => ({
  code: "upload_failed",
  message: status === 413 ? "That file is too big for the server to take." : "The file could not be sent to the server.",
  fix: "Try again. If it keeps happening, check the server is running and has room on its disk.",
  subject: null,
  detail: `HTTP ${status}`,
});

/** Sends one file to the server (`POST /api/upload`) and gives back its path there. Progress is shown by `useUpload`. */
export function uploadFile(file: File, makeRequest: () => XMLHttpRequest = () => new XMLHttpRequest()): Promise<string> {
  set({ name: file.name, fraction: 0, problem: null });
  return new Promise((resolve, reject) => {
    const fail = (problem: Problem) => {
      set({ name: file.name, fraction: 0, problem });
      reject(problem);
    };
    const request = makeRequest();
    request.open("POST", "/api/upload");
    for (const [name, value] of Object.entries(authHeaders())) request.setRequestHeader(name, value);
    request.upload.onprogress = (event) => {
      if (event.lengthComputable && event.total > 0) set({ name: file.name, fraction: event.loaded / event.total, problem: null });
    };
    request.onerror = () => fail({ code: "server_unreachable", message: "The file could not be sent: the server cannot be reached.", fix: "Check the server is running, then try again.", subject: null, detail: null });
    request.onload = () => {
      if (request.status === 401) {
        notifyUnauthorized();
        return fail({ code: "unauthorized", message: "The server needs your Clipkit token.", fix: null, subject: null, detail: null });
      }
      if (request.status < 200 || request.status >= 300) {
        try {
          const body = JSON.parse(request.responseText);
          if (body && typeof body === "object" && "code" in body && "message" in body) return fail(toProblem(body));
        } catch {
          /* not a Problem */
        }
        return fail(tooBig(request.status));
      }
      try {
        const { path } = JSON.parse(request.responseText) as { path?: string };
        if (!path) throw new Error("no path");
        set(null);
        resolve(path);
      } catch {
        fail(tooBig(request.status));
      }
    };
    const form = new FormData();
    form.append("file", file);
    request.send(form);
  });
}

/** Opens the browser's file chooser and uploads what was chosen. null when nothing was chosen. */
export function chooseAndUpload(accept: string): Promise<string | null> {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = accept;
    input.onchange = () => {
      const file = input.files?.[0];
      if (!file) return resolve(null);
      uploadFile(file).then(resolve, reject);
    };
    input.oncancel = () => resolve(null);
    input.click();
  });
}

/** Files dropped anywhere on the page are uploaded and handed on. Returns the stop function. */
export function listenForDrops(listener: (path: string) => void): () => void {
  const hasFiles = (event: DragEvent) => event.dataTransfer?.types?.includes("Files");
  const over = (event: DragEvent) => hasFiles(event) && event.preventDefault();
  const drop = (event: DragEvent) => {
    const file = event.dataTransfer?.files?.[0];
    if (!file) return;
    event.preventDefault();
    uploadFile(file).then(listener, () => {});
  };
  window.addEventListener("dragover", over);
  window.addEventListener("drop", drop);
  return () => {
    window.removeEventListener("dragover", over);
    window.removeEventListener("drop", drop);
  };
}
