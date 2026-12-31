// "Tell the AI what to change": one instruction, the change it makes in words, and Undo. The change is a patch like any other, so it is checked, shown in
// the preview and taken back the same way.

import type { Patch } from "@editdoc/index.ts";
import { useState, type FormEvent } from "react";
import { CloudError } from "../../bridge/cloudApi";
import { Button, Card } from "../../ui";

type Answer = { patch: Patch; summary: string };

export function AiBox({ rev, ask, settled, onApply, onUndo }: { rev: number; ask: (instruction: string) => Promise<Answer>; /** The rev once everything on its way is saved. */ settled: () => Promise<number>; onApply: (label: string, patch: Patch) => void; onUndo: () => void }) {
  const [instruction, setInstruction] = useState("");
  const [busy, setBusy] = useState(false);
  const [fault, setFault] = useState<string | null>(null);
  /** What the last answer does, and the rev it was made on: applied, the clip is one further. */
  const [made, setMade] = useState<{ summary: string; on: number } | null>(null);

  async function apply(event: FormEvent) {
    event.preventDefault();
    const said = instruction.trim();
    if (!said || busy) return;
    setBusy(true);
    setFault(null);
    setMade(null);
    try {
      const on = await settled();
      const { patch, summary } = await ask(said);
      // A patch replaces whole lists (the order of the parts), so one made on an older version is not put over a newer one.
      if ((await settled()) !== on) return setFault("The clip changed while the AI was working. Press Apply again.");
      onApply(`AI: ${said}`.slice(0, 80), patch);
      setMade({ summary, on });
      setInstruction("");
    } catch (error) {
      setFault(error instanceof CloudError ? [error.message, error.fix].filter(Boolean).join(" ") : "That did not work. Try again.");
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card>
      <form className="stack" onSubmit={(event) => void apply(event)}>
        <h2>Ask for a change</h2>
        <textarea
          className="field"
          rows={2}
          aria-label="What should the AI change?"
          placeholder="For example: remove the last part"
          maxLength={500}
          value={instruction}
          onChange={(event) => setInstruction(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) void apply(event);
          }}
        />
        <div className="row">
          <Button type="submit" variant="primary" busy={busy} disabled={!instruction.trim()}>
            Apply
          </Button>
        </div>
        {fault ? <p role="alert">{fault}</p> : null}
        {made && rev === made.on + 1 ? (
          <div className="notice row spread" role="status">
            <span>{made.summary}</span>
            <Button type="button" onClick={onUndo}>
              Undo this
            </Button>
          </div>
        ) : null}
      </form>
    </Card>
  );
}
