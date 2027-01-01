// What was cut out of the talk and why, one tap to bring each back, and how hard to cut.

import type { CutStrength, EditDoc, SpeechCut } from "@editdoc/index.ts";
import { useEffect, useMemo, useRef, useState } from "react";
import { Button } from "../../ui";
import { cutsTold, strengthOf } from "./cuts";
import { clock } from "./model";

const REASONS: Record<SpeechCut["reason"], string> = { filler: "Filler word", pause: "Pause", false_start: "False start", retake: "Repeated take", hand: "Cut by you" };
const STRENGTHS: [CutStrength, string][] = [
  ["light", "Light"],
  ["normal", "Normal"],
  ["strong", "Strong"],
];

export function CutList({ doc, busy, onSeek, onStrength, onBack, onAgain }: { doc: EditDoc; /** A change is on its way to the server. */ busy: boolean; onSeek: (t: number) => void; onStrength: (strength: CutStrength) => void; onBack: (id: string) => void; onAgain: (id: string) => void }) {
  // The switch shows what was asked for at once, not only when the server has answered.
  const [asked, setAsked] = useState<CutStrength | null>(null);
  useEffect(() => {
    if (!busy) setAsked(null);
  }, [busy, asked]);
  // Not again for every frame of the player.
  const told = useMemo(() => cutsTold(doc), [doc]);
  const latest = useRef({ onSeek, onBack, onAgain });
  latest.current = { onSeek, onBack, onAgain };
  const rows = useMemo(
    () =>
      told.map(({ id, cut, out, words, at }) => (
        <li key={id} className="row spread" data-kept={!out || undefined}>
          <button type="button" className="cut-what" onClick={() => latest.current.onSeek(at)} title="Go there">
            <span className="muted small">
              {REASONS[cut.reason]} at {clock(at)}
            </span>
            <span>{words ? (out ? <s>{words}</s> : words) : `${(cut.out - cut.in).toFixed(1)} s of silence`}</span>
          </button>
          {out ? (
            <Button onClick={() => latest.current.onBack(id)}>Bring back</Button>
          ) : (
            <Button variant="plain" onClick={() => latest.current.onAgain(id)}>
              Cut again
            </Button>
          )}
        </li>
      )),
    [told],
  );
  // Where no record says at which strength it is taken, the switch would change nothing.
  const graded = Object.values(doc.cuts ?? {}).some((cut) => cut.level !== undefined);
  return (
    <div className="stack">
      {graded ? (
        <fieldset className="row strength">
          <legend className="muted small">How much to cut</legend>
          {STRENGTHS.map(([value, label]) => (
            <label key={value} className="strength-one">
              <input type="radio" name="strength" value={value} checked={(asked ?? strengthOf(doc)) === value} onChange={() => (setAsked(value), onStrength(value))} />
              {label}
            </label>
          ))}
        </fieldset>
      ) : null}
      {told.length ? (
        <ul className="cut-list" aria-label="Cuts">
          {rows}
        </ul>
      ) : (
        <p className="muted small">Nothing is cut out at this strength.</p>
      )}
    </div>
  );
}
