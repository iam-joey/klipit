import { useEffect, useState, type ReactNode } from "react";
import type { Problem, Screen } from "./bridge/types";
import { DownloadsProvider, OpenSettingsProvider, OpenSetupProvider, useBridge, useNavigation } from "./context";
import { has, isCloud, noteServerMode } from "./lib/cloud";
import { needsSetup } from "./lib/needsSetup";
import { toProblem } from "./lib/problem";
import { APP_NAME } from "./lib/steps";
import { UpdateBanner } from "./screens/About";
import { Home, type ResultsTarget } from "./screens/Home";
import { Results } from "./screens/Results";
import { Library } from "./screens/Library";
import { Posted } from "./screens/Posted";
import { Settings } from "./screens/Settings";
import { Setup, type Intro } from "./screens/Setup";
import { Spinner } from "./ui";
import { AccountMenu } from "./ui/cloud";
import { ProblemPanel } from "./screens/ProblemPanel";

const NAV: { screen: Exclude<Screen, "setup">; label: string; icon: ReactNode }[] = [
  {
    screen: "home",
    label: "Home",
    icon: (
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" aria-hidden>
        <path d="M2.5 7.2L8 2.5l5.5 4.7V13a.5.5 0 0 1-.5.5H3a.5.5 0 0 1-.5-.5z" />
      </svg>
    ),
  },
  {
    screen: "posted",
    label: "Posted",
    icon: (
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
        <path d="M2.5 13.5v-4M6.5 13.5v-8M10.5 13.5v-5.5M14 13.5H2" />
        <path d="M9 3.5l2 2 3-3" />
      </svg>
    ),
  },
  {
    screen: "library",
    label: "Library",
    icon: (
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinejoin="round" aria-hidden>
        <rect x="2.5" y="2.5" width="4.5" height="11" rx="1" />
        <rect x="9" y="2.5" width="4.5" height="11" rx="1" />
      </svg>
    ),
  },
  {
    screen: "settings",
    label: "Settings",
    icon: (
      <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
        <path d="M2.5 4.5h6M11.5 4.5h2M2.5 11.5h2M7.5 11.5h6" />
        <circle cx="10" cy="4.5" r="1.5" />
        <circle cx="6" cy="11.5" r="1.5" />
      </svg>
    ),
  },
];

/** `video` opens that video's clips straight away (for development in a browser: ?video=<key>). */
export function App({ initial, video }: { initial?: Screen; video?: string }) {
  const bridge = useBridge();
  const [screen, setScreen] = useState<Screen | null>(initial ?? null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [intro, setIntro] = useState<Intro>("welcome");
  // The video whose clips are open on the Home tab, or being made. A video that was being made when the app was closed
  // is picked up again here.
  const [results, setResults] = useState<ResultsTarget | null>(video ? { key: video, jobId: null } : null);

  // First launch: the checklist. After it, Home, unless something the checklist needs has gone missing; it is always a click away in Settings.
  useEffect(() => {
    if (initial && initial !== "home") return;
    bridge.getSettings().then(
      async (settings) => {
        noteServerMode(settings.mode);
        // Cloud has no checklist: the models and keys are the operator's, so a new account goes straight to Home.
        const cloud = isCloud();
        const missing = !cloud && settings.setup_done && !initial && !video && (await needsSetup(bridge));
        if (missing) setIntro("missing");
        setScreen(initial ?? (cloud || (settings.setup_done && !missing) ? "home" : "setup"));
        if ((!settings.setup_done && !cloud) || video) return;
        const running = await bridge.currentJob().catch(() => null);
        if (running) setResults({ key: running.video_key, jobId: running.id });
      },
      (thrown) => setProblem(toProblem(thrown)),
    );
  }, [bridge, initial, video]);

  const go = (to: Screen) => {
    if (to === "setup" && !has("aiSetup")) to = "home";
    if (to === "setup") setIntro("check");
    setScreen(to);
    setResults(null);
  };
  useNavigation((to) => (screen === "setup" ? undefined : go(to)));

  async function finishSetup() {
    try {
      const settings = await bridge.getSettings();
      await bridge.saveSettings({ ...settings, setup_done: true });
      setScreen("home");
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }

  if (problem) {
    return (
      <div className="main">
        <div className="page">
          <ProblemPanel problem={problem} />
        </div>
      </div>
    );
  }
  if (!screen) {
    return (
      <div className="main" style={{ display: "grid", placeItems: "center" }}>
        <Spinner />
      </div>
    );
  }

  return (
    <OpenSetupProvider value={has("aiSetup") ? () => go("setup") : null}>
      <OpenSettingsProvider value={() => go("settings")}>
      <DownloadsProvider>
        {screen === "setup" ? (
          <Setup intro={intro} onContinue={() => void finishSetup()} />
        ) : (
          <div className="app">
            <nav className="sidebar" aria-label="Screens">
              <div className="brand">
                <span className="brand-mark" aria-hidden>
                  <svg width="12" height="12" viewBox="0 0 12 12">
                    <path d="M3.5 2l6 4-6 4z" fill="#fff" />
                  </svg>
                </span>
                {APP_NAME}
              </div>
              {NAV.filter((item) => item.screen !== "library" || has("localModels")).map((item) => (
                <button key={item.screen} type="button" className="nav-item" aria-current={screen === item.screen ? "page" : undefined} onClick={() => go(item.screen)}>
                  {item.icon}
                  {item.label}
                </button>
              ))}
              <AccountMenu />
            </nav>
            <main className="main">
              <UpdateBanner />
              {screen === "home" && !results ? <Home onOpen={setResults} /> : null}
              {screen === "home" && results ? <Results key={results.jobId ?? results.key ?? "new"} target={results} onBack={() => setResults(null)} onRestart={setResults} /> : null}
              {screen === "posted" ? <Posted /> : null}
              {screen === "library" ? <Library onOpenSetup={() => go("setup")} /> : null}
              {screen === "settings" ? <Settings onOpenSetup={() => go("setup")} /> : null}
            </main>
          </div>
        )}
      </DownloadsProvider>
      </OpenSettingsProvider>
    </OpenSetupProvider>
  );
}
