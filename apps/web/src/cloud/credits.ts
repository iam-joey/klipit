// The balance shown in the sidebar and on the account page: asked when a page opens and whenever a job changes it.

import { useEffect, useState } from "react";
import type { Credits } from "../bridge/cloudApi";
import { useServices } from "./services";

const listeners = new Set<() => void>();
/** Call after anything that spends or returns credits. */
export const creditsChanged = () => listeners.forEach((listener) => listener());

export function useCreditBalance(): Credits | null {
  const { api } = useServices();
  const [credits, setCredits] = useState<Credits | null>(null);
  useEffect(() => {
    let gone = false;
    // A balance that cannot be read is left as it was; the page's own requests say what is wrong.
    const load = () => void api.credits().then((next) => !gone && setCredits(next), () => {});
    load();
    listeners.add(load);
    return () => {
      gone = true;
      listeners.delete(load);
    };
  }, [api]);
  return credits;
}

/** What credits buy of "Edit my video", which costs 120 for each 10 minutes of recording (apps/api, pricing.ts); null when not even a minute. */
export function editMinutes(credits: number): string | null {
  const minutes = Math.floor(credits / 12);
  return minutes >= 1 ? `about ${minutes} ${minutes === 1 ? "minute" : "minutes"} of “Edit my video”` : null;
}
