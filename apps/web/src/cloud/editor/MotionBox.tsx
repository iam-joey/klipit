// Motion graphics: keywords beside the speaker, a counting number, a gauge, a quote card, an emoji. The switch puts them all on or off, and each moment can
// be turned into another kind, reworded or taken off. The preview draws them as the export does.

import {
  addMotionPatch, layout, motionKindPatch, MOTION_KINDS, MOTION_PREFIXES, MOTION_SUB, MOTION_SUFFIXES, MOTION_TEXT, range, removeMotionPatch, STICKERS,
  type EditDoc, type MotionKind, type MotionMoment, type Patch,
} from "@editdoc/index.ts";
import { useState } from "react";
import { Button, Card, Switch } from "../../ui";
import { clock } from "./model";

const KINDS: Record<MotionKind, string> = { side_text: "Keyword beside the speaker", count: "Counting number", gauge: "Gauge", quote: "Quote card", pop: "Emoji pop" };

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

export function MotionBox({ doc, crowded = [], at, onChange, onSeek, onSuggest, inert }: {
  doc: EditDoc;
  /** The moments the preview (and so the export) does not draw, for want of room. */
  crowded?: string[];
  /** Where the player is, in seconds of the video. */
  at: number;
  onChange: Change;
  onSeek: (t: number) => void;
  /** Asks the AI for moments: there only where the server has the AI edit. */
  onSuggest?: () => void;
  inert?: boolean;
}) {
  const [adding, setAdding] = useState<MotionKind>("side_text");
  const [full, setFull] = useState("");
  const lay = layout(doc, { frames: false });
  // A moment whose words were cut out is not shown, and so not listed.
  const moments = Object.entries(doc.motion ?? {})
    .flatMap(([id, moment]) => {
      const on = range(lay, moment.from, moment.to);
      return on ? [{ id, moment, start: on.start }] : [];
    })
    .sort((a, b) => a.start - b.start);
  // Said of the place and kind it was refused for: moving the player or choosing another takes it back.
  const here = `${adding} ${at} ${doc.rev}`;
  return (
    <Card inert={inert}>
      <div className="stack">
        <div className="row spread">
          <h2>Motion graphics</h2>
          <Switch label="Show motion graphics" checked={!doc.motionOff} onChange={(on) => onChange("Motion graphics on or off", (now) => (!now.motionOff === on ? null : { motionOff: on ? null : true }))} />
        </div>
        <p className="muted small">Words, numbers and emoji that pop up while the person talks.</p>
        {moments.length ? (
          <ul className="stack">
            {moments.map(({ id, moment, start }) => (
              <li key={id} className="stack">
                <div className="row spread">
                  <Button variant="plain" onClick={() => onSeek(start)} aria-label={`Go to ${clock(start)}`}>
                    {clock(start)}
                  </Button>
                  <Button variant="plain" onClick={() => onChange("Take a motion graphic off", (now) => removeMotionPatch(now, id))} aria-label={`Remove the graphic at ${clock(start)}`}>
                    Remove
                  </Button>
                </div>
                <Choice label="Kind" value={moment.kind} options={MOTION_KINDS.map((kind) => [kind, KINDS[kind]])} onChange={(kind) => onChange("Kind of motion graphic", (now) => motionKindPatch(now, id, kind as MotionKind))} />
                <Moment id={id} moment={moment} onChange={onChange} />
                {crowded.includes(id) ? (
                  <p className="notice small" role="status">
                    Not shown: there is no room for it beside the captions and title. Try another kind (the emoji pop and the counting number need the least), or
                    another caption style.
                  </p>
                ) : null}
              </li>
            ))}
          </ul>
        ) : (
          <p className="muted small">None yet. Add one where the player is, on a number, a list or a line worth quoting.</p>
        )}
        {/* (The choice and its two buttons are wider than the column: they go on to a second line, not into one another.) */}
        <div className="row motion-add">
          <Choice label="Add" value={adding} options={MOTION_KINDS.map((kind) => [kind, KINDS[kind]])} onChange={(kind) => setAdding(kind as MotionKind)} />
          <Button
            onClick={() => {
              if (!addMotionPatch(doc, at, adding)) return setFull(here);
              onChange("Add a motion graphic", (now) => addMotionPatch(now, at, adding));
            }}
          >
            Add at the player
          </Button>
          {onSuggest ? <Button onClick={onSuggest}>Suggest from what is said</Button> : null}
        </div>
        {full === here ? <p className="notice small" role="alert">There is no room for one here. Move the player to a free moment.</p> : null}
      </div>
    </Card>
  );
}
