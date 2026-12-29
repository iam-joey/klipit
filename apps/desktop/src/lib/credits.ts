import { useEffect, useSyncExternalStore } from "react";
import { isCloud } from "./cloud";

/**
 * The person's credits in Clipkit Cloud: the gateway's `GET /api/credits` (see docs/cloud-foundation.md). One small store that the sidebar,
 * the start button and Settings read; nothing is asked anywhere but in Cloud. 1 credit is 1 US cent of what the person is charged.
 */
export interface CreditLine {
  id: number;
  /** Positive adds credits, negative uses them. */
  delta: number;
  /** signup, grant, ai, speech, render or storage. */
  kind: string;
  job_id: string | null;
  detail: Record<string, unknown> | null;
  created_at: number;
}

export interface CreditsView {
  balance: number;
  /** Set aside for jobs that are running and have not used it yet. */
  held: number;
  daily_cap: number | null;
  history: CreditLine[];
}

let view: CreditsView | null = null;
const listeners = new Set<() => void>();

export const credits = (): CreditsView | null => view;
export const useCreditsView = (): CreditsView | null => useSyncExternalStore((listener) => (listeners.add(listener), () => void listeners.delete(listener)), credits);

/** For tests. */
export function resetCredits(): void {
  view = null;
  listeners.forEach((listener) => listener());
}

/** Asks the gateway again. A failure leaves what is shown as it is. */
export async function refreshCredits(probe: typeof fetch = fetch): Promise<void> {
  if (!isCloud()) return;
  try {
    const response = await probe("/api/credits", { headers: { Accept: "application/json" }, credentials: "same-origin" });
    if (!response.ok) return;
    const body = (await response.json()) as Partial<CreditsView>;
    if (typeof body.balance !== "number") return;
    view = { balance: body.balance, held: body.held ?? 0, daily_cap: body.daily_cap ?? null, history: body.history ?? [] };
    listeners.forEach((listener) => listener());
  } catch {
    /* the next look will do */
  }
}

/** Keeps the store fresh while a screen that shows it is open. */
export function useCredits(everyMs = 10_000): CreditsView | null {
  useEffect(() => {
    void refreshCredits();
    const timer = setInterval(() => void refreshCredits(), everyMs);
    return () => clearInterval(timer);
  }, [everyMs]);
  return useCreditsView();
}

/** "12 credits", "1 credit". */
export const creditsText = (count: number): string => `${count.toLocaleString("en-US")} ${count === 1 ? "credit" : "credits"}`;

/** What a line of the history says, in plain words. */
export function lineText(line: CreditLine): string {
  switch (line.kind) {
    case "signup":
      return "Welcome credits";
    case "grant":
      return typeof line.detail?.note === "string" && line.detail.note ? `Credits added: ${line.detail.note}` : "Credits added";
    case "ai":
      return "Finding and writing";
    case "speech":
      return "Listening to the video";
    case "render":
      return "Making clips";
    case "storage":
      return "Storage";
    default:
      return line.kind;
  }
}
