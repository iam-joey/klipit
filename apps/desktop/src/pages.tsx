// The pages: each is a thin piece of glue between an address and a screen. What a screen shows is in `screens/`; where it lives is here.

import { useState } from "react";
import { Link, useNavigate, useParams, useSearchParams } from "react-router-dom";
import { useBridge } from "./context";
import { has, isCloud } from "./lib/cloud";
import { toProblem } from "./lib/problem";
import { clearWelcomePending, defaultKind } from "./lib/welcome";
import { clipPath, parseClipId, parseVideoId, paths, videoPath } from "./routes";
import { ClipEditor } from "./screens/ClipEditor";
import { Home } from "./screens/Home";
import { Library } from "./screens/Library";
import { MyClips } from "./screens/MyClips";
import { Posted } from "./screens/Posted";
import { ProblemPanel } from "./screens/ProblemPanel";
import { Results } from "./screens/Results";
import { Settings } from "./screens/Settings";
import { Setup, type Intro } from "./screens/Setup";
import { Styles } from "./screens/Styles";
import { CloudWelcome } from "./screens/Welcome";
import type { Problem } from "./bridge/types";
import { PageHeader } from "./ui";

/** `/` */
export function HomePage() {
  const navigate = useNavigate();
  return <Home startKind={defaultKind()} onOpen={(target) => navigate(videoPath(target))} />;
}

/** `/videos/:id`: the progress, then the clips, of one video. */
export function VideoPage() {
  const { id = "" } = useParams();
  const navigate = useNavigate();
  const target = parseVideoId(id);
  return (
    <Results
      // Another video is another page, with nothing kept from this one.
      key={id}
      target={target}
      onBack={() => navigate(paths.home)}
      onRestart={(next) => navigate(videoPath(next), { replace: true })}
      onKnown={(key) => navigate(videoPath({ key, jobId: null }), { replace: true })}
      onOpenClip={(key, clip, view) => navigate(clipPath(key, clip, view))}
    />
  );
}

/** `/clips/:id`: one clip, to look at, change, download and post. */
export function ClipPage() {
  const { id = "" } = useParams();
  const [search, setSearch] = useSearchParams();
  const navigate = useNavigate();
  const parsed = parseClipId(id);
  if (!parsed) return <NotFound what="clip" />;
  const flag = (name: string) => (open: boolean) =>
    setSearch((now) => {
      const next = new URLSearchParams(now);
      if (open) next.set(name, "1");
      else next.delete(name);
      return next;
    }, { replace: true });
  return (
    <ClipEditor
      key={id}
      videoKey={parsed.videoKey}
      clip={parsed.clip}
      studio={search.get("style") === "1"}
      post={search.get("post") === "1"}
      onStudio={flag("style")}
      onPost={flag("post")}
      onBack={() => navigate(videoPath({ key: parsed.videoKey, jobId: null }))}
    />
  );
}

export const MyClipsPage = MyClips;
export const PostedPage = Posted;
export const StylesPage = Styles;

export function SettingsPage() {
  const navigate = useNavigate();
  return <Settings onOpenSetup={() => navigate(`${paths.welcome}?intro=check`)} />;
}

export function LibraryPage() {
  const navigate = useNavigate();
  if (!has("localModels")) return <NotFound />;
  return <Library onOpenSetup={() => navigate(`${paths.welcome}?intro=check`)} />;
}

const INTROS: Intro[] = ["welcome", "missing", "check"];

/** `/welcome`: the checklist on a Mac or a self-hosted server; a short welcome in Cloud. */
export function WelcomePage() {
  const bridge = useBridge();
  const navigate = useNavigate();
  const [search] = useSearchParams();
  const [problem, setProblem] = useState<Problem | null>(null);
  const asked = search.get("intro") as Intro;
  const intro = INTROS.includes(asked) ? asked : "welcome";

  if (isCloud()) {
    return (
      <CloudWelcome
        onContinue={() => {
          clearWelcomePending();
          navigate(paths.home, { replace: true });
        }}
      />
    );
  }
  async function finish() {
    try {
      const settings = await bridge.getSettings();
      await bridge.saveSettings({ ...settings, setup_done: true });
      navigate(paths.home, { replace: true });
    } catch (thrown) {
      setProblem(toProblem(thrown));
    }
  }
  return (
    <>
      {problem ? (
        <div className="page">
          <ProblemPanel problem={problem} />
        </div>
      ) : null}
      <Setup intro={intro} onContinue={() => void finish()} />
    </>
  );
}

/** Any address that is not a page. */
export function NotFound({ what = "page" }: { what?: "page" | "clip" }) {
  return (
    <div className="page">
      <PageHeader title={what === "clip" ? "Clip not found" : "Page not found"}>There is nothing at this address.</PageHeader>
      <p>
        <Link to={paths.home}>Go to Home</Link>
      </p>
    </div>
  );
}

