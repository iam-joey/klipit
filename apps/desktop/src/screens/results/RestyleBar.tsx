import { useState } from "react";
import type { Card, Choices, RestyleOptions, SwearMode } from "../../bridge/types";
import { restyleChanges } from "../../lib/results";
import { SwearSelect } from "../../lib/swears";
import { Button, Card as Panel, Switch } from "../../ui";

/** Changes the look of every clip at once. The clips are drawn again; the model is not asked again. */
export function RestyleBar({ cards, choices, onApply }: { cards: Card[]; choices: Choices | null; onApply: (changes: RestyleOptions) => void }) {
  // The clips of a video all do the same about swear words, so the first says.
  const was = { soundsOn: cards.length > 0 && cards.every((card) => card.sounds_on), volume: 1, swears: cards[0]?.swears ?? "show" };
  const [layout, setLayout] = useState("");
  const [style, setStyle] = useState("");
  const [soundsOn, setSoundsOn] = useState(was.soundsOn);
  const [volume, setVolume] = useState(was.volume);
  const [swears, setSwears] = useState<SwearMode>(was.swears);
  const changes = restyleChanges({ layout, style, soundsOn, volume, swears }, was);
  const changed = Object.keys(changes).length > 0;

  return (
    <Panel>
      <div className="stack">
        <div>
          <h2>Change the look of all clips</h2>
          <p className="muted small">Your clips are drawn again with the new look. This is quick and does not ask the model anything.</p>
        </div>
        <div className="toolbar">
          <label className="labelled">
            <span>Layout</span>
            <select className="field" value={layout} onChange={(e) => setLayout(e.target.value)} aria-label="Layout for all clips">
              <option value="">Keep as it is</option>
              <option value="auto">Automatic</option>
              {choices?.layouts.map((c) => (
                <option key={c.id} value={c.id}>{c.label}</option>
              ))}
            </select>
          </label>
          <label className="labelled">
            <span>Caption style</span>
            <select className="field" value={style} onChange={(e) => setStyle(e.target.value)} aria-label="Caption style for all clips">
              <option value="">Keep as it is</option>
              {choices?.styles.map((c) => (
                <option key={c.id} value={c.id}>{c.label}</option>
              ))}
            </select>
          </label>
          <label className="labelled">
            <span>Swear words</span>
            <SwearSelect label="Swear words for all clips" value={swears} onChange={setSwears} />
          </label>
          <div className="labelled">
            <span>Sound effects</span>
            <div className="row">
              <Switch checked={soundsOn} onChange={setSoundsOn} label="Sound effects for all clips" />
              <input type="range" min={0} max={2} step={0.1} style={{ width: 110 }} value={volume} disabled={!soundsOn} onChange={(e) => setVolume(Number(e.target.value))} aria-label="Sound effects volume for all clips" />
            </div>
          </div>
          <Button variant="primary" disabled={!changed} onClick={() => onApply(changes)} style={{ alignSelf: "flex-end" }}>
            Apply to all clips
          </Button>
        </div>
      </div>
    </Panel>
  );
}
