// The parts of the clean look that have no other control: the opening words and the punch-ins. Each is an ordinary change of the clip.

import { HOOK_TEXT, hookPatch, hookSeconds, hookText, type EditDoc, type Patch } from "@editdoc/index.ts";
import { Button } from "../../ui";
import { clock, punches, punchIn } from "./model";

export function OpeningWords({ doc, onChange }: { doc: EditDoc; onChange: (label: string, make: (doc: EditDoc) => Patch | null) => void }) {
  const shown = doc.texts?.[HOOK_TEXT]?.text ?? "";
  return (
    <label className="labelled">
      <span>Words on the first {hookSeconds(doc)} seconds (at most 8)</span>
      <input
        key={shown}
        className="field"
        maxLength={60}
        placeholder="None"
        defaultValue={shown}
        onBlur={(event) => {
          const words = event.target.value;
          if (hookText(words) !== shown) onChange("Opening words", (now) => (Object.keys(hookPatch(now, words)).length ? hookPatch(now, words) : null));
        }}
        onKeyDown={(event) => {
          if (event.key === "Enter") event.currentTarget.blur();
        }}
      />
    </label>
  );
}

export function Punches({ doc, time, onChange, onSeek }: { doc: EditDoc; time: number; onChange: (label: string, make: (doc: EditDoc) => Patch | null) => void; onSeek: (t: number) => void }) {
  const all = punches(doc);
  return (
    <div className="stack">
      <h2>Punch-ins</h2>
      <p className="muted small">Moments where the picture comes a little closer.</p>
      {all.length ? (
        <ul className="stack hooks-list" aria-label="Punch-ins">
          {all.map(({ id, t }) => (
            <li key={id} className="row spread">
              <Button type="button" variant="plain" onClick={() => onSeek(t)}>
                At {clock(t)}
              </Button>
              <Button type="button" aria-label={`Remove the punch-in at ${clock(t)}`} onClick={() => onChange("Remove a punch-in", (now) => (now.zooms?.[id] ? { zooms: { [id]: null } } : null))}>
                Remove
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
      <div className="row">
        <Button type="button" disabled={!punchIn(doc, time)} onClick={() => onChange("Punch in", (now) => punchIn(now, time))}>
          Punch in here
        </Button>
        {all.length > 1 ? (
          <Button type="button" variant="plain" onClick={() => onChange("Remove the punch-ins", (now) => (now.zooms ? { zooms: null } : null))}>
            Remove all
          </Button>
        ) : null}
      </div>
    </div>
  );
}
