import { useId } from "react";
import type { StyleChoice, StyleGroup, StyleKind, StyleNumber, StyleSection } from "../../bridge/types";
import { HANDLE_LONGEST, SUB_LINE_LONGEST, isPickable, mappingOf, numberValue, numbersOf, optionsFor, withNumber } from "../../lib/studio";

/** The buttons of one group. An option that is not built yet is shown, switched off, with "Coming soon". */
export function OptionGroup({ group, kind, choice, onPick, extra }: { group: StyleGroup; kind: StyleKind; choice: StyleChoice; onPick: (option: string) => void; extra?: React.ReactNode }) {
  const options = optionsFor(group, kind);
  if (options.length === 0) return null;
  const label = group.id === "frame" || group.id === "template" ? null : group.label;
  return (
    <div className="studio-group">
      {label ? <p className="studio-glabel">{label}</p> : null}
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

/** What an option needs typed: the headline's second line, or the handle for the end card. Shown under the group whose chosen option asks for it. */
export function Typed({ group, choice, onChange }: { group: StyleGroup; choice: StyleChoice; onChange: (patch: Partial<StyleChoice>) => void }) {
  const id = useId();
  const mapping = mappingOf(group.options.find((option) => option.id === choice[group.id]));
  if (mapping?.title?.mode === "sub") {
    return (
      <label className="studio-typed" htmlFor={id}>
        <span>Second line under the headline</span>
        <input id={id} className="field" maxLength={SUB_LINE_LONGEST} placeholder="For example: From the full episode" value={choice.subLine ?? ""} onChange={(e) => onChange({ subLine: e.target.value })} />
        <span className="muted small">{(choice.subLine ?? "").length} of {SUB_LINE_LONGEST} letters. The same second line goes on every clip you apply this to.</span>
      </label>
    );
  }
  if (mapping?.end_card) {
    return (
      <label className="studio-typed" htmlFor={id}>
        <span>Your handle</span>
        <input id={id} className="field" maxLength={HANDLE_LONGEST} placeholder="@yourname" value={choice.handle ?? ""} onChange={(e) => onChange({ handle: e.target.value })} />
        <span className="muted small">Shown on a black card after the clip.</span>
      </label>
    );
  }
  return null;
}

/** The three numbers of the music, with the volume line the song would follow. The preview has no song, so the line is what it shows of the music. */
export function MusicNumbers({ section, choice, onChange }: { section: StyleSection; choice: StyleChoice; onChange: (next: StyleChoice) => void }) {
  const numbers = numbersOf(section, choice);
  if (numbers.length === 0) return null;
  const level = (id: StyleNumber["id"]) => numberValue(choice, { id });
  return (
    <div className="stack" style={{ gap: 10 }}>
      <VolumeLine music={choice.music} volume={level("volume")} peak={level("peak")} rise={level("rise")} />
      <div className="studio-sliders">
        {numbers.map(({ spec, used }) => (
          <label key={spec.id}>
            <span>
              {spec.label} <output>{numberValue(choice, spec)} {spec.unit}</output>
            </span>
            <input type="range" min={spec.min} max={spec.max} step={1} value={numberValue(choice, spec)} disabled={!used} aria-label={`${spec.label} (${spec.unit})`} onChange={(e) => onChange(withNumber(choice, spec, Number(e.target.value)))} />
          </label>
        ))}
      </div>
    </div>
  );
}

const WIDTH = 320;
const HEIGHT = 70;

/** How loud the song is across the clip: nothing, one quiet level, or quiet and then louder at the end. */
function VolumeLine({ music, volume, peak, rise }: { music: string; volume: number; peak: number; rise: number }) {
  const y = (percent: number) => HEIGHT - 6 - (percent / 100) * (HEIGHT - 14);
  const clipLength = 30;
  const flat = `M0 ${y(volume)} L${WIDTH} ${y(volume)}`;
  const line =
    music === "none"
      ? `M0 ${y(0)} L${WIDTH} ${y(0)}`
      : music === "rise"
        ? `M0 ${y(volume)} L${(WIDTH * (clipLength - rise)) / clipLength} ${y(volume)} L${WIDTH} ${y(peak)}`
        : flat;
  const words = music === "none" ? "No music: the voice alone." : music === "rise" ? `Quiet under the voice at ${volume}%, rising to ${peak}% over the last ${rise} seconds.` : "A song picked to fit the mood plays quietly under the voice, all the way through.";
  return (
    <div className="studio-curve">
      <svg viewBox={`0 0 ${WIDTH} ${HEIGHT}`} role="img" aria-label={words}>
        <line x1="0" y1={y(0)} x2={WIDTH} y2={y(0)} stroke="var(--border-strong)" strokeWidth="1" />
        <path d={`${line} L${WIDTH} ${y(0)} L0 ${y(0)} Z`} fill="var(--accent-soft)" stroke="none" />
        <path d={line} fill="none" stroke="var(--accent)" strokeWidth="2.5" strokeLinejoin="round" />
        <text x="2" y="10" fontSize="9" fill="var(--text-2)">song volume</text>
      </svg>
      <p className="muted small">{words} The preview has no song; the line shows what the music does.</p>
    </div>
  );
}
