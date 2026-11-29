import { memo, useId } from "react";
import type { StyleBlocked, StyleCatalog, StyleChoice, StyleGroup, StyleKind, StyleSection } from "../../bridge/types";
import { choiceWith, inputsOf, isPickable, labelOf, mappingOf, numberValue, numbersOf, optionsFor, showsInStill, tipOf, withNumber, type TypedInput } from "../../lib/studio";
import { Button } from "../../ui";
import { Tile } from "./Still";

/** The question each group answers, as its heading; a group the list adds later is headed by its own name. */
const QUESTIONS: Record<string, string> = {
  size: "What shape?",
  capLook: "What should the captions look like?",
  capPos: "Where should they sit?",
  capAnim: "How the words arrive",
  headline: "What should the title look like?",
  titlePos: "Where should it sit?",
  bg: "What goes behind the picture?",
  pad: "Edges of the picture",
  look: "Colours",
  music: "Music",
  bestFirst: "How should it start?",
  ending: "How should it end?",
  cardIn: "How the card comes in",
  watermark: "Watermark",
  markPos: "Where?",
};
/** The questions that are other ones on a gaming video. */
const GAMING_QUESTIONS: Record<string, string> = { frame: "Where do the streamer and the game sit?" };

/** The width, in pixels, an option's still is drawn at (a tile is about half as wide on screen). */
const OPTION_STILL = 240;

/**
 * The options of one group, under the question it answers. Where a still can show the difference (`stills`), each option is a small picture of the person's
 * clip with only that option changed from the choice now (and what the option brings along), its name under it; the rest are buttons with words, and
 * under the name one short line saying what the option does where the list has one (`tip`). An option
 * that is not built yet is shown, switched off, with "Coming soon"; one that does not go with the rest of the choice is switched off too, with the reason.
 * `kind`: the kind of video (its options, under its names for them). `said`: a plain line about the group (shots that could not be shown as chosen). `moment`: the moment of the clip its stills show, when not the usual one.
 * Drawn again only when its own props change, so `onPick`, `blocked` and `stills` must be the same from one render to the next.
 */
export const OptionGroup = memo(function OptionGroup({ group, kind, choice, blocked = NOT_BLOCKED, said, moment, onPick, extra, stills }: { group: StyleGroup; kind: StyleKind; choice: StyleChoice; blocked?: StyleBlocked[]; said?: string; moment?: number; onPick: (group: StyleGroup, option: string) => void; extra?: React.ReactNode; stills?: { catalog: StyleCatalog; base: StyleChoice } | null }) {
  const options = optionsFor(group, kind);
  if (options.length === 0) return null;
  // An option that does not go with the rest of the choice is switched off, and the group says why (once for each reason).
  const mine = blocked.filter((entry) => entry.group === group.id);
  const reasons = [...new Set(mine.map((entry) => `${entry.reason} ${entry.fix}`.trim()))].map((reason) => ({ reason, names: mine.filter((entry) => `${entry.reason} ${entry.fix}`.trim() === reason).map((entry) => { const found = options.find((option) => option.id === entry.option); return found ? labelOf(found, kind) : entry.option; }) }));
  const pictured = stills && showsInStill(group, kind) ? stills : null;
  return (
    <div className="studio-group">
      {/* With pictures to look at, the group's longer note is kept for whoever points at the question. */}
      <h3 className="studio-question" title={pictured ? group.hint : undefined}>
        {(kind === "gaming" ? GAMING_QUESTIONS[group.id] : undefined) ?? QUESTIONS[group.id] ?? group.label}
      </h3>
      <div className={pictured ? "studio-tiles small" : "studio-opts"} role="group" aria-label={group.label}>
        {options.map((option) => {
          const switchedOff = mine.find((entry) => entry.option === option.id);
          const pickable = isPickable(option, kind) && !switchedOff;
          const pressed = choice[group.id] === option.id;
          const tip = tipOf(option, kind);
          const why = switchedOff ? `${switchedOff.reason} ${switchedOff.fix}`.trim() : tip;
          const note = pickable ? null : switchedOff ? "Not with your choices" : "Coming soon";
          if (pictured) {
            // An option that needs a picture of the person's own first (a background image not chosen yet) has nothing to show.
            const made = choiceWith(pictured.catalog, pictured.base, group.id, option.id);
            const empty = inputsOf(mappingOf(option, kind), pictured.catalog.limits).some((input) => input.kind === "image" && !made[input.key]);
            return <Tile key={option.id} small label={labelOf(option, kind)} choice={empty ? null : made} width={OPTION_STILL} moment={moment} pressed={pressed} disabled={!pickable} title={why} note={note} onClick={() => onPick(group, option.id)} />;
          }
          return (
            <button key={option.id} type="button" className={`studio-opt${tip ? " described" : ""}`} aria-pressed={pressed} disabled={!pickable} title={switchedOff ? why : undefined} onClick={() => onPick(group, option.id)}>
              <span>{labelOf(option, kind)}</span>
              {note ? <span className="studio-soon">{note}</span> : null}
              {tip ? <span className="studio-opt-tip">{tip}</span> : null}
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
                <Button onClick={() => onPickImage(input.key)}>{input.key === "logo" ? (value ? "Choose another logo…" : "Choose logo…") : value ? "Choose another picture" : "Choose a picture"}</Button>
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

/**
 * The numbers of a section that the list says to show (the song's volume), each as a slider between two words ("Quieter", "Louder"): no figures and no units.
 * A slider is switched off while nothing chosen uses it, and says so. The numbers that are not shown keep the values the clip has.
 */
export function Numbers({ section, choice, onChange }: { section: StyleSection; choice: StyleChoice; onChange: (next: StyleChoice) => void }) {
  const base = useId();
  const numbers = numbersOf(section, choice).filter(({ spec }) => spec.shown !== false);
  if (numbers.length === 0) return null;
  return (
    <div className="studio-sliders">
      {numbers.map(({ spec, used }) => {
        const id = `${base}-${spec.id}`;
        return (
          <div key={spec.id} className={used ? "studio-slider" : "studio-slider off"}>
            <label htmlFor={id}>{spec.label}</label>
            <div className="studio-slider-row">
              <span className="muted small" aria-hidden>{spec.low}</span>
              <input id={id} type="range" min={spec.min} max={spec.max} step={spec.max - spec.min > 20 ? 1 : 0.5} value={numberValue(choice, spec)} disabled={!used} aria-valuetext={sliderWords(spec.min, spec.max, numberValue(choice, spec), spec.low, spec.high)} aria-describedby={used ? undefined : `${id}-off`} onChange={(e) => onChange(withNumber(choice, spec, Number(e.target.value)))} />
              <span className="muted small" aria-hidden>{spec.high}</span>
            </div>
            {used ? null : <span id={`${id}-off`} className="small">Nothing to set: what is chosen above has no song.</span>}
          </div>
        );
      })}
    </div>
  );
}

/** What a slider's place is called for someone who cannot see it: the word of the end it is nearer, or the middle. */
function sliderWords(min: number, max: number, value: number, low = "Low", high = "High"): string {
  const share = (value - min) / (max - min);
  return share < 0.2 ? low : share > 0.8 ? high : share < 0.45 ? `Nearer ${low.toLowerCase()}` : share > 0.55 ? `Nearer ${high.toLowerCase()}` : "In the middle";
}

/**
 * Where the song of a clip comes from: the person's own song folder, or, when none is set, that clips have no music, with the button that sets one.
 * `folder`: undefined until the settings are read.
 */
export function SongSource({ folder, onChoose }: { folder: string | null | undefined; onChoose: () => void }) {
  if (folder === undefined) return null;
  if (folder) return <p className="muted small studio-song">Uses a song from your song folder.</p>;
  return (
    <div className="studio-song row" style={{ gap: 10, flexWrap: "wrap" }}>
      <span className="small">No song folder is set, so clips have no music.</span>
      <Button onClick={onChoose}>Choose music folder…</Button>
    </div>
  );
}
