// A video goes from the browser straight to R2 in parts (docs/integrations/r2-browser-upload.md): the API gives a presigned link for each part,
// the page sends them a few at a time, and `complete` joins them. It survives a lost connection (parts are retried, offline is waited out) and a
// reload (what is done is kept in localStorage and picked up when the same file is chosen again). What is kept names no file, no account and no
// link: the upload's id and the parts' ETags, under a hash.

import { addSample, type Sample } from "../lib/format";
import { CloudError, type CloudApi, type UploadPlan } from "./cloudApi";

/** The website's own limit, to say no before anything is sent. The API has the last word. */
export const MAX_UPLOAD_BYTES = 5 * 1024 ** 3;
const TYPES: Record<string, string> = { mp4: "video/mp4", m4v: "video/mp4", mov: "video/quicktime", webm: "video/webm", mkv: "video/x-matroska" };
export const VIDEO_ACCEPT = Object.keys(TYPES).map((ext) => `.${ext}`).join(",");

/** The type the API is told, from the name: some systems give an .mkv (or a .mov) no type at all. Only the four types the API takes. */
export const videoType = (file: { name: string }): string | null => TYPES[file.name.split(".").pop()!.toLowerCase()] ?? null;

/** What is wrong with a chosen file, or null. */
export function checkVideo(file: { name: string; size: number; type: string }): CloudError | null {
  if (!videoType(file)) return new CloudError(0, "bad_type", `${file.name} is not a video Clipkit can read.`, "Choose an MP4, MOV, WebM or MKV file.");
  if (file.size === 0) return new CloudError(0, "empty_file", `${file.name} is empty.`, "Choose another file.");
  if (file.size > MAX_UPLOAD_BYTES) return new CloudError(0, "too_big", `${file.name} is bigger than 5 GB.`, "Export it smaller, or paste its YouTube link instead.");
  return null;
}

export interface PartUpload {
  url: string;
  blob: Blob;
  signal: AbortSignal;
  onProgress: (sentBytes: number) => void;
}
/** Sends one part and gives back its ETag. */
export type PartTransport = (part: PartUpload) => Promise<string>;

export class PartError extends Error {
  constructor(
    /** 0 when there was no answer at all (offline, or a refusal R2 sends without CORS headers). */
    readonly status: number,
  ) {
    super(`part upload failed (${status})`);
  }
}

/** XMLHttpRequest rather than fetch: it is the one that says how much has been sent. */
export const xhrTransport: PartTransport = ({ url, blob, signal, onProgress }) =>
  new Promise((resolve, reject) => {
    const request = new XMLHttpRequest();
    const stop = () => request.abort();
    const finish = () => signal.removeEventListener("abort", stop);
    request.open("PUT", url);
    request.upload.onprogress = (event) => onProgress(event.loaded);
    request.onload = () => {
      finish();
      if (request.status < 200 || request.status >= 300) return reject(new PartError(request.status));
      const etag = request.getResponseHeader("ETag");
      if (etag) resolve(etag);
      else reject(new CloudError(request.status, "no_etag", "The upload cannot be finished from this site.", "This is our fault: the storage settings hide part of the answer. Please tell us."));
    };
    request.onerror = () => (finish(), reject(new PartError(0)));
    // A part that stops moving for this long is sent again.
    request.timeout = 10 * 60_000;
    request.ontimeout = () => (finish(), reject(new PartError(0)));
    request.onabort = () => (finish(), reject(signal.reason));
    signal.addEventListener("abort", stop);
    if (signal.aborted) return reject(signal.reason);
    request.send(blob);
  });

export interface UploadStatus {
  /** `waiting`: the connection dropped; it goes on by itself. */
  phase: "preparing" | "uploading" | "waiting" | "finishing";
  sent: number;
  total: number;
  secondsLeft: number | null;
}

export interface UploadDeps {
  api: CloudApi;
  transport: PartTransport;
  /** Whose upload it is: one account never resumes another's. */
  userId: string;
  storage?: Pick<Storage, "getItem" | "setItem" | "removeItem">;
  now?: () => number;
  /** How long to wait before trying again; 1 s, 2 s, 4 s… up to 30 s. */
  retryDelayMs?: number;
}

/** An upload under way. A resumed one has no `key` and no links until the API is asked for them. */
interface Saved extends UploadPlan {
  done: Record<string, string>;
}

/** The server no longer takes these links: start a new upload. */
class Gone extends Error {}

const AT_ONCE = 3;
const TRIES = 7;
const PREFIX = "clipkit.upload.";

/** Counts sign-outs: an upload begun before one keeps nothing more. */
let forgotten = 0;

/** Removes what was kept of every upload, when the person signs out or deletes the account. */
export function forgetUploads(storage?: Pick<Storage, "length" | "key" | "removeItem">): void {
  forgotten++;
  try {
    const kept = storage ?? localStorage;
    for (let i = kept.length - 1; i >= 0; i--) {
      const key = kept.key(i);
      if (key?.startsWith(PREFIX)) kept.removeItem(key);
    }
  } catch {
    /* a browser that keeps nothing has nothing to forget */
  }
}

/** Where one account's upload of one file is kept: a hash, so that neither can be read from it. */
async function storageKey(userId: string, file: File): Promise<string> {
  const name = new TextEncoder().encode([userId, file.size, file.lastModified, file.name].join("\n"));
  const hash = new Uint8Array(await crypto.subtle.digest("SHA-256", name));
  return PREFIX + Array.from(hash, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

type Kept = Pick<Saved, "uploadId" | "partSize" | "done">;

function read(deps: UploadDeps, key: string): Saved | null {
  try {
    const kept = JSON.parse((deps.storage ?? localStorage).getItem(key) ?? "null") as Kept | null;
    return kept?.uploadId && kept.partSize > 0 && kept.done ? { uploadId: kept.uploadId, partSize: kept.partSize, done: kept.done, key: "", parts: [] } : null;
  } catch {
    return null;
  }
}
function write(deps: UploadDeps, key: string, saved: Saved | null, since = forgotten) {
  try {
    const storage = deps.storage ?? localStorage;
    if (!saved) storage.removeItem(key);
    else if (since === forgotten) storage.setItem(key, JSON.stringify({ uploadId: saved.uploadId, partSize: saved.partSize, done: saved.done } satisfies Kept));
  } catch {
    /* a browser that keeps nothing only loses resume after a reload */
  }
}

/** A presigned URL says itself when it stops working. */
export function expired(url: string, now: number): boolean {
  const query = new URLSearchParams(url.split("?")[1] ?? "");
  const date = /^(\d{4})(\d\d)(\d\d)T(\d\d)(\d\d)(\d\d)Z$/.exec(query.get("X-Amz-Date") ?? "");
  const lasts = Number(query.get("X-Amz-Expires"));
  if (!date || !lasts) return false;
  const [, y, mo, d, h, mi, s] = date.map(Number);
  return now > Date.UTC(y, mo - 1, d, h, mi, s) + (lasts - 60) * 1000;
}

/** Forgets a file's half-done upload, here and on the server (Cancel). */
export async function discardUpload(file: File, deps: UploadDeps): Promise<void> {
  const key = await storageKey(deps.userId, file);
  const saved = read(deps, key);
  write(deps, key, null);
  if (saved) await deps.api.abortUpload(saved.uploadId).catch(() => {});
}

const sleep = (ms: number, signal: AbortSignal) =>
  new Promise<void>((resolve, reject) => {
    if (signal.aborted) return reject(signal.reason);
    const done = () => {
      clearTimeout(timer);
      signal.removeEventListener("abort", stop);
      window.removeEventListener("online", done);
      resolve();
    };
    const stop = () => {
      clearTimeout(timer);
      window.removeEventListener("online", done);
      reject(signal.reason);
    };
    const timer = setTimeout(done, ms);
    // Back online is worth trying at once.
    window.addEventListener("online", done);
    signal.addEventListener("abort", stop);
  });

export async function uploadVideo(file: File, deps: UploadDeps, { signal, onStatus, take, silentOk }: { signal: AbortSignal; onStatus: (status: UploadStatus) => void; /** One of several files to be joined. */ take?: boolean; /** Kept even with no sound: more files may be joined to it. */ silentOk?: boolean }): Promise<{ uploadId: string; key: string }> {
  const wrong = checkVideo(file);
  if (wrong) throw wrong;
  const base = deps.retryDelayMs ?? 1000;

  const since = forgotten;
  const kept = await storageKey(deps.userId, file);

  for (let attempt = 0; ; attempt++) {
    let saved = read(deps, kept);
    const resumed = saved !== null;
    if (!saved) {
      onStatus({ phase: "preparing", sent: 0, total: file.size, secondsLeft: null });
      saved = { ...(await deps.api.createUpload({ name: file.name, size: file.size, type: videoType(file)!, ...(take && { take: true }), ...(silentOk && { silentOk: true }) })), done: {} };
      // Cancel was pressed while the answer was on its way: nothing is kept of it, so the server is told now.
      if (signal.aborted) await deps.api.abortUpload(saved.uploadId).catch(() => {});
      signal.throwIfAborted();
      write(deps, kept, saved, since);
    }
    const upload = saved;
    try {
      await send(file, upload, deps, signal, onStatus, base, () => write(deps, kept, upload, since));
      write(deps, kept, null);
      return { uploadId: upload.uploadId, key: upload.key };
    } catch (thrown) {
      const gone = thrown instanceof Gone || (thrown instanceof CloudError && thrown.status === 404);
      // What arrived was refused (not a video, not the size announced): the server has thrown it away.
      if (thrown instanceof CloudError && thrown.status === 400) write(deps, kept, null);
      if (!gone) throw thrown;
      await discardUpload(file, deps);
      if (attempt > 0 || !resumed) throw new CloudError(0, "upload_failed", "The upload was refused.", "Try again in a minute.");
    }
  }
}

/** Every part that is left, a few at a time, then `complete`. */
async function send(file: File, saved: Saved, deps: UploadDeps, outer: AbortSignal, onStatus: (status: UploadStatus) => void, base: number, keep: () => void) {
  const now = deps.now ?? Date.now;
  const sizeOf = (n: number) => Math.min(saved.partSize, file.size - (n - 1) * saved.partSize);
  let done = Object.keys(saved.done).reduce((sum, n) => sum + sizeOf(Number(n)), 0);
  const inFlight = new Map<number, number>();
  let samples: Sample[] = [];
  let waiting = 0;

  const report = (phase?: UploadStatus["phase"]) => {
    const sent = Math.min(file.size, done + [...inFlight.values()].reduce((a, b) => a + b, 0));
    samples = addSample(samples, { at: now(), done: sent });
    const [first, last] = [samples[0], samples[samples.length - 1]];
    const seconds = (last.at - first.at) / 1000;
    const rate = seconds >= 1 ? (last.done - first.done) / seconds : 0;
    onStatus({ phase: phase ?? (waiting > 0 ? "waiting" : "uploading"), sent, total: file.size, secondsLeft: rate > 0 ? Math.ceil((file.size - sent) / rate) : null });
  };

  // One part failing for good stops the others.
  const stop = new AbortController();
  const signal = AbortSignal.any([outer, stop.signal]);

  /** Runs `work` until it works: waits out being offline, and gives up after enough tries while online. */
  async function patiently<T>(work: () => Promise<T>): Promise<T> {
    let failures = 0;
    let held = false;
    try {
      for (;;) {
        signal.throwIfAborted();
        try {
          return await work();
        } catch (thrown) {
          signal.throwIfAborted();
          const status = thrown instanceof PartError || thrown instanceof CloudError ? thrown.status : null;
          if (thrown instanceof PartError && (status === 403 || status === 404)) throw new Gone();
          const passing = status === 0 || status === 408 || status === 429 || (status !== null && status >= 500);
          if (!passing || (thrown instanceof CloudError && thrown.code === "no_etag")) throw thrown;
          // While the browser knows it is offline, the tries are not counted.
          failures = navigator.onLine ? failures + 1 : 0;
          if (failures >= TRIES) throw new CloudError(0, "upload_interrupted", "The upload stopped because the connection kept failing.", "Check your internet connection, then press Resume. What was sent is kept.");
          if (!held) {
            held = true;
            waiting++;
          }
          report();
          await sleep(Math.min(base * 2 ** Math.max(0, failures - 1), 30_000), signal);
        }
      }
    } finally {
      if (held) waiting--;
    }
  }

  const urlOf = (n: number) => saved.parts.find((part) => part.n === n)!.url;
  let renewing: Promise<void> | null = null;
  /** Fresh links for the same upload, asked once however many parts want them; what is sent stays sent. */
  const renew = () =>
    (renewing ??= deps.api
      .refreshUpload(saved.uploadId)
      .then((plan) => {
        saved.key = plan.key;
        saved.parts = plan.parts;
      })
      .finally(() => (renewing = null)));

  // A resumed upload: its links are asked for, never kept.
  if (saved.parts.length === 0) {
    try {
      await patiently(renew);
    } catch (thrown) {
      // Already put together, and the answer never arrived: asking again gives the same one.
      if (!(thrown instanceof CloudError && thrown.status === 409)) throw thrown;
      saved.key = (await patiently(() => deps.api.completeUpload(saved.uploadId, []))).key;
      return;
    }
  }

  const left = saved.parts.filter((part) => !saved.done[part.n]).map((part) => part.n);
  report();
  const worker = async () => {
    for (let n = left.shift(); n !== undefined; n = left.shift()) {
      const blob = file.slice((n - 1) * saved.partSize, (n - 1) * saved.partSize + sizeOf(n));
      const etag = await patiently(async () => {
        for (let renewed = false; ; renewed = true) {
          if (expired(urlOf(n), now())) await renew();
          const url = urlOf(n);
          inFlight.set(n, 0);
          try {
            return await deps.transport({ url, blob, signal, onProgress: (sent) => (inFlight.set(n, sent), report()) });
          } catch (thrown) {
            inFlight.delete(n);
            // A link refused, or run out meanwhile (R2 then answers without CORS headers, which looks like no answer at all).
            const refused = thrown instanceof PartError && (thrown.status === 403 || (thrown.status === 0 && expired(url, now())));
            if (renewed || !refused) throw thrown;
            await renew();
          }
        }
      });
      inFlight.delete(n);
      done += sizeOf(n);
      saved.done[n] = etag;
      keep();
      report();
    }
  };
  try {
    await Promise.all(Array.from({ length: AT_ONCE }, worker));
  } catch (thrown) {
    stop.abort();
    throw thrown;
  }
  report("finishing");
  await patiently(() => deps.api.completeUpload(saved.uploadId, saved.parts.map((part) => ({ n: part.n, etag: saved.done[part.n] }))));
}
