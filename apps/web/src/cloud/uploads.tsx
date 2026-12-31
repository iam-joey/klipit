// The one upload going on. It is kept above the pages, so it carries on while the person looks at another one.

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { checkVideo, discardUpload, uploadVideo, type UploadStatus } from "../bridge/cloudUpload";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { useServices } from "./services";
import { useUser } from "./session";

export interface Upload {
  file: File;
  status: UploadStatus | null;
  /** Set once it is all there: what a job is made from. */
  key: string | null;
  /** How long the video runs, when the browser can read it. */
  seconds: number | null;
  problem: Problem | null;
}

/** MP4, MOV and WebM can be read by the browser, which makes the price right; others give null. */
function videoSeconds(file: File): Promise<number | null> {
  if (!URL.createObjectURL) return Promise.resolve(null);
  return new Promise((resolve) => {
    const video = document.createElement("video");
    const url = URL.createObjectURL(file);
    const done = (seconds: number | null) => {
      clearTimeout(timer);
      video.onloadedmetadata = video.onerror = null;
      URL.revokeObjectURL(url);
      resolve(seconds);
    };
    const timer = setTimeout(() => done(null), 10_000);
    video.preload = "metadata";
    video.onloadedmetadata = () => done(Number.isFinite(video.duration) && video.duration > 0 ? Math.ceil(video.duration) : null);
    video.onerror = () => done(null);
    video.src = url;
  });
}

interface Uploads {
  upload: Upload | null;
  start(file: File): void;
  /** After a failure: goes on from what was sent. */
  resume(): void;
  /** Stops it and throws away what was sent. */
  cancel(): void;
  /** A job was made from it; it is the job's now. */
  used(): void;
}

const Context = createContext<Uploads | null>(null);

export function UploadProvider({ children }: { children: ReactNode }) {
  const { api, transport } = useServices();
  const { id: userId } = useUser();
  const [upload, setUpload] = useState<Upload | null>(null);
  const running = useRef<AbortController | null>(null);
  const current = useRef<File | null>(null);
  const deps = useMemo(() => ({ api, transport, userId }), [api, transport, userId]);

  const start = useCallback(
    (file: File) => {
      running.current?.abort();
      const controller = new AbortController();
      running.current = controller;
      current.current = file;
      const wrong = checkVideo(file);
      setUpload({ file, status: null, key: null, seconds: null, problem: wrong ? toProblem(wrong) : null });
      if (wrong) return;
      // A stopped upload has nothing more to say.
      const change = (next: Partial<Upload>) => !controller.signal.aborted && setUpload((now) => now && { ...now, ...next });
      void videoSeconds(file).then((seconds) => change({ seconds }));
      uploadVideo(file, deps, { signal: controller.signal, onStatus: (status) => change({ status }) }).then(
        ({ key }) => change({ key }),
        (thrown) => change({ problem: toProblem(thrown) }),
      );
    },
    [deps],
  );

  // Signing out stops the sending; what was sent is kept for the next time.
  useEffect(() => () => running.current?.abort(), []);

  const sending = upload !== null && !upload.key && !upload.problem;
  useEffect(() => {
    if (!sending) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [sending]);

  const value = useMemo<Uploads>(() => {
    const clear = () => {
      running.current?.abort();
      current.current = null;
      setUpload(null);
    };
    return {
      upload,
      start,
      resume: () => current.current && start(current.current),
      cancel: () => {
        const file = current.current;
        clear();
        if (file) void discardUpload(file, deps);
      },
      used: clear,
    };
  }, [upload, start, deps]);

  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function useUploads(): Uploads {
  const uploads = useContext(Context);
  if (!uploads) throw new Error("useUploads needs an UploadProvider");
  return uploads;
}
