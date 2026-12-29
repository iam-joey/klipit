// A stand-in for the engine, for developing the screens in a browser (`npm run dev:web`), for the front end's tests and
// for the screenshots of states that are hard to reach on a real Mac. It answers like the engine does, from memory.
// The scenario says where it starts: ?scenario=fresh|signed_out|at_limit|none|key_saved|downloading|paused|failed|ready
// and, for the Home and Results screens (the videos and jobs are in mockVideos.ts):
//   home | waiting | waiting_gaming | waiting_no_cam | cards | cards_720 | blocked
// the checklist (a first launch): all_good | low_disk | tools_broken | music_missing | music_ok | report_fails
// and a find that fails: fail_limit | fail_overloaded | fail_signed_out | fail_key | fail_no_key | fail_credit | fail_offline | fail_geo | fail_rate | fail_disk | fail_tool | fail_render
// ?freeze=1 stops everything that moves by itself; ?video=<key> opens a video's Results; ?studiolook=<address of a JSON file> gives the Style Studio
// the real data of a clip (what the engine's studio_look returns) instead of the invented, for pictures of real clips.

import { toProblem } from "../lib/problem";
import { createAboutMock } from "./mockAbout";
import { createChatMock } from "./mockChat";
import { createHealthMock } from "./mockHealth";
import { createBoostMock, type BoostScenario } from "./mockBoost";
import { createInstagramMock, type InstagramScenario } from "./mockInstagram";
import { FAILURES } from "./mockProblems";
import { createStudioMock } from "./mockStudio";
import { createVideoMock } from "./mockVideos";
import type {
  AppInfo,
  Bridge,
  ChatAvailability,
  DownloadState,
  EngineEvent,
  InstagramState,
  LocalModel,
  ModelChoice,
  Problem,
  Settings,
  SpeechSource,
  Thinking,
  ThinkingOption,
  ThinkingState,
} from "./types";

export type Scenario = "fresh" | "signed_out" | "at_limit" | "none" | "key_saved" | "downloading" | "paused" | "failed" | "ready" | "home" | "waiting" | "waiting_gaming" | "waiting_no_cam" | "cards" | "cards_720" | "blocked" | "stalled" | "update_ready"
  // The checklist (a first launch with the speech key saved): one thing wrong each, or the music folder in one state.
  | "all_good" | "low_disk" | "tools_broken" | "music_missing" | "music_ok" | "report_fails"
  // A find that fails the way the name says (see mockProblems.ts), on a Mac that is set up.
  | "fail_limit" | "fail_overloaded" | "fail_signed_out" | "fail_key" | "fail_no_key" | "fail_credit" | "fail_offline" | "fail_geo" | "fail_rate" | "fail_disk" | "fail_tool" | "fail_render";

/** The scenarios that start on a Mac that is already set up. */
const SET_UP: Scenario[] = [...(Object.keys(FAILURES) as Scenario[]), "ready", "home", "waiting", "waiting_gaming", "waiting_no_cam", "cards", "cards_720", "blocked", "stalled", "update_ready"];

/** The checklist scenarios start on a first launch where the speech key is already saved. */
const CHECKLIST: Scenario[] = ["all_good", "low_disk", "tools_broken", "music_missing", "music_ok", "report_fails"];

const MODEL_ID = "whisper-turbo-compressed";
const MODEL_BYTES = 574_000_000;

const info: AppInfo = {
  home: "/Users/you/Library/Application Support/Clipkit",
  models_folder: "/Users/you/Library/Application Support/Clipkit/models/speech",
  videos_folder: "/Users/you/Library/Application Support/Clipkit/videos",
  default_export_folder: "/Users/you/Movies/Clipkit",
};

const notSignedIn = (label: string, id: string): Problem => ({ code: "not_signed_in", message: `${label} is installed but not signed in.`, fix: `Run \`${id} login\` in a terminal.`, subject: id, detail: null });
const busy = (label: string, id: string): Problem => ({
  code: "busy",
  message: `${label} is not taking more requests right now.`,
  fix: `Wait a minute and try again. If it keeps happening, check the limits on the ${label} account.`,
  subject: id,
  detail: "You've hit your limit · resets 3pm",
});
const notInstalled = (label: string, id: string): Problem => ({ code: "not_installed", message: `${label} is not installed.`, fix: `Install ${label} and sign in to it.`, subject: id, detail: null });

const price = (id: string, label: string, input: number, output: number, cache_read: number | null = null) => ({ id, label, input, output, cache_read });
const claude = (p: ReturnType<typeof price>, note: string, older = false): ModelChoice => ({ id: p.id, label: p.label, note, price: p, older });
const OLDER = "An older model. The current ones are better or cheaper, unless you need this one.";
const CLAUDE_MODELS: ModelChoice[] = [
  claude(price("claude-sonnet-5-5", "Sonnet 5.5", 2, 10, 0.1), "Good at picking clips and light on your plan. Recommended."),
  claude(price("claude-haiku-5-5", "Haiku 5.5", 0.1, 0.5), "Fastest and lightest on your plan; picks can be a little rougher."),
  claude(price("claude-opus-5-5", "Opus 5.5", 4, 20, 0.2), "The strongest, but it uses your plan fastest."),
  claude(price("claude-fable-5-2", "Fable 5.2", 8, 40, 0.2), "The most capable and the most expensive: it uses your plan fastest of all."),
  claude(price("claude-fable-5-1", "Fable 5.1", 10, 50), OLDER, true),
  claude(price("claude-fable-5", "Fable 5", 10, 50), OLDER, true),
  claude(price("claude-opus-5", "Opus 5", 5, 25), OLDER, true),
  claude(price("claude-opus-4-8", "Opus 4.8", 5, 25), OLDER, true),
  claude(price("claude-opus-4-7", "Opus 4.7", 5, 25), OLDER, true),
  claude(price("claude-opus-4-6", "Opus 4.6", 5, 25), OLDER, true),
  claude(price("claude-sonnet-5", "Sonnet 5", 2, 10), OLDER, true),
  claude(price("claude-sonnet-4-6", "Sonnet 4.6", 3, 15), OLDER, true),
  claude(price("claude-haiku-4-5", "Haiku 4.5", 1, 5), OLDER, true),
];
const CODEX_MODELS: ModelChoice[] = [
  { id: "", label: "Codex default", note: "Whatever your Codex is set to use.", price: null, older: false },
  { id: "gpt-6-luna", label: "GPT-6 Luna", note: "OpenAI's most efficient model: the lightest on your plan.", price: null, older: false },
  { id: "gpt-6.2-sol", label: "GPT-6.2 Sol", note: "Everyday work; costs more of your plan than Luna.", price: null, older: false },
];

/** The thinking options as the engine reports them, with the model each one will use under the saved settings. */
function withChosen(thinking: Thinking, chosen: Record<string, string>): Thinking {
  const options = thinking.options.map((o) => {
    const model = chosen[o.id] || o.model;
    const picked = o.models.find((m) => m.id === model);
    return { ...o, model, model_label: picked?.id ? picked.label : null };
  });
  return { ...thinking, options };
}

function option(id: string, label: string, state: ThinkingState): ThinkingOption {
  const problem = { not_installed: notInstalled(label, id), not_signed_in: notSignedIn(label, id), at_limit: busy(label, id), failed: null, ready: null }[state];
  const models = id === "claude" ? CLAUDE_MODELS : id === "codex" ? CODEX_MODELS : [];
  return { id, label, state, plan: state === "ready" && id === "claude" ? "max" : null, model: models[0]?.id ?? null, model_label: models[0]?.id ? models[0].label : null, models, problem, sign_in: id === "claude" ? "/Users/you/.local/bin/claude auth login" : `${id} login` };
}

function thinkingFor(scenario: Scenario, claudeOk: boolean): Thinking {
  // Claude Code is what a scenario is about; Codex is not installed in any of them.
  const claude: ThinkingState = ({ signed_out: "not_signed_in", at_limit: "at_limit", none: "not_installed" } as Partial<Record<Scenario, ThinkingState>>)[scenario] ?? "ready";
  const codex: ThinkingState = "not_installed";
  const options = [option("claude", "Claude Code", claudeOk ? "ready" : claude), option("codex", "Codex", codex)];
  const using = options.find((o) => o.state === "ready")?.id ?? null;
  const fix = using ? null : (options.find((o) => o.state !== "not_installed")?.id ?? null);
  return { options, using, fix };
}

export function createMockBridge(scenario: Scenario = "fresh", { freeze = false, fast = false, chat = "ready", studioLook, instagram = "empty", instagramAt, boost = "off" }: { freeze?: boolean; fast?: boolean; chat?: ChatAvailability["state"]; studioLook?: string; instagram?: InstagramScenario; instagramAt?: InstagramState; boost?: BoostScenario } = {}): Bridge {
  let settings: Settings = { setup_done: SET_UP.includes(scenario), speech_model: null, thinking_model: null, thinking_models: {}, export_folder: null, music_folder: scenario === "music_ok" ? "/Users/you/Music/Clips" : scenario === "music_missing" ? "/Volumes/Songs/Clips" : null, export_songs: "with", sounds_on: false, sounds_volume: 1, swears: "show", chat_model: null, videos_at_once: "auto" };
  const aiKeys = new Set<string>();
  let keySaved = scenario === "key_saved" || CHECKLIST.includes(scenario) || SET_UP.includes(scenario);
  let installed = false;
  let claudeOk = false;
  let partial = scenario === "downloading" ? Math.round(MODEL_BYTES * 0.38) : scenario === "paused" || scenario === "failed" ? Math.round(MODEL_BYTES * 0.52) : 0;
  let running = scenario === "downloading";
  const listeners = new Set<(event: EngineEvent) => void>();
  const say = (event: EngineEvent) => listeners.forEach((listener) => listener(event));
  const download = (state: DownloadState, problem: Problem | null = null) => say({ type: "download", id: MODEL_ID, state, done: installed ? MODEL_BYTES : partial, total: MODEL_BYTES, problem });
  const delay = (ms: number) => (fast ? Promise.resolve() : new Promise((done) => setTimeout(done, ms)));

  let timer: ReturnType<typeof setInterval> | undefined;
  function tick() {
    if (!running || freeze) return;
    partial = Math.min(MODEL_BYTES, partial + MODEL_BYTES / 150);
    if (partial >= MODEL_BYTES) {
      running = false;
      installed = true;
      clearInterval(timer);
      download("done");
    } else download("running");
  }
  function startTimer() {
    clearInterval(timer);
    timer = setInterval(tick, 250);
  }
  if (running && !freeze) startTimer();
  // A download that is already going on when the window opens reports itself once the screen is listening.
  const resumeReport = () => queueMicrotask(() => running && download("running"));

  const sources = (): SpeechSource[] => {
    const cloud: SpeechSource = { id: "deepgram", label: "Deepgram", kind: "cloud", ready: keySaved, is_default: false, good_for: "Fast: about a minute for a 2-hour video. The audio is sent to Deepgram, on your own key", approx_mb: null, problem: keySaved ? null : { code: "no_key", message: "No Deepgram key is saved yet.", fix: "Add your Deepgram key.", subject: "deepgram", detail: null } };
    const local: SpeechSource = { id: MODEL_ID, label: "Whisper turbo, compressed", kind: "local", ready: installed, is_default: false, good_for: "English and about 100 other languages", approx_mb: 574, problem: installed ? null : { code: "not_downloaded", message: "The speech model \"Whisper turbo, compressed\" is not downloaded yet.", fix: "Download it first.", subject: MODEL_ID, detail: null } };
    const all = [cloud, local];
    const first = all.find((s) => s.ready);
    if (first) first.is_default = true;
    return all;
  };

  const videos = createVideoMock({ scenario, freeze, say });
  // The Boost mock keeps the boosts, and the Instagram mock asks it which reels have one (for Boost pick).
  let boostMock: ReturnType<typeof createBoostMock> | null = null;
  const instagramMock = createInstagramMock({ scenario: instagram, say, freeze, fast, stopAt: instagramAt, boosts: async () => (boostMock ? boostMock.instagramBoosts() : []) });
  const boostApi = (boostMock = createBoostMock({ scenario: boost, posts: () => instagramMock.instagramPosts(), fast, cancelConnect: instagramMock.instagramCancelConnect }));

  return {
    appInfo: async () => info,
    getSettings: async () => settings,
    musicFolderStatus: async () => ({
      folder: settings.music_folder,
      found: settings.music_folder !== null && scenario !== "music_missing",
      songs: settings.music_folder && scenario !== "music_missing" ? 16 : 0,
      by_mood: settings.music_folder && scenario !== "music_missing" ? [["hype", 10], ["inspiring", 10], ["emotional", 1], ["serious", 1], ["chill", 3], ["funny", 0]] : [["hype", 0], ["inspiring", 0], ["emotional", 0], ["serious", 0], ["chill", 0], ["funny", 0]],
    }),
    saveSettings: async (next) => (settings = next),
    speechSources: async () => sources(),
    async checkThinking() {
      await delay(900);
      return withChosen(thinkingFor(scenario, claudeOk), settings.thinking_models);
    },
    async saveSpeechKey(_service, key) {
      await delay(700);
      if (key.trim().toLowerCase().startsWith("bad")) throw toProblem({ code: "key_refused", message: "Deepgram did not accept the key.", fix: "Check the key, or save a new one.", subject: "deepgram", detail: "HTTP 401 INVALID_AUTH" });
      keySaved = true;
    },
    removeSpeechKey: async () => {
      const had = keySaved;
      keySaved = false;
      return had;
    },
    async saveAiKey(service, key) {
      await delay(300);
      if (key.trim().toLowerCase().startsWith("bad")) throw toProblem({ code: "key_refused", message: "That service did not accept the key.", fix: "Check the key, or save a new one.", subject: service, detail: "HTTP 401" });
      aiKeys.add(service);
    },
    async removeAiKey(service) {
      return aiKeys.delete(service);
    },
    apiPresets: async () => [
      { id: "openai", label: "OpenAI", model: "gpt-4o", keys_at: "https://platform.openai.com/api-keys" },
      { id: "deepseek", label: "DeepSeek", model: "deepseek-chat", keys_at: "https://platform.deepseek.com/api_keys" },
      { id: "openrouter", label: "OpenRouter", model: "openai/gpt-4o", keys_at: "https://openrouter.ai/keys" },
    ],
    addApiProvider: async () => {
      await delay(300);
    },
    library: async (): Promise<LocalModel[]> => [
      { id: MODEL_ID, label: "Whisper turbo, compressed", good_for: "English and about 100 other languages", approx_mb: 574, installed, partial_bytes: installed ? 0 : partial, bytes: installed ? MODEL_BYTES : null, path: `${info.models_folder}/ggml-large-v3-turbo-q5_0.bin` },
    ],
    async downloadModel() {
      running = true;
      download("running");
      if (scenario === "failed" && partial < MODEL_BYTES * 0.6) {
        // The connection drops at 60 %, as a real one does.
        startTimer();
        const watch = setInterval(() => {
          if (partial >= MODEL_BYTES * 0.6) {
            clearInterval(watch);
            running = false;
            clearInterval(timer);
            download("failed", { code: "interrupted", message: "The download stopped part-way.", fix: "Start it again and it carries on from where it stopped.", subject: null, detail: `${partial} of ${MODEL_BYTES} bytes arrived` });
          }
        }, 100);
        return;
      }
      startTimer();
    },
    async pauseDownload() {
      running = false;
      clearInterval(timer);
      download("paused");
      return true;
    },
    async removeModel() {
      running = false;
      clearInterval(timer);
      const had = installed || partial > 0;
      installed = false;
      partial = 0;
      return had;
    },
    openSignIn: async () => {
      claudeOk = true;
    },
    openUrl: async () => {},
    showInFinder: async () => {},
    ...videos,
    ...createStudioMock({ restyle: videos.restyle, lookFile: studioLook }),
    ...createHealthMock(scenario, delay),
    ...createAboutMock({ ready: scenario === "update_ready", say, delay }),
    ...createChatMock({ fast, availability: chat }),
    ...instagramMock,
    ...boostApi,
    // Where the files go follows the export folder of the settings; a folder of the system is one that cannot be saved in.
    openVideo: async (key) => {
      const opened = await videos.openVideo(key);
      return { ...opened, export_folder: `${settings.export_folder ?? info.default_export_folder}/${opened.video.title}` };
    },
    exportPlace: async (key) => {
      const root = settings.export_folder ?? info.default_export_folder;
      return { root, folder: `${root}/${(await videos.openVideo(key)).video.title}`, problem: root.startsWith("/System") ? "Clipkit is not allowed to save files in this folder." : null };
    },
    chooseFolder: async () => "/Users/you/Desktop/Clips",
    chooseImage: async () => "/Users/you/Pictures/logo.png",
    showPicture: async (path) => path,
    async onEvent(listener) {
      listeners.add(listener);
      resumeReport();
      return () => void listeners.delete(listener);
    },
    // Only the real app has a menu to navigate from.
    onNavigate: async () => () => {},
  };
}

/** The mock the page asks for in its address (?scenario=...), for development in a browser. */
export function mockFromLocation(search: string): Bridge {
  const params = new URLSearchParams(search);
  // ?chat=not_installed|not_signed_in|too_old shows the chat panel as it is when Claude Code cannot be used.
  const chat = (params.get("chat") as ChatAvailability["state"] | null) ?? "ready";
  // ?instagram=empty|keys|connected|reconnect shows Settings → Instagram and the Post dialog in that state.
  // &boost=off|ready|boosts shows Boost on the Posted screen not set up, set up, or with boosts on the sample reels.
  // &igat=exporting|uploading|processing|publishing|failed holds each post at that step (with a progress that shows well), for pictures.
  const instagram = (params.get("instagram") as InstagramScenario | null) ?? "empty";
  return createMockBridge((params.get("scenario") as Scenario) ?? "fresh", { freeze: params.has("freeze"), chat, studioLook: params.get("studiolook") ?? undefined, instagram, instagramAt: (params.get("igat") as InstagramState | null) ?? undefined, boost: (params.get("boost") as BoostScenario | null) ?? "off" });
}
