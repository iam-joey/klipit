import type { Choices } from "../../bridge/types";
import { languageChoices, type FindForm } from "../../lib/find";
import { SwearSelect } from "../../lib/swears";
import { useBridge } from "../../context";
import { Button, Switch } from "../../ui";

/** The options behind "More options". Everything here has a sensible default, so most people never open it. */
export function MoreOptions({ form, set, choices }: { form: FindForm; set: (patch: Partial<FindForm>) => void; choices: Choices | null }) {
  const bridge = useBridge();
  const fileName = form.subtitles.split("/").pop() ?? form.subtitles;
  return (
    <div className="form-grid">
      <label>
        <span>Shortest clip (seconds)</span>
        <input className="field" inputMode="numeric" placeholder="20" value={form.minLength} onChange={(e) => set({ minLength: e.target.value })} aria-label="Shortest clip in seconds" />
      </label>
      <label>
        <span>Longest clip (seconds)</span>
        <input className="field" inputMode="numeric" placeholder="60" value={form.maxLength} onChange={(e) => set({ maxLength: e.target.value })} aria-label="Longest clip in seconds" />
      </label>
      <label>
        <span>Look from (minutes:seconds)</span>
        <input className="field" placeholder="Start of the video" value={form.from} onChange={(e) => set({ from: e.target.value })} aria-label="Look from" />
      </label>
      <label>
        <span>Look until</span>
        <input className="field" placeholder="End of the video" value={form.to} onChange={(e) => set({ to: e.target.value })} aria-label="Look until" />
      </label>
      <label className="wide">
        <span>Tell it what to look for, in your own words</span>
        <input className="field" placeholder="For example: only the funny parts" value={form.instruction} onChange={(e) => set({ instruction: e.target.value })} aria-label="What to look for" />
      </label>
      <label>
        <span>Layout</span>
        <select className="field" value={form.layout} onChange={(e) => set({ layout: e.target.value })} aria-label="Layout">
          <option value="">Automatic</option>
          {choices?.layouts.map((c) => (
            <option key={c.id} value={c.id}>{c.label}</option>
          ))}
        </select>
      </label>
      <label>
        <span>Caption style</span>
        <select className="field" value={form.style} onChange={(e) => set({ style: e.target.value })} aria-label="Caption style">
          <option value="">Automatic</option>
          {choices?.styles.map((c) => (
            <option key={c.id} value={c.id}>{c.label}</option>
          ))}
        </select>
      </label>
      <label>
        <span>Cleanup</span>
        <select className="field" value={form.cleanup} onChange={(e) => set({ cleanup: e.target.value as FindForm["cleanup"] })} aria-label="Cleanup">
          <option value="auto">Automatic</option>
          <option value="pauses_and_fillers">Cut long pauses and “um”s</option>
          <option value="fillers_only">Cut only “um”s</option>
          <option value="nothing">Keep everything</option>
        </select>
      </label>
      <div className="labelled wide">
        <span>Your own subtitles</span>
        <div className="row spread">
          <span className="small" title={form.subtitles || undefined}>
            {form.subtitles ? fileName : <span className="muted">None: Clipkit listens to the video.</span>}
          </span>
          <div className="row" style={{ gap: 6 }}>
            {form.subtitles ? (
              <Button variant="plain" aria-label="Take the subtitle file out" onClick={() => set({ subtitles: "" })}>
                Remove
              </Button>
            ) : null}
            <Button aria-label={form.subtitles ? "Choose another subtitle file" : "Choose a subtitle file"} onClick={() => void bridge.chooseSubtitles().then((file) => file && set({ subtitles: file }), () => {})}>
              {form.subtitles ? "Choose another…" : "Choose a subtitle file…"}
            </Button>
          </div>
        </div>
        <span className="muted small">{form.subtitles ? "These words are used instead of listening to the video. The clips are cut from them, so they should be for this exact video." : "Already have accurate subtitles (a .srt or .vtt file)? Use them instead of having Clipkit listen. They should be for this exact video."}</span>
      </div>
      <label>
        <span>Spoken language</span>
        <select className="field" value={form.language} onChange={(e) => set({ language: e.target.value as FindForm["language"] })} aria-label="Spoken language">
          {languageChoices.map((c) => (
            <option key={c.id} value={c.id}>{c.label}</option>
          ))}
        </select>
      </label>
      <label>
        <span>Swear words</span>
        <SwearSelect label="Swear words" value={form.swears} onChange={(swears) => set({ swears })} />
      </label>
      <div className="labelled">
        <span>Sound effects</span>
        <div className="row">
          <Switch checked={form.soundsOn} onChange={(soundsOn) => set({ soundsOn })} label="Sound effects" />
          <input type="range" min={0} max={2} step={0.1} value={form.soundsVolume} disabled={!form.soundsOn} onChange={(e) => set({ soundsVolume: Number(e.target.value) })} aria-label="Sound effects volume" />
        </div>
      </div>
    </div>
  );
}
