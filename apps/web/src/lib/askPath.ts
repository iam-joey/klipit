import { useSyncExternalStore } from "react";

/** A question for a folder on the server: the web app has no native folder chooser, so the person types the path. */
export interface PathQuestion {
  start: string | null;
  answer: (path: string | null) => void;
}

let pending: PathQuestion | null = null;
const listeners = new Set<() => void>();
const set = (next: PathQuestion | null) => {
  pending = next;
  listeners.forEach((listener) => listener());
};

/** Asks for a folder path. Resolves with the typed path, or null when the person cancels. */
export function askPath(start: string | null): Promise<string | null> {
  pending?.answer(null);
  return new Promise((resolve) => {
    set({
      start,
      answer: (path) => {
        set(null);
        resolve(path);
      },
    });
  });
}

export function usePathQuestion(): PathQuestion | null {
  return useSyncExternalStore(
    (listener) => (listeners.add(listener), () => void listeners.delete(listener)),
    () => pending,
  );
}
