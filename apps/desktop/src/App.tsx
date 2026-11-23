import { useEffect, useState, type ReactNode } from "react";
import type { Problem, Screen } from "./bridge/types";
import { DownloadsProvider, useBridge, useNavigation } from "./context";
import { toProblem } from "./lib/problem";
import { APP_NAME } from "./lib/steps";
import { Home } from "./screens/Home";
import { Library } from "./screens/Library";
import { Settings } from "./screens/Settings";
import { Setup } from "./screens/Setup";
import { ErrorNotice, Spinner } from "./ui";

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

export function App({ initial }: { initial?: Screen }) {
  const bridge = useBridge();
  const [screen, setScreen] = useState<Screen | null>(initial ?? null);
  const [problem, setProblem] = useState<Problem | null>(null);

  // First launch: Setup. After it, Home, and Setup is only a click away in Settings.
  useEffect(() => {
    if (initial) return;
    bridge.getSettings().then((settings) => setScreen(settings.setup_done ? "home" : "setup"), (thrown) => setProblem(toProblem(thrown)));
  }, [bridge, initial]);

  useNavigation((to) => setScreen((now) => (now === "setup" ? now : to)));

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
          <ErrorNotice problem={problem} />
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
    <DownloadsProvider>
      {screen === "setup" ? (
        <Setup onContinue={() => void finishSetup()} />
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
            {NAV.map((item) => (
              <button key={item.screen} type="button" className="nav-item" aria-current={screen === item.screen ? "page" : undefined} onClick={() => setScreen(item.screen)}>
                {item.icon}
                {item.label}
              </button>
            ))}
          </nav>
          <main className="main">
            {screen === "home" ? <Home /> : null}
            {screen === "library" ? <Library onOpenSetup={() => setScreen("setup")} /> : null}
            {screen === "settings" ? <Settings onOpenSetup={() => setScreen("setup")} /> : null}
          </main>
        </div>
      )}
    </DownloadsProvider>
  );
}
