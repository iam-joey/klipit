import { memo, useId } from "react";
import type { StyleBlocked, StyleCatalog, StyleChoice, StyleGroup, StyleNumber, StyleSection } from "../../bridge/types";
import { smoothstep } from "@captions/ease.ts";
import { choiceWith, inputsOf, isPickable, mappingOf, numberValue, numbersOf, optionsFor, showsInStill, withNumber, type TypedInput } from "../../lib/studio";
import { Button } from "../../ui";
import { Tile } from "./Still";

/** The question each group answers, as its heading; a group the list adds later is headed by its own name. */
const QUESTIONS: Record<string, string> = {
  size: "What shape?",
  capLook: "What should the captions look like?",
  capAnim: "How should the words arrive?",
  capPos: "Where should they sit?",
  headline: "Title",
  template: "Put it in a card?",
  bg: "What goes behind the picture?",
  pad: "Edges of the picture",
  look: "Colours",
  music: "Music",
  opening: "How should it open?",
  emph: "At the big moments",
  cuts: "At a cut",
  ending: "How should it end?",
};

/** The width, in pixels, an option's still is drawn at (a tile is about half as wide on screen). */
const OPTION_STILL = 240;

/**
 * The options of one group, under the question it answers. Where a still can show the difference (`stills`), each option is a small picture of the person's
 * clip with only that option changed from the choice now (and what the option brings along), its name under it; the rest are buttons with words. An option
 * that is not built yet is shown, switched off, with "Coming soon"; one that does not go with the rest of the choice is switched off too, with the reason.
 * `said`: a plain line about the group (shots that could not be shown as chosen). `moment`: the moment of the clip its stills show, when not the usual one.
 * Drawn again only when its own props change, so `onPick`, `blocked` and `stills` must be the same from one render to the next.
 */
export const OptionGroup = memo(function OptionGroup({ group, choice, blocked = NOT_BLOCKED, said, moment, onPick, extra, stills }: { group: StyleGroup; choice: StyleChoice; blocked?: StyleBlocked[]; said?: string; moment?: number; onPick: (group: StyleGroup, option: string) => void; extra?: React.ReactNode; stills?: { catalog: StyleCatalog; base: StyleChoice } | null }) {
  const options = optionsFor(group);
  if (options.length === 0) return null;
  // An option that does not go with the rest of the choice is switched off, and the group says why (once for each reason).
  const mine = blocked.filter((entry) => entry.group === group.id);
  const reasons = [...new Set(mine.map((entry) => `${entry.reason} ${entry.fix}`))].map((reason) => ({ reason, names: mine.filter((entry) => `${entry.reason} ${entry.fix}` === reason).map((entry) => options.find((option) => option.id === entry.option)?.label ?? entry.option) }));
  const pictured = stills && showsInStill(group) ? stills : null;
  return (
    <div className="studio-group">
      {/* With pictures to look at, the group's longer note is kept for whoever points at the question. */}
      <h3 className="studio-question" title={pictured ? group.hint : undefined}>
        {QUESTIONS[group.id] ?? group.label}
      </h3>
      <div className={pictured ? "studio-tiles small" : "studio-opts"} role="group" aria-label={group.label}>
        {options.map((option) => {
          const switchedOff = mine.find((entry) => entry.option === option.id);
          const pickable = isPickable(option) && !switchedOff;
          const pressed = choice[group.id] === option.id;
          const why = switchedOff ? `${switchedOff.reason} ${switchedOff.fix}`.trim() : option.tip;
          const note = pickable ? null : switchedOff ? "Not with your choices" : "Coming soon";
          if (pictured) {
            // An option that needs a picture of the person's own first (a background image not chosen yet) has nothing to show.
            const made = choiceWith(pictured.catalog, pictured.base, group.id, option.id);
            const empty = inputsOf(mappingOf(option), pictured.catalog.limits).some((input) => input.kind === "image" && !made[input.key]);
            return <Tile key={option.id} small label={option.label} choice={empty ? null : made} width={OPTION_STILL} moment={moment} pressed={pressed} disabled={!pickable} title={why} note={note} onClick={() => onPick(group, option.id)} />;
          }
          return (
            <button key={option.id} type="button" className="studio-opt" aria-pressed={pressed} disabled={!pickable} title={why} onClick={() => onPick(group, option.id)}>
              <span>{option.label}</span>
              {note ? <span className="studio-soon">{note}</span> : null}
            </button>
          );
        })}
      </div>
      {reasons.map(({ reason, names }) => (
        <p key={reason} className="muted small">
          {names.join(", ")} {names.length === 1 ? "is" : "are"} switched off. {reason}
        </p>
      ))}
      {said ? <p className="muted small" role="status">{said}</p> : null}
      {group.hint && !pictured ? <p className="muted small">{group.hint}</p> : null}
      {extra}
    </div>
  );
});
const NOT_BLOCKED: StyleBlocked[] = [];

/** What the chosen option of a group needs from the person: words, colours or a picture. Shown under the group. */
export function Typed({ inputs, choice, onChange, onPickImage }: { inputs: TypedInput[]; choice: StyleChoice; onChange: (patch: Partial<StyleChoice>) => void; onPickImage: (key: TypedInput["key"]) => void }) {
  const base = useId();
  if (inputs.length === 0) return null;
  return (
    <div className="studio-typed-list">
      {inputs.map((input) => {
        const id = `${base}-${input.key}`;
        const value = choice[input.key] ?? "";
        if (input.kind === "image") {
          return (
            <div key={input.key} className="studio-typed">
              <span>{input.label}</span>
              <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                <Button onClick={() => onPickImage(input.key)}>{value ? "Choose another picture" : "Choose a picture"}</Button>
                {value ? <span className="muted small" title={value}>{value.split("/").pop()}</span> : <span className="muted small">None chosen yet</span>}
              </div>
              {input.help ? <span className="muted small">{input.help}</span> : null}
            </div>
          );
        }
        if (input.kind === "colour") {
          return (
            <label key={input.key} className="studio-typed studio-colour" htmlFor={id}>
              <span>{input.label}</span>
              <span className="row" style={{ gap: 8 }}>
                <input id={id} type="color" value={value || input.initial || "#000000"} onChange={(e) => onChange({ [input.key]: e.target.value })} />
                <span className="muted small">{value || input.initial}</span>
              </span>
            </label>
          );
        }
        return (
          <label key={input.key} className="studio-typed" htmlFor={id}>
            <span>{input.label}</span>
            <input id={id} className="field" maxLength={input.max} placeholder={input.placeholder ?? input.initial} value={value} onChange={(e) => onChange({ [input.key]: e.target.value })} />
            <span className="muted small">
              {input.max ? `${value.length} of ${input.max} letters. ` : ""}
              {input.initial && !value ? `Left empty, it says “${input.initial}”. ` : ""}
              {input.help}
            </span>
          </label>
        );
      })}
    </div>
  );
}

/** How a number of the music reads: loudness as how much quieter than the voice (the list gives it as dB under the voice, which says little to most people). */
const quieter = (db: number): string => (db === 0 ? "as loud as the voice" : `${Math.abs(db)} dB quieter than the voice`);
const spoken = (spec: StyleNumber, value: number): string => (spec.id === "rise" ? `${value} ${spec.unit}` : quieter(value));

/** The music's numbers, with the volume line the song would follow. The preview has no song, so the line is what it shows of the music. */
export function MusicNumbers({ section, choice, onChange, seconds }: { section: StyleSection; choice: StyleChoice; onChange: (next: StyleChoice) => void; seconds?: number }) {
  const numbers = numbersOf(section, choice);
  if (numbers.length === 0) return null;
  return (
    <div className="stack" style={{ gap: 10 }}>
      <VolumeLine music={choice.music} choice={choice} specs={numbers.map((entry) => entry.spec)} seconds={seconds} />
      {numbers.some(({ used }) => used) ? null : <p className="muted small">These matter once you pick a song above.</p>}
      <div className="studio-sliders">
        {numbers.map(({ spec, used }) => (
          <label key={spec.id} className={used ? undefined : "off"}>
            <span>
              {spec.label} <output>{spoken(spec, numberValue(choice, spec))}</output>
            </span>
            <input type="range" min={spec.min} max={spec.max} step={spec.max - spec.min > 20 ? 1 : 0.5} value={numberValue(choice, spec)} disabled={!used} aria-label={`${spec.label} (${spec.unit})`} onChange={(e) => onChange(withNumber(choice, spec, Number(e.target.value)))} />
          </label>
        ))}
      </div>
    </div>
  );
}

const WIDTH = 320;
const HEIGHT = 84;
/** The room kept at the top of the drawing for its two labels. */
const LABELS = 20;

/** How loud the song is across the clip: nothing, one quiet level, or quiet and then rising to the peak where the voice ends (dB against the voice; the line is drawn as the engine mixes it, eased). */
function VolumeLine({ music, choice, specs, seconds }: { music: string; choice: StyleChoice; specs: StyleNumber[]; seconds?: number }) {
  // The height is dB (the volume and the peak); the rise is seconds along the clip.
  const levels = specs.filter((spec) => spec.id !== "rise");
  const low = Math.min(...levels.map((spec) => spec.min));
  const high = Math.max(...levels.map((spec) => spec.max));
  const y = (value: number) => HEIGHT - 6 - ((value - low) / (high - low)) * (HEIGHT - 6 - LABELS);
  const of = (id: StyleNumber["id"]) => numberValue(choice, { id });
  const [volume, peak, rise] = [of("volume"), of("peak"), of("rise")];
  const clipLength = seconds && seconds > 0 ? seconds : 30;
  const length = Math.min(rise, clipLength);
  const from = (WIDTH * (clipLength - length)) / clipLength;
  const floor = y(low);
  // The climb over the last `rise` seconds is eased (slow, quick, slow), as the mix does it.
  const climb = Array.from({ length: 13 }, (_, step) => {
    const done = step / 12;
    return `L${from + (WIDTH - from) * done} ${y(volume + (peak - volume) * smoothstep(done))}`;
  }).join(" ");
  const line =
    music === "none"
      ? `M0 ${floor} L${WIDTH} ${floor}`
      : music === "rise"
        ? `M0 ${y(volume)} L${from} ${y(volume)} ${climb}`
        : `M0 ${y(volume)} L${WIDTH} ${y(volume)}`;
  const words =
    music === "none"
      ? "No music: the voice alone."
      : music === "rise"
        ? `The song sits ${quieter(volume)} (no louder than that, quieter for a calm clip), then over the last ${rise} seconds it rises to ${quieter(peak)}. Under spoken words it rises only a little, so the voice stays clear; the rest comes in the pauses and after the last word.`
        : `A song picked to fit the mood sits ${quieter(volume)} at most, all the way through.`;
  if (music === "none") return <p className="muted small studio-curve-words">{words}</p>;
  return (
    <div className="studio-curve">
      <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="img" aria-label={words}>
        <line x1="0" y1={floor} x2={WIDTH} y2={floor} stroke="var(--border-strong)" strokeWidth="1" />
        <path d={`${line} L${WIDTH} ${floor} L0 ${floor} Z`} fill="var(--accent-soft)" stroke="none" />
        <path d={line} fill="none" stroke="var(--accent)" strokeWidth="2.5" strokeLinejoin="round" />
        <text x="2" y="11" fontSize="9" fill="var(--text-2)">How loud the song is, through the clip</text>
        <text x={WIDTH - 2} y="11" fontSize="9" fill="var(--text-2)" textAnchor="end">{Math.round(clipLength)} s clip</text>
      </svg>
      <p className="muted small">{words} The preview plays no song; the line shows what the music would do.</p>
    </div>
  );
}
