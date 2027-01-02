// The files being uploaded: one, or several takes that will be joined in the order shown. They are kept above every page, so they carry on while
// the person looks at another one, the privacy policy and the terms among them. They go one at a time, and one that fails holds up no other.

import { createContext, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { checkVideo, discardUpload, uploadVideo, type UploadStatus } from "../bridge/cloudUpload";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { useServices } from "./services";
import { useSession } from "./session";

/** The most files joined into one video (`crates/engine/limits.json`, `mostTakes`). */
export const MOST_FILES = 10;

export interface Upload {
  id: number;
  file: File;
  /** Chosen where more takes can be added, so the server keeps it even if it has no sound: a second file may only come later. */
  joinable: boolean;
  status: UploadStatus | null;
  /** Set once it is all there: what a job is made from. */
  key: string | null;
  problem: Problem | null;
}

interface Uploads {
  /** In the order they will be joined. */
  uploads: Upload[];
  /**
   * Adds files, up to `most` in all, in the order of their names (take 2 before take 10) unless the person has arranged the
   * list. Returns how many did not fit. One that is there already is not added again.
   */
  add(files: File[], most: number): number;
  /** After a failure: goes on from what was sent. */
  resume(id: number): void;
  /** Stops it, throws away what was sent and takes it off the list. */
  cancel(id: number): void;
  /** Puts it at place `to` (from 0). */
  move(id: number, to: number): void;
  /** A job was made from them; they are the job's now. */
  used(): void;
}

const Context = createContext<Uploads | null>(null);

const byName = (a: Upload, b: Upload) => a.file.name.localeCompare(b.file.name, undefined, { numeric: true, sensitivity: "base" });
const sameFile = (a: File, b: File) => a.name === b.name && a.size === b.size && a.lastModified === b.lastModified;
const waiting = (upload: Upload) => !upload.key && !upload.problem;

interface List {
  /** With whose account they were added: one person's are never shown to the next. */
  of: string;
  uploads: Upload[];
  /** The person has put them in an order of their own. */
  arranged: boolean;
}

const NONE: Upload[] = [];

export function UploadProvider({ children }: { children: ReactNode }) {
  const { api, transport } = useServices();
  const { state } = useSession();
  const userId = state.kind === "in" ? state.user.id : null;
  const [list, setList] = useState<List | null>(null);
  const mine = list && list.of === userId ? list : null;
  const uploads = mine?.uploads ?? NONE;
  /** The one being sent. */
  const running = useRef<{ id: number; stop: AbortController } | null>(null);
  const ids = useRef(0);
  const deps = useMemo(() => ({ api, transport, userId: userId ?? "" }), [api, transport, userId]);

  useEffect(() => {
    const now = running.current;
    if (now && uploads.some((upload) => upload.id === now.id && waiting(upload))) return;
    running.current = null;
    const next = uploads.find(waiting);
    if (!next) return;
    const stop = new AbortController();
    running.current = { id: next.id, stop };
    // A stopped upload has nothing more to say.
    const change = (patch: Partial<Upload>) =>
      !stop.signal.aborted && setList((all) => all && { ...all, uploads: all.uploads.map((upload) => (upload.id === next.id ? { ...upload, ...patch } : upload)) });
    uploadVideo(next.file, deps, { signal: stop.signal, take: uploads.length > 1, silentOk: next.joinable, onStatus: (status) => change({ status }) }).then(
      ({ key }) => change({ key }),
      (thrown) => change({ problem: toProblem(thrown) }),
    );
  }, [uploads, deps]);

  // Signing out stops the sending; what was sent is kept for the next time.
  useEffect(
    () => () => {
      running.current?.stop.abort();
      running.current = null;
      setList(null);
    },
    [userId],
  );

  const sending = uploads.some(waiting);
  useEffect(() => {
    if (!sending) return;
    const warn = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", warn);
    return () => window.removeEventListener("beforeunload", warn);
  }, [sending]);

  const value = useMemo<Uploads>(() => {
    const stop = (id: number) => {
      if (running.current?.id !== id) return;
      running.current.stop.abort();
      running.current = null;
    };
    const change = (next: (uploads: Upload[]) => Upload[], arranged?: boolean) =>
      setList((all) => {
        if (!all) return all;
        const changed = next(all.uploads);
        return changed.length ? { ...all, uploads: changed, arranged: arranged ?? all.arranged } : null;
      });
    return {
      uploads,
      add: (files, most) => {
        if (userId === null) return 0;
        const fresh = files.filter((file, at) => !uploads.some((upload) => sameFile(upload.file, file)) && files.findIndex((other) => sameFile(other, file)) === at);
        const added = fresh
          .map((file): Upload => {
            const wrong = checkVideo(file);
            return { id: ++ids.current, file, joinable: most > 1, status: null, key: null, problem: wrong ? toProblem(wrong) : null };
          })
          .sort(byName)
          .slice(0, Math.max(0, most - uploads.length));
        if (added.length) {
          const arranged = mine?.arranged ?? false;
          const all = [...uploads, ...added];
          setList({ of: userId, uploads: arranged ? all : all.sort(byName), arranged });
        }
        return fresh.length - added.length;
      },
      resume: (id) => change((all) => all.map((upload) => (upload.id === id ? { ...upload, status: null, problem: null } : upload))),
      cancel: (id) => {
        const upload = uploads.find((one) => one.id === id);
        stop(id);
        change((all) => all.filter((one) => one.id !== id));
        if (upload) void discardUpload(upload.file, deps);
      },
      move: (id, to) =>
        change((all) => {
          const upload = all.find((one) => one.id === id);
          if (!upload) return all;
          const rest = all.filter((one) => one !== upload);
          rest.splice(Math.max(0, Math.min(to, rest.length)), 0, upload);
          return rest;
        }, true),
      used: () => {
        running.current?.stop.abort();
        running.current = null;
        setList(null);
      },
    };
  }, [uploads, mine, userId, deps]);

  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function useUploads(): Uploads {
  const uploads = useContext(Context);
  if (!uploads) throw new Error("useUploads needs an UploadProvider");
  return uploads;
}
