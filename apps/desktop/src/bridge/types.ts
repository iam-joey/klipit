// What the engine sends, as plain data. These mirror the engine's own types (crates/engine) field for field.

/** The one shape of every error: crates/engine/src/problem.rs. */
export interface Problem {
  code: string;
  /** What went wrong, in one plain sentence. */
  message: string;
  /** What the person can do about it. */
  fix: string | null;
  /** The model, service or program it is about. */
  subject: string | null;
  /** The technical reason, for the "Details" link. */
  detail: string | null;
}

export interface AppInfo {
  home: string;
  models_folder: string;
  videos_folder: string;
  default_export_folder: string;
}

export interface Settings {
  setup_done: boolean;
  /** null: the first speech source that is ready. */
  speech_model: string | null;
  /** null: the first thinking model that is ready. */
  thinking_model: string | null;
  /** null: the app's default export folder. */
  export_folder: string | null;
  sounds_on: boolean;
  /** 1 is as the sound library labels it; 0 to 2. */
  sounds_volume: number;
}

export interface SpeechSource {
  id: string;
  label: string;
  kind: "cloud" | "local";
  ready: boolean;
  problem: Problem | null;
  is_default: boolean;
  good_for: string;
  approx_mb: number | null;
}

export type ThinkingState = "ready" | "not_installed" | "not_signed_in" | "at_limit" | "failed";

export interface ThinkingOption {
  id: string;
  label: string;
  state: ThinkingState;
  plan: string | null;
  problem: Problem | null;
  sign_in: string | null;
}

export interface Thinking {
  options: ThinkingOption[];
  /** The model that will be used. */
  using: string | null;
  /** The model whose fix to show; null when none is installed. */
  fix: string | null;
}

export interface ApiPreset {
  id: string;
  label: string;
  model: string;
  keys_at: string;
}

export interface LocalModel {
  id: string;
  label: string;
  good_for: string;
  approx_mb: number;
  installed: boolean;
  partial_bytes: number;
  bytes: number | null;
  path: string;
}

export type DownloadState = "running" | "paused" | "failed" | "done";

/** Everything the engine reports while something runs (src-tauri/src/events.rs). */
export type EngineEvent =
  | { type: "download"; id: string; state: DownloadState; done: number; total: number; problem: Problem | null }
  | {
      type: "video";
      job: string;
      state: "starting" | "finished" | "working" | "done" | "failed" | "cancelled";
      number: number | null;
      phase: string | null;
      note: string | null;
      fraction: number | null;
      problem: Problem | null;
    };

export type Screen = "setup" | "home" | "library" | "settings";

/** Everything the window can ask of the engine. A failed request rejects with a Problem. */
export interface Bridge {
  appInfo(): Promise<AppInfo>;
  getSettings(): Promise<Settings>;
  saveSettings(settings: Settings): Promise<Settings>;
  speechSources(): Promise<SpeechSource[]>;
  /** With `live`, the model is also asked one tiny question, which takes a few seconds. */
  checkThinking(live: boolean): Promise<Thinking>;
  saveSpeechKey(service: string, key: string): Promise<void>;
  removeSpeechKey(service: string): Promise<boolean>;
  apiPresets(): Promise<ApiPreset[]>;
  addApiProvider(preset: string, model: string | null, key: string): Promise<void>;
  library(): Promise<LocalModel[]>;
  downloadModel(id: string): Promise<void>;
  pauseDownload(id: string): Promise<boolean>;
  removeModel(id: string): Promise<boolean>;
  openSignIn(id: string): Promise<void>;
  openUrl(url: string): Promise<void>;
  showInFinder(path: string): Promise<void>;
  startVideo(input: string): Promise<string>;
  cancelJob(name: string): Promise<boolean>;
  /** The Mac's folder picker. null when the person cancels. */
  chooseFolder(start: string | null): Promise<string | null>;
  onEvent(listener: (event: EngineEvent) => void): Promise<() => void>;
  /** A menu item asked for a screen. */
  onNavigate(listener: (screen: Screen) => void): Promise<() => void>;
}
