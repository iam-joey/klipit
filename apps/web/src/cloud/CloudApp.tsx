// Every page of the Cloud website, by address (paths.ts). It has to be inside a router and the services and session providers.

import { lazy, Suspense } from "react";
import { Link, Navigate, Outlet, Route, Routes, useLocation } from "react-router-dom";
import { Button, ErrorNotice, PageHeader, Spinner } from "../ui";
import { AnalyticsBanner } from "./AnalyticsBanner";
import { CheckEmail } from "./CheckEmail";
import { Forgot } from "./Forgot";
import { Home } from "./Home";
import { JobPage } from "./JobPage";
import { paths } from "./paths";
import { Reset } from "./Reset";
import { useSession, useUser } from "./session";
import { Shell } from "./Shell";
import { StatusBanner } from "./StatusBanner";
import { SignIn } from "./SignIn";
import { SignUp } from "./SignUp";
import { UploadProvider } from "./uploads";
import { Verify } from "./Verify";

const Waiting = () => (
  <div className="cloud-centre">
    <Spinner />
  </div>
);

// Home, a video's page and signing in are what most visits are for: the rest is fetched when somebody opens it.
const Account = lazy(() => import("./Account").then((made) => ({ default: made.Account })));
const BrandPage = lazy(() => import("./brand/BrandPage").then((made) => ({ default: made.BrandPage })));
const IdeaPage = lazy(() => import("./Faceless").then((made) => ({ default: made.IdeaPage })));
const ScriptPage = lazy(() => import("./Faceless").then((made) => ({ default: made.ScriptPage })));
const Privacy = lazy(() => import("./Privacy").then((made) => ({ default: made.Privacy })));
const Terms = lazy(() => import("./Terms").then((made) => ({ default: made.Terms })));

// The editor brings the caption fonts, styles and stickers with it.
const editorCode = () => import("./editor/EditorPage");
const EditorPage = lazy(() => editorCode().then((made) => ({ default: made.EditorPage })));
// Opened straight at the editor, its code is fetched beside the sign-in check and not after it.
if (window.location.pathname.startsWith("/edit/")) void editorCode().catch(() => {});

const NotFound = () => (
  <div className="page">
    <PageHeader title="Page not found">There is nothing at this address.</PageHeader>
    <Link to={paths.home}>Go to Home</Link>
  </div>
);

/** The pages of a video from an idea: there only while the API offers it. */
function FacelessOnly() {
  return useUser().faceless ? <Outlet /> : <NotFound />;
}

function Unreachable() {
  const { state, refresh } = useSession();
  if (state.kind !== "error") return null;
  return (
    <div className="cloud-centre">
      <div className="stack">
        <ErrorNotice problem={state.problem} />
        <Button variant="primary" onClick={() => void refresh()}>
          Try again
        </Button>
      </div>
    </div>
  );
}

/** The sign-in pages: someone already signed in is taken on to where they were headed. */
function SignedOutOnly() {
  const { state } = useSession();
  const from = (useLocation().state as { from?: string } | null)?.from;
  if (state.kind === "loading") return <Waiting />;
  if (state.kind === "error") return <Unreachable />;
  // A path on this site only: `//host` or `/\host` is another one.
  return state.kind === "in" ? <Navigate to={from && /^\/(?![/\\])/.test(from) ? from : paths.home} replace /> : <Outlet />;
}

function SignedInOnly() {
  const { state } = useSession();
  const location = useLocation();
  if (state.kind === "loading") return <Waiting />;
  if (state.kind === "error") return <Unreachable />;
  if (state.kind === "out") return <Navigate to={paths.signin} replace state={state.returnTo ? { from: `${location.pathname}${location.search}` } : null} />;
  // Keyed by the account, so one person's screens are never kept for the next.
  return (
    <UploadProvider key={state.user.id}>
      <Outlet />
    </UploadProvider>
  );
}

export function CloudApp() {
  return (
    <>
      <div className="dock">
        <AnalyticsBanner />
        <StatusBanner />
      </div>
      <Routes>
        {/* Open to everyone, signed in or not. */}
        <Route path={paths.privacy} element={<Suspense fallback={<Waiting />}><Privacy /></Suspense>} />
        <Route path={paths.terms} element={<Suspense fallback={<Waiting />}><Terms /></Suspense>} />
        <Route path={paths.verify} element={<Verify />} />
        <Route path={paths.reset} element={<Reset />} />
        <Route path={paths.forgot} element={<Forgot />} />
        <Route element={<SignedOutOnly />}>
          <Route path={paths.signin} element={<SignIn />} />
          <Route path={paths.signup} element={<SignUp />} />
          <Route path={paths.checkEmail} element={<CheckEmail />} />
        </Route>
        <Route element={<SignedInOnly />}>
          <Route element={<Shell />}>
            <Route index element={<Home />} />
            <Route path="jobs/:id" element={<JobPage />} />
            <Route path="edit/:jobId/:clip" element={<EditorPage />} />
            <Route element={<FacelessOnly />}>
              <Route path="faceless" element={<IdeaPage />} />
              <Route path="faceless/:id" element={<ScriptPage />} />
            </Route>
            <Route path="account" element={<Account />} />
            <Route path="templates" element={<BrandPage />} />
            <Route path="*" element={<NotFound />} />
          </Route>
        </Route>
      </Routes>
    </>
  );
}
