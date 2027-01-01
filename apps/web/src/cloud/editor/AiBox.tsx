// "Ask for a change": one instruction, "Working…" while it is made, then what it would do (shown in the preview) with Apply and Discard, and Undo once
// it is applied.

import { useState, type FormEvent } from "react";
import { Button, Card, Spinner } from "../../ui";
import type { AiState } from "./useAi";

export function AiBox({ state, editId, rev, onAsk, onStop, onApply, onDiscard, onUndo }: { state: AiState; editId: string; rev: number; onAsk: (instruction: string) => void; onStop: () => void; onApply: () => void; onDiscard: () => void; /** Takes back the change that made version `rev`, and no other. */ onUndo: (rev: number) => void }) {
  const [instruction, setInstruction] = useState("");
  const reviewing = state.at === "suggested" || state.at === "applying";
  const free = !reviewing && state.at !== "working";

  function ask(event: FormEvent) {
    event.preventDefault();
    if (free && instruction.trim()) onAsk(instruction.trim());
  }

  return (
    <Card>
      <form className="stack" onSubmit={ask}>
        <h2>Ask for a change</h2>
        <p className="muted small">Say it in your own words. You see what would change before anything does.</p>
        <textarea
          className="field"
          rows={2}
          aria-label="What should the AI change?"
          placeholder="For example: remove the ums"
          maxLength={500}
          readOnly={!free}
          value={instruction}
          onChange={(event) => setInstruction(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) ask(event);
          }}
        />
        {free ? (
          <div className="row">
            <Button type="submit" variant="primary" disabled={!instruction.trim()}>
              Ask
            </Button>
          </div>
        ) : null}
        {state.at === "working" ? (
          <div className="row spread">
            <span className="row" role="status">
              <Spinner /> Working…
            </span>
            <Button type="button" onClick={onStop}>
              Stop
            </Button>
          </div>
        ) : null}
        {state.at === "suggested" || state.at === "applying" ? (
          <div className="notice stack" role="status">
            <span>Suggestion: {state.suggestion.summary}</span>
            <div className="row">
              <Button
                type="button"
                variant="primary"
                busy={state.at === "applying"}
                onClick={() => {
                  setInstruction("");
                  onApply();
                }}
              >
                Apply
              </Button>
              <Button type="button" disabled={state.at === "applying"} onClick={onDiscard}>
                Discard
              </Button>
            </div>
          </div>
        ) : null}
        {state.at === "idle" && state.fault ? <p role="alert">{state.fault}</p> : null}
        {state.at === "applied" && editId === state.of && rev === state.on + 1 ? (
          <div className="notice row spread" role="status">
            <span>Applied: {state.summary}</span>
            <Button type="button" onClick={() => onUndo(state.on + 1)}>
              Undo this
            </Button>
          </div>
        ) : null}
      </form>
    </Card>
  );
}
