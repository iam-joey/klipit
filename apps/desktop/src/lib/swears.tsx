// What the app can do about swear words. Nothing is censored unless the person chooses it: "show" is the default.

import type { SwearMode } from "../bridge/types";

export const SWEAR_CHOICES: { id: SwearMode; label: string }[] = [
  { id: "show", label: "Show as said" },
  { id: "star", label: "Star them in captions (f***)" },
  { id: "star_mute", label: "Star them and mute the word" },
  { id: "star_bleep", label: "Star them and bleep the word" },
];

/** The menu of choices, the same wherever it is asked. */
export function SwearSelect({ value, onChange, label }: { value: SwearMode; onChange: (mode: SwearMode) => void; label: string }) {
  return (
    <select className="field" aria-label={label} value={value} onChange={(event) => onChange(event.target.value as SwearMode)}>
      {SWEAR_CHOICES.map((choice) => (
        <option key={choice.id} value={choice.id}>{choice.label}</option>
      ))}
    </select>
  );
}
