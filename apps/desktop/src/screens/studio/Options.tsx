import { useId } from "react";
import type { StyleChoice, StyleGroup, StyleKind, StyleNumber, StyleSection } from "../../bridge/types";
import { isPickable, numberValue, numbersOf, optionsFor, withNumber, type TypedInput } from "../../lib/studio";
import { Button } from "../../ui";

/** The buttons of one group. An option that is not built yet is shown, switched off, with "Coming soon". */
/** `labelled`: the group has its name above it (not when the section already says it). */
export function OptionGroup({ group, kind, choice, labelled, onPick, extra }: { group: StyleGroup; kind: StyleKind; choice: StyleChoice; labelled: boolean; onPick: (option: string) => void; extra?: React.ReactNode }) {
  const options = optionsFor(group, kind);
  if (options.length === 0) return null;
  return (
    <div className="studio-group">
      {labelled ? <p className="studio-glabel">{group.label}</p> : null}
      <div className="studio-opts" role="group" aria-label={group.label}>
        {options.map((option) => {
          const pickable = isPickable(option, kind);
          return (
            <button key={option.id} type="button" className="studio-opt" aria-pressed={choice[group.id] === option.id} disabled={!pickable} onClick={() => onPick(option.id)}>
              <span>{kind === "gaming" && option.gaming_label ? option.gaming_label : option.label}</span>
              {pickable ? null : <span className="studio-soon">Coming soon</span>}
            </button>
          );
        })}
      </div>
      {group.hint ? <p className="muted small">{group.hint}</p> : null}
      {extra}
    </div>
  );
}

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

/** The music's numbers, with the volume line the song would follow. The preview has no song, so the line is what it shows of the music. */
export function MusicNumbers({ section, choice, onChange }: { section: StyleSection; choice: StyleChoice; onChange: (next: StyleChoice) => void }) {
  const numbers = numbersOf(section, choice);
  if (numbers.length === 0) return null;
  return (
    <div className="stack" style={{ gap: 10 }}>
      <VolumeLine music={choice.music} choice={choice} specs={numbers.map((entry) => entry.spec)} />
      <div className="studio-sliders">
        {numbers.map(({ spec, used }) => (
          <label key={spec.id}>
            <span>
              {spec.label} <output>{numberValue(choice, spec)} {spec.unit}</output>
            </span>
            <input type="range" min={spec.min} max={spec.max} step={spec.max - spec.min > 20 ? 1 : 0.5} value={numberValue(choice, spec)} disabled={!used} aria-label={`${spec.label} (${spec.unit})`} onChange={(e) => onChange(withNumber(choice, spec, Number(e.target.value)))} />
          </label>
        ))}
      </div>
    </div>
  );
}

const WIDTH = 320;
const HEIGHT = 70;

/** How loud the song is across the clip: nothing, one quiet level, or quiet and then louder at the end. The scale is the numbers' own range, in their own unit. */
function VolumeLine({ music, choice, specs }: { music: string; choice: StyleChoice; specs: StyleNumber[] }) {
  const low = Math.min(...specs.map((spec) => spec.min));
  const high = Math.max(...specs.map((spec) => spec.max));
  const y = (value: number) => HEIGHT - 6 - ((value - low) / (high - low)) * (HEIGHT - 14);
  const of = (id: StyleNumber["id"]) => numberValue(choice, { id });
  const spec = (id: StyleNumber["id"]) => specs.find((one) => one.id === id);
  const [volume, peak, rise] = [of("volume"), of("peak"), of("rise")];
  const clipLength = 30;
  const floor = y(low);
  const line =
    music === "none"
      ? `M0 ${floor} L${WIDTH} ${floor}`
      : music === "rise"
        ? `M0 ${y(volume)} L${(WIDTH * (clipLength - rise)) / clipLength} ${y(volume)} L${WIDTH} ${y(peak)}`
        : `M0 ${y(volume)} L${WIDTH} ${y(volume)}`;
  const words =
    music === "none"
      ? "No music: the voice alone."
      : music === "rise"
        ? `Starts at ${volume} ${spec("volume")?.unit ?? ""}, rises to ${peak} ${spec("peak")?.unit ?? ""} over the last ${rise} ${spec("rise")?.unit ?? "seconds"}.`
        : `A song picked to fit the mood stays at ${volume} ${spec("volume")?.unit ?? ""} all the way through.`;
  return (
    <div className="studio-curve">
      <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="img" aria-label={words}>
        <line x1="0" y1={floor} x2={WIDTH} y2={floor} stroke="var(--border-strong)" strokeWidth="1" />
        <path d={`${line} L${WIDTH} ${floor} L0 ${floor} Z`} fill="var(--accent-soft)" stroke="none" />
        <path d={line} fill="none" stroke="var(--accent)" strokeWidth="2.5" strokeLinejoin="round" />
        <text x="2" y="10" fontSize="9" fill="var(--text-2)">song volume</text>
      </svg>
      <p className="muted small">{words} The preview has no song; the line shows what the music does.</p>
    </div>
  );
}
