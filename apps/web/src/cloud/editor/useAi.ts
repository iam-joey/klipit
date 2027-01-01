// Asking the AI for a change: working, then a suggestion that is looked at, then applied or discarded. Nothing changes the clip until Apply, which sends
// the suggestion as it came, on the version it was made on.

import { applyPatch, type EditDoc } from "@editdoc/index.ts";
import { useEffect, useRef, useState } from "react";
import { CloudError } from "../../bridge/cloudApi";
import { creditsChanged } from "../credits";
import type { AiSuggestion, Edit, EditsApi } from "./edits";

export type AiState =
  | { at: "idle"; fault?: string }
  | { at: "working" }
  /** `doc` is the clip as it would be, for the screen to show. */
  | { at: "suggested" | "applying"; suggestion: AiSuggestion; doc: EditDoc; instruction: string }
  /** `of` is the edit and `on` the version it was applied on: the note, and its Undo, are for the version that made. */
  | { at: "applied"; summary: string; of: string; on: number };

const CHANGED = "The clip changed while the AI was working. Ask again.";

export function useAi({
  api,
  rev,
  settled,
  send,
}: {
  api: EditsApi;
  /** The version on the screen. */
  rev: number | undefined;
  /** The clip once everything on its way is saved; throws when something cannot be. */
  settled: () => Promise<Edit>;
  /** Sends a suggestion as a change, in its turn, and answers whether that very change was accepted. */
  send: (label: string, suggestion: AiSuggestion) => Promise<boolean>;
}) {
  const [state, setState] = useState<AiState>({ at: "idle" });
  const control = useRef<AbortController | null>(null);
  const editId = useRef("");
  // Leaving the editor, closing the tab or reloading it stops what is being worked on: its answer would have nowhere to be shown.
  useEffect(() => {
    const leave = () => {
      control.current?.abort();
      // (A page kept for the Back button comes back as it was: not working any more.)
      setState((now) => (now.at === "working" ? { at: "idle" } : now));
    };
    window.addEventListener("pagehide", leave);
    return () => {
      window.removeEventListener("pagehide", leave);
      control.current?.abort();
    };
  }, []);

  const drop = (suggestion: AiSuggestion) => {
    if (suggestion.jobId) void api.discardAi?.(editId.current, suggestion.jobId).catch(() => {});
  };

  async function ask(instruction: string) {
    const stop = (control.current = new AbortController());
    const say = (next: AiState) => !stop.signal.aborted && setState(next);
    setState({ at: "working" });
    try {
      const before = await settled();
      // Stopped while the last change was still being saved: nothing is asked.
      if (stop.signal.aborted) return;
      editId.current = before.id;
      const suggestion = await api.aiEdit!(before.id, instruction, stop.signal);
      const now = await settled();
      if (stop.signal.aborted) return drop(suggestion);
      if (now.rev !== suggestion.rev) {
        drop(suggestion);
        return say({ at: "idle", fault: CHANGED });
      }
      const made = applyPatch(now.doc, suggestion.patch, { reorder: true });
      if (!made.ok) {
        drop(suggestion);
        return say({ at: "idle", fault: "The AI's change does not fit this clip. Try saying it another way." });
      }
      say({ at: "suggested", suggestion, doc: made.doc, instruction });
    } catch (error) {
      say({ at: "idle", fault: error instanceof CloudError ? [error.message, error.fix].filter(Boolean).join(" ") : "That did not work. Try again." });
    } finally {
      // Asking holds credits, and an answer charges them.
      creditsChanged();
    }
  }

  async function apply() {
    if (state.at !== "suggested") return;
    const { suggestion, instruction } = state;
    setState({ ...state, at: "applying" });
    const saved = await send(`AI: ${instruction}`.slice(0, 80), suggestion);
    // Not saved: what went wrong is said at the top of the page.
    setState(saved ? { at: "applied", summary: suggestion.summary, of: editId.current, on: suggestion.rev } : { at: "idle" });
  }

  function discard() {
    if (state.at !== "suggested") return;
    drop(state.suggestion);
    setState({ at: "idle" });
  }

  function stop() {
    control.current?.abort();
    setState({ at: "idle" });
  }

  // A suggestion made on a version that is no longer on the screen is not one any more.
  const outdated = state.at === "suggested" && state.suggestion.rev !== rev;
  const shown: AiState = outdated ? { at: "idle", fault: CHANGED } : state;
  return { state: shown, preview: shown.at === "suggested" || shown.at === "applying" ? shown.doc : null, ask, apply, discard, stop };
}
