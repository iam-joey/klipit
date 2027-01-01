// The settings of one template. What is left at "Leave as it is" is not touched when the template is used.

import { useState } from "react";
import { ANIMATIONS, LOOKS, PLACES, type Ending, type TemplateStyle } from "@editdoc/index.ts";
import { captionStyleNames } from "../../screens/studio/captionsKit";
import { Button } from "../../ui";
import { Field, FormError, formProblem, useSubmit } from "../form";
import { endingKind, lookName, named, type EndingKind } from "./words";

const KEEP = "keep";

/** `of` with its text, or without one when the field is blank: the document takes no empty text. */
function withText<T extends { text?: string }>(of: T, text: string): T {
  const next: T = { ...of, text };
  if (!text.trim()) delete next.text;
  return next;
}
/** How far the close-ups go in: none, or this much. */
const ZOOMS = [1, 1.1, 1.2, 1.35, 1.5];
const ANIMATION_NAMES: Record<string, string> = {
  onebyone: "One word at a time",
  twoatatime: "Two words at a time",
  popin: "Pop in",
  popline: "Pop in by line",
  buildup: "Build up",
  highlight: "Highlight",
  fullline: "Whole line",
  softin: "Fade in softly",
  lightup: "Light up",
};

function Choice({ label, value, options, onChange }: { label: string; value: string; options: [string, string][]; onChange: (value: string) => void }) {
  return (
    <label className="labelled">
      <span>{label}</span>
      <select className="field" value={value} onChange={(event) => onChange(event.target.value)}>
        {options.map(([option, words]) => (
          <option key={option} value={option}>
            {words}
          </option>
        ))}
      </select>
    </label>
  );
}

export function TemplateForm({
  start,
  colours,
  onSave,
  onCancel,
}: {
  start: { name: string; style: TemplateStyle };
  /** The brand's, offered for the end card. */
  colours: string[];
  onSave: (template: { name: string; style: TemplateStyle }) => Promise<void>;
  onCancel: () => void;
}) {
  const [name, setName] = useState(start.name);
  const [style, setStyle] = useState<TemplateStyle>(start.style);
  const set = <K extends keyof TemplateStyle>(key: K, value: TemplateStyle[K]) =>
    setStyle((was) => {
      const next = { ...was, [key]: value };
      if (value === undefined) delete next[key];
      return next;
    });
  const save = useSubmit(async () => {
    if (!name.trim()) throw formProblem("Give the template a name.");
    if (!Object.keys(style).length) throw formProblem("Choose at least one setting.");
    await onSave({ name, style });
  });

  const { captions, look, zoom, ending } = style;
  const kind = ending ? endingKind(ending) : KEEP;
  const setEnding = (value: string) => {
    const made: Partial<Record<EndingKind, Ending>> = {
      none: {},
      fade: { fade_out: 0.5, audio_fade: 0.3 },
      card: { card: { seconds: 2, ...(colours[0] ? { colour: colours[0] } : {}) } },
      follow: { follow: { text: "Follow for more" } },
    };
    set("ending", value === "custom" ? start.style.ending : made[value as EndingKind]);
  };

  return (
    <form className="stack" aria-label="Template" onSubmit={(event) => void save.submit(event)}>
      <Field label="Name" value={name} maxLength={40} onChange={(event) => setName(event.target.value)} />
      <Choice
        label="Caption style"
        value={captions?.style ?? KEEP}
        options={[[KEEP, "Leave as it is"], ...[...new Set([...(captions ? [captions.style] : []), ...captionStyleNames()])].map((one): [string, string] => [one, named(one)])]}
        onChange={(value) => set("captions", value === KEEP ? undefined : { ...captions, style: value })}
      />
      {captions ? (
        <>
          <Choice
            label="Caption movement"
            value={captions.anim ?? KEEP}
            options={[[KEEP, "The style's own"], ...ANIMATIONS.map((one): [string, string] => [one, ANIMATION_NAMES[one] ?? named(one)])]}
            onChange={(value) => set("captions", { ...captions, anim: value === KEEP ? undefined : value })}
          />
          <Choice
            label="Caption place"
            value={captions.place ?? KEEP}
            options={[[KEEP, "The style's own"], ...PLACES.map((one): [string, string] => [one, named(one)])]}
            onChange={(value) => set("captions", { ...captions, place: value === KEEP ? undefined : value })}
          />
        </>
      ) : null}
      <Choice
        label="Colour look"
        value={look?.name ?? KEEP}
        options={[[KEEP, "Leave as it is"], ["none", "No colour look"], ...LOOKS.map((one): [string, string] => [one, lookName(one)])]}
        onChange={(value) => set("look", value === KEEP ? undefined : { name: value, ...(look?.strength ? { strength: look.strength } : {}) })}
      />
      {look && look.name !== "none" ? (
        <label className="labelled">
          <span>Look strength</span>
          <input type="range" min={0.1} max={1} step={0.05} value={look.strength ?? 1} onChange={(event) => set("look", { ...look, strength: Number(event.target.value) })} />
        </label>
      ) : null}
      <Choice
        label="Close-ups"
        value={zoom === undefined ? KEEP : String(zoom)}
        options={[[KEEP, "Leave as they are"], ...[...new Set([...ZOOMS, ...(zoom === undefined ? [] : [zoom])])].sort().map((one): [string, string] => [String(one), one === 1 ? "Take them away" : `${one}x`])]}
        onChange={(value) => set("zoom", value === KEEP ? undefined : Number(value))}
      />
      <Choice
        label="Ending"
        value={kind}
        options={[
          [KEEP, "Leave as it is"],
          ["none", "No ending"],
          ["fade", "Fade out"],
          ["card", "End card"],
          ["follow", "Follow line"],
          ...(start.style.ending && endingKind(start.style.ending) === "custom" ? ([["custom", "As saved"]] as [string, string][]) : []),
        ]}
        onChange={setEnding}
      />
      {kind === "card" ? (
        <>
          <Field label="Card text" value={ending!.card!.text ?? ""} maxLength={80} onChange={(event) => set("ending", { ...ending, card: withText(ending!.card!, event.target.value) })} />
          {colours.length ? (
            <Choice
              label="Card colour"
              value={ending!.card!.colour ?? KEEP}
              options={[[KEEP, "The usual"], ...[...new Set([...(ending!.card!.colour ? [ending!.card!.colour] : []), ...colours])].map((one): [string, string] => [one, one])]}
              onChange={(value) => {
                const { colour: _was, ...card } = ending!.card!;
                set("ending", { ...ending, card: value === KEEP ? card : { ...card, colour: value } });
              }}
            />
          ) : null}
        </>
      ) : null}
      {kind === "follow" ? <Field label="Follow text" value={ending!.follow!.text ?? ""} maxLength={40} onChange={(event) => set("ending", { ...ending, follow: withText(ending!.follow!, event.target.value) })} /> : null}
      <Choice label="Title" value={style.title ?? KEEP} options={[[KEEP, "Leave as it is"], ["off", "No title"]]} onChange={(value) => set("title", value === "off" ? "off" : undefined)} />
      <FormError problem={save.problem} />
      <div className="row">
        <Button type="submit" variant="primary" busy={save.busy}>
          Save template
        </Button>
        <Button onClick={onCancel}>Cancel</Button>
      </div>
    </form>
  );
}
