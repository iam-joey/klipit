import { useState } from "react";
import type { Card, Choices, RestyleOptions, SwearMode } from "../../bridge/types";
import { hasMature, restyleChanges } from "../../lib/results";
import { SwearSelect } from "../../lib/swears";
import { Button, Card as Panel, Switch } from "../../ui";
import { musicEnabled } from "../../lib/flags";

/**
 * Changes the look of every clip at once, and whether they have music. The clips are drawn again; the model is not asked again.
 *
 * The hook (a gaming video's clips opening with their best 5 seconds) has a switch for gaming videos only (`gaming`). It is on when any clip has it, so that off takes
 * it off them all.
 *
 * The 18+ blur has a switch only when some clip of the video has 18+ parts (nudity or sexual content the model found in the frames). It is on when any clip that has some
 * blurs them, so that off shows them on every clip.
 *
 * Songs come only from the person's music folder, so with none set (`hasMusicFolder`) the music cannot be turned on, only off.
 */
export function RestyleBar({ cards, choices, gaming, hasMusicFolder, onChooseMusicFolder, onApply }: { cards: Card[]; gaming: boolean; choices: Choices | null; hasMusicFolder: boolean; onChooseMusicFolder: () => void; onApply: (changes: RestyleOptions) => void }) {
  // The clips of a video all do the same about swear words, so the first says. The music is on when any clip has a song, so that off takes them all off.
  const was = { soundsOn: cards.length > 0 && cards.every((card) => card.sounds_on), volume: 1, musicOn: cards.some((card) => card.music_on), hookOn: cards.some((card) => card.hook_on), blurOn: cards.some((card) => card.blur_mature === true), swears: cards[0]?.swears ?? "show" };
  const [layout, setLayout] = useState("");
  const [style, setStyle] = useState("");
  const [soundsOn, setSoundsOn] = useState(was.soundsOn);
  const [volume, setVolume] = useState(was.volume);
  const [musicOn, setMusicOn] = useState(was.musicOn);
  const [hookOn, setHookOn] = useState(was.hookOn);
  const [blurOn, setBlurOn] = useState(was.blurOn);
  const anyMature = cards.some(hasMature);
  const [swears, setSwears] = useState<SwearMode>(was.swears);
  const changes = restyleChanges({ layout, style, soundsOn, volume, musicOn, hookOn, blurOn, swears }, was);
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
          {musicEnabled() ? (
            <div className="labelled">
              <span>Music</span>
              <div className="row">
                <Switch checked={musicOn} onChange={setMusicOn} disabled={!hasMusicFolder && !was.musicOn} label="Music for all clips" />
              </div>
            </div>
          ) : null}
          {gaming ? (
            <div className="labelled">
              <span>Hook</span>
              <div className="row">
                <Switch checked={hookOn} onChange={setHookOn} label="Hook at the start" />
              </div>
              <p className="muted small">Shows the clip's best 5 seconds first, then plays it from the start.</p>
            </div>
          ) : null}
          {anyMature ? (
            <div className="labelled">
              <span>18+</span>
              <div className="row">
                <Switch checked={blurOn} onChange={setBlurOn} label="Blur 18+ parts" />
              </div>
              <p className="muted small">Blurs the game picture where it shows nudity or sexual content. The camera and the title stay sharp.</p>
            </div>
          ) : null}
          <Button variant="primary" disabled={!changed} onClick={() => onApply(changes)} style={{ alignSelf: "flex-end" }}>
            Apply to all clips
          </Button>
        </div>
        {musicEnabled() && !hasMusicFolder ? (
          <div className="row spread">
            <p className="muted small">No music folder is set, so clips cannot be given a song. Choose a folder of your songs to turn music on.</p>
            <Button onClick={onChooseMusicFolder}>Choose music folder…</Button>
          </div>
        ) : null}
      </div>
    </Panel>
  );
}
