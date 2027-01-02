// Motion graphics: keywords beside the speaker, a counting number, a gauge, a quote card, an emoji. Most are put on by themselves, so this is where they
// are looked over: tap one (here or on the bar) to change its words or kind, start or end it earlier or later, or delete it. The preview draws them as the
// export does.

import {
  layout, motionKindPatch, motionNudgePatch, MOTION_KINDS, MOTION_PREFIXES, MOTION_SECONDS, MOTION_SUB, MOTION_SUFFIXES, MOTION_TEXT, range, removeAllMotionPatch, removeMotionPatch, STICKERS,
  type EditDoc, type MotionKind, type MotionMoment, type Patch,
} from "@editdoc/index.ts";
import { useEffect, useRef } from "react";
import { Button, Card } from "../../ui";
import { clock } from "./model";

const KINDS: Record<MotionKind, string> = { side_text: "Keyword beside the speaker", count: "Counting number", gauge: "Gauge", quote: "Quote card", pop: "Emoji pop" };
/** How far one press starts or ends a moment earlier or later, in seconds. */
const STEP = 0.5;

/** What a moment shows, in a few words, for the list and the bar. */
export function motionSays(moment: MotionMoment): string {
  switch (moment.kind) {
    case "count":
      return `${moment.prefix ?? ""}${(moment.value ?? 0).toLocaleString("en-US")}${moment.suffix ?? ""}`;
    case "gauge":
      return moment.text || `Gauge ${moment.value ?? 0}`;
    case "pop":
      return (moment.emoji ?? "").replace("-", " ");
    default:
      return moment.text ?? "";
  }
}

/** The moments that are in the video (one whose words were cut out is not), in the order they show. */
export function motionShown(doc: EditDoc): { id: string; moment: MotionMoment; start: number; end: number }[] {
  const lay = layout(doc, { frames: false });
  return Object.entries(doc.motion ?? {})
    .flatMap(([id, moment]) => {
      const on = range(lay, moment.from, moment.to);
      return on ? [{ id, moment, start: on.start, end: Math.min(on.end, on.start + MOTION_SECONDS) }] : [];
    })
    .sort((a, b) => a.start - b.start);
}

type Change = (label: string, make: (now: EditDoc) => Patch | null) => void;

/** A field of a moment: saved on leaving it. Emptied, an optional one is taken off and a required one is left as it was. */
function Field({ label, value, most, required, number, onSave }: { label: string; value: string; most?: number; required?: boolean; number?: boolean; onSave: (text: string) => void }) {
  return (
    <label className="labelled">
      <span>{label}</span>
      <input
        key={value}
        className="field"
        type="text"
        inputMode={number ? "decimal" : undefined}
        maxLength={most}
        defaultValue={value}
        onBlur={(event) => {
          const text = event.target.value.trim();
          if (text === value) return;
          if (!text && required) event.target.value = value;
          else onSave(text);
        }}
      />
    </label>
  );
}

function Choice({ label, value, options, onChange }: { label: string; value: string; options: [string, string][]; onChange: (value: string) => void }) {
  return (
    <label className="labelled">
      <span>{label}</span>
      <select className="field" value={value} onChange={(event) => onChange(event.target.value)}>
        {options.map(([name, shown]) => (
          <option key={name} value={name}>
            {shown}
          </option>
        ))}
      </select>
    </label>
  );
}

function Moment({ id, moment, onChange }: { id: string; moment: MotionMoment; onChange: Change }) {
  const set = (label: string, fields: Record<string, string | number | null>) => onChange(label, (now) => (now.motion?.[id] ? { motion: { [id]: fields } } : null));
  const text = (label: string, name: "text" | "sub", most: number, required?: boolean) => (
    <Field label={label} value={moment[name] ?? ""} most={most} required={required} onSave={(said) => set("Motion words", { [name]: said || null })} />
  );
  const number = (label: string, most: number) => (
    <Field
      label={label}
      value={String(moment.value ?? 0)}
      number
      required
      onSave={(said) => {
        const value = Number(said.replace(/,/g, ""));
        if (Number.isFinite(value)) set("Motion number", { value: Math.min(most, Math.max(0, value)) });
      }}
    />
  );
  const unit = (label: string, name: "prefix" | "suffix", choices: string[]) => (
    <Choice label={label} value={moment[name] ?? ""} options={[["", "None"], ...choices.map((sign): [string, string] => [sign, sign])]} onChange={(sign) => set("Motion number", { [name]: sign || null })} />
  );
  switch (moment.kind) {
    case "side_text":
      return (
        <>
          {text("Keyword", "text", MOTION_TEXT.side_text, true)}
          {text("Small line under it", "sub", MOTION_SUB)}
        </>
      );
    case "count":
      return (
        <>
          {number("Count up to", 1e12)}
          <div className="row">
            {unit("Before", "prefix", MOTION_PREFIXES)}
            {unit("After", "suffix", MOTION_SUFFIXES)}
          </div>
          {text("Words under it", "text", MOTION_TEXT.count)}
        </>
      );
    case "gauge":
      return (
        <>
          {number("Needle stops at (0 to 100)", 100)}
          {text("Title", "text", MOTION_TEXT.gauge)}
        </>
      );
    case "quote":
      return text("Quote", "text", MOTION_TEXT.quote, true);
    case "pop":
      return <Choice label="Emoji" value={moment.emoji ?? ""} options={STICKERS.map((name) => [name, name.replace("-", " ")])} onChange={(emoji) => set("Emoji", { emoji })} />;
  }
}

export function MotionBox({ doc, crowded = [], picked, onPick, onChange, onSuggest, inert }: {
  doc: EditDoc;
  /** The moments the preview (and so the export) does not draw, for want of room. */
  crowded?: string[];
  /** The moment being looked at, if one is. */
  picked: { id: string } | null;
  /** A moment was tapped (null: it was closed). */
  onPick: (moment: { id: string; start: number; end: number } | null) => void;
  onChange: Change;
  /** Asks the AI for moments: there only where the server has the AI edit. */
  onSuggest?: () => void;
  inert?: boolean;
}) {
  const moments = motionShown(doc);
  // The one that was tapped on the bar (or just added) may be out of sight in a long page, or a phone's low panel.
  const opened = useRef<HTMLLIElement>(null);
  // (One just added is picked before its change is saved, and so before it has a row.)
  const there = moments.some((one) => one.id === picked?.id);
  useEffect(() => {
    // (In braces: Chromium's scrollIntoView gives back a promise, which must not be taken for the effect's cleanup.)
    opened.current?.scrollIntoView?.({ block: "nearest" });
  }, [picked, there]);
  const nudge = (id: string, edge: "from" | "to", by: number) => onChange(edge === "from" ? "Move a graphic's start" : "Move a graphic's end", (now) => motionNudgePatch(now, id, edge, by));
  return (
    <Card inert={inert}>
      <div className="stack">
        <h2>Motion graphics</h2>
        <p className="muted small">Words and numbers that pop up while the person talks. Tap one to change it.</p>
        {doc.motionOff && moments.length ? (
          <div className="notice row spread">
            <span>They are switched off.</span>
            <Button onClick={() => onChange("Motion graphics on", () => ({ motionOff: null }))}>Switch on</Button>
          </div>
        ) : null}
        {moments.length ? (
          <ul className="motion-list" aria-label="Motion graphics in this video">
            {moments.map(({ id, moment, start, end }) => (
              <li key={id} className="stack" ref={picked?.id === id ? opened : undefined}>
                <button type="button" className="motion-row" aria-expanded={picked?.id === id} onClick={() => onPick(picked?.id === id ? null : { id, start, end })}>
                  <span className="muted">{clock(start)}</span>
                  <strong>{motionSays(moment)}</strong>
                  {crowded.includes(id) ? <span className="motion-warn">not shown</span> : null}
                </button>
                {picked?.id === id ? (
                  <div className="stack motion-editor" role="group" aria-label={`Graphic at ${clock(start)}`}>
                    <Choice label="Show as" value={moment.kind} options={MOTION_KINDS.map((kind) => [kind, KINDS[kind]])} onChange={(kind) => onChange("Kind of motion graphic", (now) => motionKindPatch(now, id, kind as MotionKind))} />
                    <Moment id={id} moment={moment} onChange={onChange} />
                    {(["from", "to"] as const).map((edge) => (
                      <div key={edge} className="row motion-nudge">
                        <span>
                          {edge === "from" ? "Starts" : "Ends"} {clock(edge === "from" ? start : end)}
                        </span>
                        <Button aria-label={`${edge === "from" ? "Start" : "End"} earlier`} onClick={() => nudge(id, edge, -STEP)}>
                          Earlier
                        </Button>
                        <Button aria-label={`${edge === "from" ? "Start" : "End"} later`} onClick={() => nudge(id, edge, STEP)}>
                          Later
                        </Button>
                      </div>
                    ))}
                    {crowded.includes(id) ? (
                      <p className="notice small" role="status">
                        Not shown: there is no room for it beside the captions and title. Try another kind (the emoji pop and the counting number need the
                        least), or another caption style.
                      </p>
                    ) : null}
                    <div>
                      <Button variant="danger" onClick={() => onChange("Delete a motion graphic", (now) => removeMotionPatch(now, id))}>
                        Delete this graphic
                      </Button>
                    </div>
                  </div>
                ) : null}
              </li>
            ))}
          </ul>
        ) : (
          <p className="small">There are none in this video yet.</p>
        )}
        <p className="muted small">To add one, pick some words in the transcript and press “Add motion”.</p>
        {onSuggest || moments.length ? (
          <div className="row wrap">
            {onSuggest ? <Button onClick={onSuggest}>Suggest from what is said</Button> : null}
            {moments.length ? <Button onClick={() => onChange("Remove all motion graphics", removeAllMotionPatch)}>Remove all motion</Button> : null}
          </div>
        ) : null}
      </div>
    </Card>
  );
}
