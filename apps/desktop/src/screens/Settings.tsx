import { useCallback, useEffect, useRef, useState } from "react";
import type { AppInfo, ChatModel, MusicFolderStatus, Problem, Settings as SettingsData, Thinking, ThinkingOption, ThisMac, VideosAtOnce } from "../bridge/types";
import { useBridge, useSpeechSources } from "../context";
import { chatChoice, chatModelLine, modelLine } from "../lib/cost";
import { has, isCloud } from "../lib/cloud";
import { toProblem } from "../lib/problem";
import { SwearSelect } from "../lib/swears";
import { Reveal } from "../ui/web";
import { Button, Card, ErrorNotice, PageHeader, Setting, Switch } from "../ui";
import { AboutCard, Licences } from "./About";
import { InstagramCard } from "./InstagramCard";
import { BoostLimitCard } from "./posted/BoostLimitCard";
import { CreditsCard } from "./CreditsCard";
import { StorageCard } from "./StorageCard";
import { UsageCard } from "./Usage";
import { musicEnabled } from "../lib/flags";

/** Keeps the settings, saving each change at once (a slider waits a moment for the person to let go). */
function useSettings(setProblem: (problem: Problem | null) => void) {
  const bridge = useBridge();
  const [settings, setSettings] = useState<SettingsData | null>(null);
  const [saved, setSaved] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const latest = useRef<SettingsData | null>(null);

  useEffect(() => {
    void bridge.getSettings().then((loaded) => {
      latest.current = loaded;
      setSettings(loaded);
    }, (thrown) => setProblem(toProblem(thrown)));
    return () => clearTimeout(timer.current);
  }, [bridge, setProblem]);

  const update = useCallback(
    (patch: Partial<SettingsData>) => {
      if (!latest.current) return;
      const next = { ...latest.current, ...patch };
      latest.current = next;
      setSettings(next);
      clearTimeout(timer.current);
      timer.current = setTimeout(() => {
        bridge.saveSettings(next).then(
          () => {
            setProblem(null);
            setSaved(true);
            setTimeout(() => setSaved(false), 1500);
          },
          (thrown) => setProblem(toProblem(thrown)),
        );
      }, 250);
    },
    [bridge, setProblem],
  );

  return { settings, update, saved };
}

/** Which model one thinking provider uses. The model is always passed on, so the app never runs the plan's priciest one by surprise. */
function ModelSetting({ option: whole, saved, onChange }: { option: ThinkingOption; saved: string | undefined; onChange: (model: string) => void }) {
  // Picking clips is what this menu is for: a model made only for quick checks is left out of it.
  const option = { ...whole, models: whole.models.filter((choice) => !choice.jobs || choice.jobs.includes("pick")) };
  const title = `${option.label} model`;
  const [showOlder, setShowOlder] = useState(false);
  // A service set up by hand has no list: its model is typed.
  if (option.models.length === 0) {
    return (
      <Setting title={title} help="The model name the service expects.">
        <input className="field" aria-label={title} spellCheck={false} value={saved ?? option.model ?? ""} onChange={(event) => onChange(event.target.value)} />
      </Setting>
    );
  }
  const value = saved ?? option.models[0].id;
  const note = option.models.find((choice) => choice.id === value)?.note;
  const hasOlder = option.models.some((choice) => choice.older);
  // An older model that is chosen is always listed, so the menu never shows a blank.
  const older = showOlder || option.models.some((choice) => choice.older && choice.id === value);
  const shown = option.models.filter((choice) => !choice.older || older);
  return (
    <Setting title={title} help={option.id === "claude" ? "Opus uses your plan fastest." : note}>
      <select className="field" aria-label={title} value={value} onChange={(event) => onChange(event.target.value)}>
        {shown.map((choice) => (
          <option key={choice.id} value={choice.id} title={choice.note}>
            {modelLine(choice, option.models)}
          </option>
        ))}
      </select>
      {hasOlder ? (
        <Button variant="plain" onClick={() => setShowOlder(!older)}>
          {older ? "Hide older models" : "Show older models"}
        </Button>
      ) : null}
    </Setting>
  );
}

/** The API key of one service (Anthropic, Gemini, OpenRouter), typed here on your own computer. The service is asked whether it works before the key is kept. */
function KeyEntry({ option, onChanged, onProblem }: { option: ThinkingOption; onChanged: () => void; onProblem: (problem: Problem | null) => void }) {
  const bridge = useBridge();
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const saved = option.state === "ready";
  const title = `${option.label} key`;
  async function run(work: () => Promise<unknown>) {
    setBusy(true);
    onProblem(null);
    try {
      await work();
      setKey("");
      onChanged();
    } catch (thrown) {
      onProblem(toProblem(thrown));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Setting title={title} help={saved ? "A key is saved. It is not shown again." : "Paste your API key to use this service. It is kept in the Mac's Keychain (or Clipkit's encrypted file), never in a plain file."}>
      {saved ? (
        <Button variant="plain" disabled={busy} onClick={() => void run(() => bridge.removeAiKey(option.id))}>
          Remove key
        </Button>
      ) : (
        <>
          <input className="field" type="password" aria-label={title} autoComplete="off" spellCheck={false} placeholder="Paste the key" value={key} onChange={(event) => setKey(event.target.value)} />
          <Button disabled={busy || !key.trim()} onClick={() => void run(() => bridge.saveAiKey(option.id, key.trim()))}>
            {busy ? "Checking…" : "Save key"}
          </Button>
        </>
      )}
    </Setting>
  );
}

const AT_ONCE: [VideosAtOnce, string][] = [["auto", "Auto"], ["1", "1"], ["2", "2"]];

/** How many videos are rendered at once, what this Mac is, and what Auto means on it. Choosing 2 on a Mac where Auto is 1 says why that may be slower. */
function AtOnceSetting({ value, mac, onChange }: { value: VideosAtOnce; mac: ThisMac | null; onChange: (next: VideosAtOnce) => void }) {
  return (
    <>
      <Setting
        title="Videos made at the same time"
        help={
          <>
            {mac ? <>{mac.line}<br /></> : null}
            {value === "auto" && mac ? <>Auto means {mac.auto} here. {mac.auto_why}<br /></> : null}
            Downloading, writing down what is said and picking clips already overlap. This only limits how many videos are being rendered at once.
          </>
        }
      >
        <div className="segmented" role="group" aria-label="Videos made at the same time">
          {AT_ONCE.map(([id, label]) => (
            <button key={id} type="button" aria-pressed={value === id} onClick={() => onChange(id)}>
              {label}
            </button>
          ))}
        </div>
      </Setting>
      {value === "2" && mac?.warn_two ? (
        <div className="notice">
          <div>{mac.warn_two}</div>
        </div>
      ) : null}
    </>
  );
}

export function Settings({ onOpenSetup }: { onOpenSetup: () => void }) {
  const bridge = useBridge();
  const [problem, setProblem] = useState<Problem | null>(null);
  const { settings, update, saved } = useSettings(setProblem);
  const { sources } = useSpeechSources();
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [thinking, setThinking] = useState<Thinking | null>(null);
  const [licences, setLicences] = useState(false);
  const [chatModels, setChatModels] = useState<ChatModel[]>([]);
  const [music, setMusic] = useState<MusicFolderStatus | null>(null);
  const [mac, setMac] = useState<ThisMac | null>(null);

  useEffect(() => {
    const fail = (thrown: unknown) => setProblem(toProblem(thrown));
    void bridge.chatModels().then(setChatModels, fail);
    void bridge.appInfo().then(setInfo, fail);
    void bridge.checkThinking(false).then(setThinking, fail);
    void bridge.thisMac().then(setMac, fail);
  }, [bridge]);

  // What the music folder holds, read again whenever a change has been saved.
  useEffect(() => {
    void bridge.musicFolderStatus().then(setMusic, (thrown) => setProblem(toProblem(thrown)));
  }, [bridge, saved]);

  if (licences) return <Licences onBack={() => setLicences(false)} />;
  if (!settings || !info) return <div className="page">{problem ? <ErrorNotice problem={problem} /> : null}</div>;

  const exportFolder = settings.export_folder ?? info.default_export_folder;
  // Every choice is listed; the ones not set up yet show why and can't be picked, so the menu never looks broken.
  const speechChoices = sources;
  const cloud = !has("aiSetup");
  const thinkingChoices = (thinking?.options ?? []).filter((option) => !cloud || option.state === "ready");
  const chatValue = chatModels.find((choice) => choice.id === (settings.chat_provider && settings.chat_provider !== "claude" ? `${settings.chat_provider}:${settings.chat_model}` : settings.chat_model))?.id ?? chatModels[0]?.id ?? "";
  const refreshThinking = () => void bridge.checkThinking(false).then(setThinking, (thrown) => setProblem(toProblem(thrown)));
  function chooseChat(id: string) {
    const choice = chatModels.find((candidate) => candidate.id === id);
    if (choice) {
      const picked = chatChoice(choice);
      update({ chat_model: picked.model, chat_provider: picked.provider });
    }
  }

  async function chooseFolder() {
    try {
      const chosen = await bridge.chooseFolder(exportFolder);
      if (chosen) update({ export_folder: chosen });
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  async function chooseMusicFolder() {
    try {
      const chosen = await bridge.chooseFolder(settings?.music_folder ?? null);
      if (chosen) update({ music_folder: chosen });
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  return (
    <div className="page">
      <div className="row spread">
        <PageHeader title="Settings" />
        <span className={`saved ${saved ? "show" : ""}`} role="status">
          {saved ? "Saved" : ""}
        </span>
      </div>
      {problem ? <ErrorNotice problem={problem} /> : null}

      {isCloud() ? <CreditsCard /> : null}

      <Card>
        {has("aiSetup") ? (
          <Setting title="Speech model" help="What turns speech into words.">
            <select className="field" aria-label="Speech model" value={settings.speech_model ?? ""} onChange={(event) => update({ speech_model: event.target.value || null })}>
              <option value="">Automatic (first one that is ready)</option>
              {speechChoices.map((source) => (
                <option key={source.id} value={source.id} disabled={!source.ready}>
                  {source.ready ? source.label : `${source.label} (not set up)`}
                </option>
              ))}
            </select>
          </Setting>
        ) : null}
        <Setting title="Thinking model" help="What picks the clips.">
          <select className="field" aria-label="Thinking model" value={settings.thinking_model ?? ""} onChange={(event) => update({ thinking_model: event.target.value || null })}>
            <option value="">{cloud ? "Automatic" : "Automatic (Claude Code first, then Codex, then your API keys)"}</option>
            {thinkingChoices.map((option) => (
              <option key={option.id} value={option.id} disabled={option.state !== "ready"}>
                {option.state === "ready" ? option.label : `${option.label} (not set up)`}
              </option>
            ))}
          </select>
        </Setting>
        {chatModels.length > 0 ? (
          <Setting title="Chat editing model" help={chatModels.find((choice) => choice.id === chatValue)?.note}>
            <select className="field" aria-label="Chat editing model" value={chatValue} onChange={(event) => chooseChat(event.target.value)}>
              {chatModels.map((choice) => (
                <option key={choice.id} value={choice.id} title={choice.note}>
                  {chatModelLine(choice)}
                </option>
              ))}
            </select>
          </Setting>
        ) : null}
        {thinkingChoices.map((option) => (
          <ModelSetting key={option.id} option={option} saved={settings.thinking_models[option.id]} onChange={(model) => update({ thinking_models: { ...settings.thinking_models, [option.id]: model } })} />
        ))}
        {thinkingChoices.filter((option) => option.key_here).map((option) => (
          <KeyEntry key={option.id} option={option} onChanged={() => { refreshThinking(); void bridge.chatModels().then(setChatModels, (thrown) => setProblem(toProblem(thrown))); }} onProblem={setProblem} />
        ))}
      </Card>

      <Card>
        {has("exportFolder") ? (
          <Setting title="Export folder" help={<span className="path selectable" title={exportFolder}>{exportFolder}</span>}>
            {settings.export_folder ? (
              <Button variant="plain" onClick={() => update({ export_folder: null })}>
                Use default
              </Button>
            ) : null}
            <Button onClick={() => void chooseFolder()}>Choose…</Button>
          </Setting>
        ) : null}
        {musicEnabled() ? (
          <Setting title="My music folder" help={<MusicFolderHelp folder={settings.music_folder} status={music} />}>
            {settings.music_folder ? (
              <Button variant="plain" onClick={() => update({ music_folder: null })}>
                Remove
              </Button>
            ) : null}
            <Button onClick={() => void chooseMusicFolder()}>Choose…</Button>
          </Setting>
        ) : null}
        <Setting title="Swear words" help="Nothing is censored unless you choose it. This is the starting choice for new videos; you can change it for one video in More options, or for all its clips on the Results screen.">
          <SwearSelect label="Swear words" value={settings.swears} onChange={(swears) => update({ swears })} />
        </Setting>
        <Setting title="Sound effects" help="Short sounds on the moments that matter. Off until you turn them on.">
          <Switch checked={settings.sounds_on} onChange={(on) => update({ sounds_on: on })} label="Sound effects" />
        </Setting>
        <Setting title="Sound volume" help={settings.sounds_on ? `${Math.round(settings.sounds_volume * 100)}%` : "Turn sound effects on to change this."}>
          <input
            type="range"
            min={0}
            max={2}
            step={0.05}
            style={{ width: 180 }}
            aria-label="Sound volume"
            disabled={!settings.sounds_on}
            value={settings.sounds_volume}
            onChange={(event) => update({ sounds_volume: Number(event.target.value) })}
          />
        </Setting>
      </Card>

      {has("machineLoad") ? (
        <Card>
          <AtOnceSetting value={settings.videos_at_once} mac={mac} onChange={(videos_at_once) => update({ videos_at_once })} />
        </Card>
      ) : null}

      <InstagramCard />
      <BoostLimitCard />

      <UsageCard />

      <StorageCard />

      {has("localPaths") ? <Card>
        <h3 style={{ marginBottom: 10 }}>Where things are kept</h3>
        {[
          ["Settings", info.home],
          ["Speech models", info.models_folder],
          ["Each video’s work folder", info.videos_folder],
        ].map(([title, path]) => (
          <Setting key={path} title={title} help={<span className="path selectable" title={path}>{path}</span>}>
            <Reveal path={path} onProblem={setProblem} />
          </Setting>
        ))}
      </Card> : null}

      {has("aiSetup") ? <Card>
        <Setting title="Checklist" help="Checks the speech key, Claude Code, your music folder, the disk and the app’s programs, and helps you fix what is missing.">
          <Button onClick={onOpenSetup}>Open checklist</Button>
        </Setting>
      </Card> : null}

      <AboutCard onOpenLicences={() => setLicences(true)} />
    </div>
  );
}

/** Says what the music folder holds: how many songs, and how many fit each mood; or that without one the clips have no music. */
function MusicFolderHelp({ folder, status }: { folder: string | null; status: MusicFolderStatus | null }) {
  if (!folder) return <span>Your own songs, for the music under the clips. No folder is chosen, so clips have no music.</span>;
  const path = <span className="path selectable" title={folder}>{folder}</span>;
  if (!status) return path;
  if (!status.found) return <>{path}<br />This folder is not there. Choose it again, or plug the drive back in.</>;
  if (status.songs === 0) return <>{path}<br />No songs found in it. Put sound files (m4a, mp3, wav) in the folder.</>;
  const moods = status.by_mood.filter(([, count]) => count > 0).map(([mood, count]) => `${mood} ${count}`).join(", ");
  return <>{path}<br />{status.songs === 1 ? "1 song" : `${status.songs} songs`} found: {moods}.</>;
}
