import { useEffect, useRef, useState, type ReactNode } from "react";
import { Link, Outlet, Route, Routes, useLocation, useNavigate } from "react-router-dom";
import type { Problem } from "./bridge/types";
import { DownloadsProvider, OpenSettingsProvider, OpenSetupProvider, useBridge, useNavigation } from "./context";
import { has, isCloud, noteServerMode } from "./lib/cloud";
import { creditsText, useCredits } from "./lib/credits";
import { needsSetup } from "./lib/needsSetup";
import { toProblem } from "./lib/problem";
import { APP_NAME } from "./lib/steps";
import { welcomePending } from "./lib/welcome";
import { ClipPage, HomePage, LibraryPage, MyClipsPage, NotFound, PostedPage, SettingsPage, StylesPage, VideoPage, WelcomePage } from "./pages";
import { paths, screenPath } from "./routes";
import { UpdateBanner } from "./screens/About";
import { ProblemPanel } from "./screens/ProblemPanel";
import { Spinner } from "./ui";
import { AccountMenu } from "./ui/cloud";

const icon = (children: ReactNode, fill = "none") => (
  <svg width="16" height="16" viewBox="0 0 16 16" fill={fill} stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden>
    {children}
  </svg>
);

/** The sidebar's pages. `on` says which addresses light the item up (a video's page is part of Home, a clip's of My clips). */
const NAV: { to: string; label: string; icon: ReactNode; on: (path: string) => boolean; show?: () => boolean }[] = [
  { to: paths.home, label: "Home", icon: icon(<path d="M2.5 7.2L8 2.5l5.5 4.7V13a.5.5 0 0 1-.5.5H3a.5.5 0 0 1-.5-.5z" />), on: (path) => path === paths.home || path.startsWith("/videos/") },
  { to: paths.clips, label: "My clips", icon: icon(<><rect x="2.5" y="2.5" width="11" height="11" rx="1.5" /><path d="M6.5 5.5l4 2.5-4 2.5z" /></>), on: (path) => path === paths.clips || path.startsWith("/clips/") },
  { to: paths.posted, label: "Posted", icon: icon(<><path d="M2.5 13.5v-4M6.5 13.5v-8M10.5 13.5v-5.5M14 13.5H2" /><path d="M9 3.5l2 2 3-3" /></>), on: (path) => path === paths.posted },
  { to: paths.styles, label: "Styles", icon: icon(<><circle cx="8" cy="8" r="5.5" /><path d="M8 2.5v11M2.5 8h11" /></>), on: (path) => path === paths.styles },
  // Only where speech models run on the machine itself.
  { to: paths.library, label: "Library", icon: icon(<><rect x="2.5" y="2.5" width="4.5" height="11" rx="1" /><rect x="9" y="2.5" width="4.5" height="11" rx="1" /></>), on: (path) => path === paths.library, show: () => has("localModels") },
];

const SETTINGS_ICON = icon(<><path d="M2.5 4.5h6M11.5 4.5h2M2.5 11.5h2M7.5 11.5h6" /><circle cx="10" cy="4.5" r="1.5" /><circle cx="6" cy="11.5" r="1.5" /></>);

/** Cloud: what is left of the person's credits, above the account. Out of credits says so. */
function Credits() {
  const view = useCredits();
  if (!view) return null;
  const out = view.balance <= 0;
  return (
    <Link to={`${paths.settings}#credits`} className={`credits-badge${out ? " out" : ""}`} title={view.held > 0 ? `${creditsText(view.held)} set aside for videos being made` : "Your credits"}>
      {out ? "Out of credits" : creditsText(view.balance)}
    </Link>
  );
}

/** The brand, the pages, and at the bottom the account (Cloud: credits to come, then the menu with Settings and Sign out) or Settings alone. */
function Shell() {
  const { pathname } = useLocation();
  return (
    <div className="app">
      <nav className="sidebar" aria-label="Pages">
        <Link className="brand" to={paths.home}>
          <span className="brand-mark" aria-hidden>
            <svg width="12" height="12" viewBox="0 0 12 12">
              <path d="M3.5 2l6 4-6 4z" fill="#fff" />
            </svg>
          </span>
          {APP_NAME}
        </Link>
        {NAV.filter((item) => item.show?.() ?? true).map((item) => (
          <Link key={item.to} to={item.to} className="nav-item" aria-current={item.on(pathname) ? "page" : undefined}>
            {item.icon}
            {item.label}
          </Link>
        ))}
        {isCloud() ? (
          <>
            <Credits />
            <AccountMenu />
          </>
        ) : (
          <Link to={paths.settings} className="nav-item" aria-current={pathname === paths.settings ? "page" : undefined} style={{ marginTop: "auto" }}>
            {SETTINGS_ICON}
            Settings
          </Link>
        )}
      </nav>
      <main className="main">
        <UpdateBanner />
        <Outlet />
      </main>
    </div>
  );
}

type Start = { problem: Problem } | { welcome: string | null } | null;

/**
 * What the app has to decide once, when it opens: whether the person goes to the welcome page first (a first launch, or something the
 * checklist needs has gone missing; in Cloud, a new account) and whether the server is a Cloud one.
 */
function useStart(): Start {
  const bridge = useBridge();
  const [start, setStart] = useState<Start>(null);
  useEffect(() => {
    bridge.getSettings().then(
      async (settings) => {
        noteServerMode(settings.mode);
        // Cloud has no checklist: the models and keys are the operator's, so a new account only gets the short welcome, once.
        if (isCloud()) return setStart({ welcome: welcomePending() ? paths.welcome : null });
        if (!settings.setup_done) return setStart({ welcome: paths.welcome });
        setStart({ welcome: (await needsSetup(bridge)) ? `${paths.welcome}?intro=missing` : null });
      },
      (thrown) => setStart({ problem: toProblem(thrown) }),
    );
  }, [bridge]);
  return start;
}

/**
 * Every page of the app, by address. `open` is for development in a browser (`?screen=` and `?video=`): where to go from the front door.
 * It has to be inside a router (`AppRouter` in the app, a memory router in tests).
 */
export function App({ open }: { open?: string }) {
  const start = useStart();
  const location = useLocation();
  const navigate = useNavigate();
  const [arrived, setArrived] = useState(false);
  const first = useRef(location);

  // The one automatic move, once the app knows where it stands: to the welcome page when one is due, else where `open` says.
  useEffect(() => {
    if (!start || "problem" in start || arrived) return;
    if (start.welcome && first.current.pathname !== paths.welcome) navigate(start.welcome, { replace: true });
    else if (open && first.current.pathname === paths.home) navigate(open, { replace: true });
    setArrived(true);
  }, [start, arrived, open, navigate]);

  // A menu item of the desktop app asks for a page (it speaks in screens).
  useNavigation((to) => {
    if (location.pathname === paths.welcome) return;
    navigate(to === "setup" && !has("aiSetup") ? paths.home : screenPath(to));
  });

  if (start && "problem" in start) {
    return (
      <div className="main">
        <div className="page">
          <ProblemPanel problem={start.problem} />
        </div>
      </div>
    );
  }
  if (!start || !arrived) {
    return (
      <div className="main" style={{ display: "grid", placeItems: "center" }}>
        <Spinner />
      </div>
    );
  }

  return (
    <OpenSetupProvider value={has("aiSetup") ? () => navigate(`${paths.welcome}?intro=check`) : null}>
      <OpenSettingsProvider value={() => navigate(paths.settings)}>
        <DownloadsProvider>
          <Routes>
            <Route path={paths.welcome} element={<WelcomePage />} />
            <Route element={<Shell />}>
              <Route index element={<HomePage />} />
              <Route path="videos/:id" element={<VideoPage />} />
              <Route path="clips" element={<MyClipsPage />} />
              <Route path="clips/:id" element={<ClipPage />} />
              <Route path="posted" element={<PostedPage />} />
              <Route path="styles" element={<StylesPage />} />
              <Route path="settings" element={<SettingsPage />} />
              <Route path="library" element={<LibraryPage />} />
              <Route path="*" element={<NotFound />} />
            </Route>
          </Routes>
        </DownloadsProvider>
      </OpenSettingsProvider>
    </OpenSetupProvider>
  );
}
