// The one upload going on. It is kept above every page, so it carries on while the person looks at another one, the privacy policy and the terms
// among them.

import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { checkVideo, discardUpload, uploadVideo, type UploadStatus } from "../bridge/cloudUpload";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { useServices } from "./services";
import { useSession } from "./session";

export interface Upload {
  file: File;
  status: UploadStatus | null;
  /** Set once it is all there: what a job is made from. */
  key: string | null;
  problem: Problem | null;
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
  const { state } = useSession();
  const userId = state.kind === "in" ? state.user.id : null;
  /** With whose account it was started: one person's is never shown to the next. */
  const [started, setUpload] = useState<(Upload & { of: string }) | null>(null);
  const upload = started && started.of === userId ? started : null;
  const running = useRef<AbortController | null>(null);
  const current = useRef<File | null>(null);
  const deps = useMemo(() => ({ api, transport, userId: userId ?? "" }), [api, transport, userId]);

  const start = useCallback(
    (file: File) => {
      if (userId === null) return;
      running.current?.abort();
      const controller = new AbortController();
      running.current = controller;
      current.current = file;
      const wrong = checkVideo(file);
      setUpload({ file, status: null, key: null, problem: wrong ? toProblem(wrong) : null, of: userId });
      if (wrong) return;
      // A stopped upload has nothing more to say.
      const change = (next: Partial<Upload>) => !controller.signal.aborted && setUpload((now) => now && { ...now, ...next });
      uploadVideo(file, deps, { signal: controller.signal, onStatus: (status) => change({ status }) }).then(
        ({ key }) => change({ key }),
        (thrown) => change({ problem: toProblem(thrown) }),
      );
    },
    [deps, userId],
  );

  // Signing out stops the sending; what was sent is kept for the next time.
  useEffect(
    () => () => {
      running.current?.abort();
      current.current = null;
      setUpload(null);
    },
    [userId],
  );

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
