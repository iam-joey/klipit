// The parts of the clean look that have no other control: the opening words and the zooms that come in now and then (punch-ins). Each has a switch, and
// each change is an ordinary change of the clip.

import { HOOK_TEXT, hookPatch, hookSeconds, hookText, type EditDoc, type Patch } from "@editdoc/index.ts";
import { Button, Switch } from "../../ui";
import { clock, parts, punches, punchIn, punchNowAndThen } from "./model";

type Change = (label: string, make: (doc: EditDoc) => Patch | null) => void;

/** What a switch here turned off, so that turning it on again brings the same back. Kept for as long as the editor is open. */
export interface Switched {
  words?: string;
  zooms?: EditDoc["zooms"];
}

/** The words a video with no opening words and no title can open with: the first it says that its captions show. */
function firstSaid(doc: EditDoc): string {
  const first = parts(doc)[0]!;
  return Object.values(doc.captions.words)
    .filter((word) => (word.asset ?? first.asset) === first.asset && word.s >= first.in && word.s < first.out && !word.hidden)
    .sort((a, b) => a.s - b.s)
    .map((word) => word.show ?? word.text)
    .join(" ");
}

/** `field`: whether the words are written here too, and not only switched. */
export function OpeningWords({ doc, field = true, switched, onChange }: { doc: EditDoc; field?: boolean; switched: Switched; onChange: Change }) {
  const shown = doc.texts?.[HOOK_TEXT]?.text ?? "";
  const put = (label: string, words: string) => onChange(label, (now) => (Object.keys(hookPatch(now, words)).length ? hookPatch(now, words) : null));
  /** What switching them on would put there: nothing where there is no earlier text, no title and the first part says nothing. */
  const opening = () => switched.words || doc.title?.lines.join(" ") || firstSaid(doc);
  const none = !shown && !hookText(opening());
  return (
    <>
      <div className="row spread">
        <span>Show words at the start</span>
        <Switch
          label="Show words at the start"
          checked={!!shown}
          disabled={none}
          onChange={(on) => {
            if (on) return put("Opening words on", opening());
            switched.words = shown;
            put("Opening words off", "");
          }}
        />
      </div>
      {none ? <p className="muted small">There are no words to start with here. Type some {field ? "below" : "under Hooks"}.</p> : null}
      {field ? (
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
              if (hookText(words) !== shown) put("Opening words", words);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter") event.currentTarget.blur();
            }}
          />
        </label>
      ) : null}
    </>
  );
}

export function Punches({ doc, time, length, switched, onChange, onSeek }: { doc: EditDoc; time: number; length: number; switched: Switched; onChange: Change; onSeek: (t: number) => void }) {
  const all = punches(doc);
  return (
    <div className="stack">
      <h2>Zooms</h2>
      <div className="row spread">
        <span>Zoom in now and then</span>
        <Switch
          label="Zoom in now and then"
          checked={Object.keys(doc.zooms ?? {}).length > 0}
          onChange={(on) => {
            if (on) return onChange("Zooms on", (now) => (Object.keys(now.zooms ?? {}).length ? null : switched.zooms ? { zooms: switched.zooms } : punchNowAndThen(now, length)));
            switched.zooms = doc.zooms;
            onChange("Zooms off", (now) => (now.zooms ? { zooms: null } : null));
          }}
        />
      </div>
      <p className="muted small">Moments where the picture comes a little closer.</p>
      {all.length ? (
        <ul className="stack hooks-list" aria-label="Zooms">
          {all.map(({ id, t }) => (
            <li key={id} className="row spread">
              <Button type="button" variant="plain" onClick={() => onSeek(t)}>
                At {clock(t)}
              </Button>
              <Button type="button" aria-label={`Remove the zoom at ${clock(t)}`} onClick={() => onChange("Remove a zoom", (now) => (now.zooms?.[id] ? { zooms: { [id]: null } } : null))}>
                Remove
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
      <div className="row">
        <Button type="button" disabled={!punchIn(doc, time)} onClick={() => onChange("Zoom in", (now) => punchIn(now, time))}>
          Zoom in here
        </Button>
      </div>
    </div>
  );
}
