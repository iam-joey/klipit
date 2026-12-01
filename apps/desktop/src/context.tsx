import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Bridge, DownloadState, EngineEvent, LocalModel, Problem, Screen, SpeechSource } from "./bridge/types";
import { addSample, minutesLeft, type Sample } from "./lib/format";
import { toProblem } from "./lib/problem";

const BridgeContext = createContext<Bridge | null>(null);

export function BridgeProvider({ bridge, children }: { bridge: Bridge; children: ReactNode }) {
  return <BridgeContext.Provider value={bridge}>{children}</BridgeContext.Provider>;
}

export function useBridge(): Bridge {
  const bridge = useContext(BridgeContext);
  if (!bridge) throw new Error("useBridge needs a BridgeProvider");
  return bridge;
}

/** Listens for something the engine sends (`subscribe`) for as long as the component is on screen. */
export function useSubscription<T>(subscribe: (listener: (message: T) => void) => Promise<() => void>, listener: (message: T) => void) {
  const latest = useRef(listener);
  latest.current = listener;
  useEffect(() => {
    let stop = () => {};
    let stopped = false;
    void subscribe((message) => latest.current(message)).then((off) => (stopped ? off() : (stop = off)));
    return () => {
      stopped = true;
      stop();
    };
  }, [subscribe]);
}

export function useEngineEvents(listener: (event: EngineEvent) => void) {
  useSubscription(useBridge().onEvent, listener);
}

const OpenSetupContext = createContext<(() => void) | null>(null);
export const OpenSetupProvider = OpenSetupContext.Provider;

/** Goes to the Setup screen, where a missing key, model or program is put right; null where there is no such screen (the tests'). */
export function useOpenSetup(): (() => void) | null {
  return useContext(OpenSetupContext);
}

const OpenSettingsContext = createContext<(() => void) | null>(null);
export const OpenSettingsProvider = OpenSettingsContext.Provider;

/** Goes to the Settings screen (to connect Instagram, say); null where there is no such screen (the tests'). */
export function useOpenSettings(): (() => void) | null {
  return useContext(OpenSettingsContext);
}

/** A menu item asked for a screen. */
export function useNavigation(listener: (screen: Screen) => void) {
  useSubscription(useBridge().onNavigate, listener);
}

/** What a speech model's download looks like right now. */
export interface DownloadView {
  state: "idle" | DownloadState;
  done: number;
  total: number;
  problem: Problem | null;
  /** Whole minutes left, once the speed is known. */
  minutes: number | null;
}

interface Downloads {
  /** The models on this Mac and what is downloaded of each; null until first asked. */
  models: LocalModel[] | null;
  view(model: LocalModel): DownloadView;
  start(id: string): Promise<void>;
  pause(id: string): Promise<void>;
  remove(id: string): Promise<void>;
  /** Goes up each time a download finishes or a model is removed, for screens that show what is ready. */
  changes: number;
  /** A failure to start or remove one, to show. */
  problem: Problem | null;
}

const DownloadsContext = createContext<Downloads | null>(null);

export function useDownloads(): Downloads {
  const downloads = useContext(DownloadsContext);
  if (!downloads) throw new Error("useDownloads needs a DownloadsProvider");
  return downloads;
}

/** Listens to the engine once and keeps every download's progress, for every screen that shows one. */
export function DownloadsProvider({ children }: { children: ReactNode }) {
  const bridge = useBridge();
  const [models, setModels] = useState<LocalModel[] | null>(null);
  const [live, setLive] = useState<Record<string, DownloadView>>({});
  const [changes, setChanges] = useState(0);
  const [problem, setProblem] = useState<Problem | null>(null);
  const samples = useRef<Record<string, Sample[]>>({});

  const refresh = useCallback(async () => setModels(await bridge.library()), [bridge]);
  useEffect(() => void refresh().catch((thrown) => setProblem(toProblem(thrown))), [refresh]);

  useEngineEvents((event) => {
    if (event.type !== "download") return;
    const { id, state, done, total } = event;
    const kept = state === "running" ? addSample(samples.current[id] ?? [], { at: Date.now(), done }) : [];
    samples.current[id] = kept;
    setLive((all) => ({ ...all, [id]: { state, done, total, problem: event.problem, minutes: state === "running" ? minutesLeft(kept, done, total) : null } }));
    if (state === "done") {
      void refresh();
      setChanges((n) => n + 1);
    }
  });

  const value = useMemo<Downloads>(
    () => ({
      models,
      changes,
      problem,
      view(model) {
        const now = live[model.id];
        if (now) return now;
        const total = model.approx_mb * 1_000_000;
        if (model.installed) return { state: "done", done: total, total, problem: null, minutes: null };
        // A download that stopped earlier (the connection dropped, or the app was closed) is shown as stopped, ready to resume.
        if (model.partial_bytes > 0) return { state: "paused", done: model.partial_bytes, total, problem: null, minutes: null };
        return { state: "idle", done: 0, total, problem: null, minutes: null };
      },
      async start(id) {
        setProblem(null);
        try {
          await bridge.downloadModel(id);
        } catch (thrown) {
          setProblem(toProblem(thrown));
        }
      },
      async pause(id) {
        await bridge.pauseDownload(id).catch((thrown) => setProblem(toProblem(thrown)));
      },
      async remove(id) {
        setProblem(null);
        try {
          await bridge.removeModel(id);
          setLive((all) => {
            const { [id]: _gone, ...rest } = all;
            return rest;
          });
          await refresh();
          setChanges((n) => n + 1);
        } catch (thrown) {
          setProblem(toProblem(thrown));
        }
      },
    }),
    [bridge, changes, live, models, problem, refresh],
  );

  return <DownloadsContext.Provider value={value}>{children}</DownloadsContext.Provider>;
}

/** The ways to turn speech into words and whether each is ready, asked for again whenever a model is downloaded or removed. */
export function useSpeechSources(): { sources: SpeechSource[]; refresh: () => Promise<void>; problem: Problem | null } {
  const bridge = useBridge();
  const { changes } = useDownloads();
  const [sources, setSources] = useState<SpeechSource[]>([]);
  const [problem, setProblem] = useState<Problem | null>(null);
  const refresh = useCallback(() => bridge.speechSources().then(setSources, (thrown) => setProblem(toProblem(thrown))), [bridge]);
  useEffect(() => void refresh(), [refresh, changes]);
  return { sources, refresh, problem };
}
