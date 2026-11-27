import { memo, useId } from "react";
import type { StyleBlocked, StyleChoice, StyleGroup, StyleKind, StyleNumber, StyleSection } from "../../bridge/types";
import { smoothstep } from "@captions/ease.ts";
import { isPickable, numberValue, numbersOf, optionsFor, withNumber, type TypedInput } from "../../lib/studio";
import { Button } from "../../ui";

/**
 * The buttons of one group. An option that is not built yet is shown, switched off, with "Coming soon"; one that does not go with the rest of the choice is
 * switched off too, with the reason. `labelled`: the group has its name above it (not when the section already says it). Drawn again only when its own props
 * change, so `onPick` and `blocked` must be the same from one render to the next.
 */
export const OptionGroup = memo(function OptionGroup({ group, kind, choice, labelled, blocked = NOT_BLOCKED, onPick, extra }: { group: StyleGroup; kind: StyleKind; choice: StyleChoice; labelled: boolean; blocked?: StyleBlocked[]; onPick: (group: StyleGroup, option: string) => void; extra?: React.ReactNode }) {
  const options = optionsFor(group, kind);
  if (options.length === 0) return null;
  // An option that does not go with the rest of the choice is switched off, and the group says why (once for each reason).
  const mine = blocked.filter((entry) => entry.group === group.id);
  const reasons = [...new Set(mine.map((entry) => `${entry.reason} ${entry.fix}`))].map((reason) => ({ reason, names: mine.filter((entry) => `${entry.reason} ${entry.fix}` === reason).map((entry) => options.find((option) => option.id === entry.option)?.label ?? entry.option) }));
  return (
    <div className="studio-group">
      {labelled ? <p className="studio-glabel">{group.label}</p> : null}
      <div className="studio-opts" role="group" aria-label={group.label}>
        {options.map((option) => {
          const switchedOff = mine.find((entry) => entry.option === option.id);
          const pickable = isPickable(option, kind) && !switchedOff;
          return (
            <button key={option.id} type="button" className="studio-opt" aria-pressed={choice[group.id] === option.id} disabled={!pickable} title={switchedOff ? `${switchedOff.reason} ${switchedOff.fix}` : undefined} onClick={() => onPick(group, option.id)}>
              <span>{kind === "gaming" && option.gaming_label ? option.gaming_label : option.label}</span>
              {pickable ? null : <span className="studio-soon">{switchedOff ? "Not with your choices" : "Coming soon"}</span>}
            </button>
          );
        })}
      </div>
      {reasons.map(({ reason, names }) => (
        <p key={reason} className="muted small">
          {names.join(", ")} {names.length === 1 ? "is" : "are"} switched off. {reason}
        </p>
      ))}
      {group.hint ? <p className="muted small">{group.hint}</p> : null}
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

/** The music's numbers, with the volume line the song would follow. The preview has no song, so the line is what it shows of the music. */
export function MusicNumbers({ section, choice, onChange, seconds }: { section: StyleSection; choice: StyleChoice; onChange: (next: StyleChoice) => void; seconds?: number }) {
  const numbers = numbersOf(section, choice);
  if (numbers.length === 0) return null;
  return (
    <div className="stack" style={{ gap: 10 }}>
      <VolumeLine music={choice.music} choice={choice} specs={numbers.map((entry) => entry.spec)} seconds={seconds} />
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

/** How loud the song is across the clip: nothing, one quiet level, or quiet and then rising to the peak where the voice ends (dB against the voice; the line is drawn as the engine mixes it, eased). */
function VolumeLine({ music, choice, specs, seconds }: { music: string; choice: StyleChoice; specs: StyleNumber[]; seconds?: number }) {
  // The height is dB (the volume and the peak); the rise is seconds along the clip.
  const levels = specs.filter((spec) => spec.id !== "rise");
  const low = Math.min(...levels.map((spec) => spec.min));
  const high = Math.max(...levels.map((spec) => spec.max));
  const y = (value: number) => HEIGHT - 6 - ((value - low) / (high - low)) * (HEIGHT - 14);
  const of = (id: StyleNumber["id"]) => numberValue(choice, { id });
  const spec = (id: StyleNumber["id"]) => specs.find((one) => one.id === id);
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
  const unit = (id: StyleNumber["id"]) => spec(id)?.unit ?? "";
  const words =
    music === "none"
      ? "No music: the voice alone."
      : music === "rise"
        ? `Stays at ${volume} ${unit("volume")} (no louder than that, quieter for a calm clip), then over the last ${rise} ${unit("rise")} rises to ${peak} ${unit("peak")}. Under spoken words it rises only a little, so the voice stays clear; the rest comes in the pauses and after the last word.`
        : `A song picked to fit the mood stays at ${volume} ${unit("volume")} at most all the way through.`;
  return (
    <div className="studio-curve">
      <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="img" aria-label={words}>
        <line x1="0" y1={floor} x2={WIDTH} y2={floor} stroke="var(--border-strong)" strokeWidth="1" />
        <path d={`${line} L${WIDTH} ${floor} L0 ${floor} Z`} fill="var(--accent-soft)" stroke="none" />
        <path d={line} fill="none" stroke="var(--accent)" strokeWidth="2.5" strokeLinejoin="round" />
        <text x="2" y="10" fontSize="9" fill="var(--text-2)">song volume</text>
        <text x={WIDTH - 2} y={HEIGHT - 0.5} fontSize="9" fill="var(--text-2)" textAnchor="end">{Math.round(clipLength)} s</text>
      </svg>
      <p className="muted small">{words} The preview has no song; the line shows what the music does.</p>
    </div>
  );
}
