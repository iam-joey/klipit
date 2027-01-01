// Every page of the Cloud website, by address (paths.ts). It has to be inside a router and the services and session providers.

import { Fragment, Suspense, type ReactNode } from "react";
import { Navigate, Outlet, Route, Routes, useLocation } from "react-router-dom";
import { Button, ErrorNotice, Spinner } from "../ui";
import { AnalyticsBanner } from "./AnalyticsBanner";
import { CheckEmail } from "./CheckEmail";
import { Forgot } from "./Forgot";
import { Home } from "./Home";
import { JobPage } from "./JobPage";
import { lazyPage, PageBoundary } from "./lazyPage";
import { NotFound } from "./NotFound";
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
const AdminPage = lazyPage(() => import("./admin/AdminPage").then((made) => made.AdminPage));
const Account = lazyPage(() => import("./Account").then((made) => made.Account));
const BrandPage = lazyPage(() => import("./brand/BrandPage").then((made) => made.BrandPage));
const IdeaPage = lazyPage(() => import("./Faceless").then((made) => made.IdeaPage));
const ScriptPage = lazyPage(() => import("./Faceless").then((made) => made.ScriptPage));
const Privacy = lazyPage(() => import("./Privacy").then((made) => made.Privacy));
const Terms = lazyPage(() => import("./Terms").then((made) => made.Terms));
const Unsubscribe = lazyPage(() => import("./Unsubscribe").then((made) => made.Unsubscribe));

// The editor brings the caption fonts, styles and stickers with it.
const editorCode = () => import("./editor/EditorPage");
const EditorPage = lazyPage(() => editorCode().then((made) => made.EditorPage));
// Opened straight at the editor, its code is fetched beside the sign-in check and not after it.
if (window.location.pathname.startsWith("/edit/")) void editorCode().catch(() => {});

/** A page open to everyone whose code is fetched when it is opened: failing at that stays here, with an upload going on as it was. */
function Fetched({ children }: { children: ReactNode }) {
  return (
    <PageBoundary at={useLocation().pathname}>
      <Suspense fallback={<Waiting />}>{children}</Suspense>
    </PageBoundary>
  );
}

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
    <Fragment key={state.user.id}>
      <Outlet />
    </Fragment>
  );
}

export function CloudApp() {
  return (
    // (Above the pages, all of them: leaving the signed-in ones does not stop an upload.)
    <UploadProvider>
      <div className="dock">
        <AnalyticsBanner />
        <StatusBanner />
      </div>
      <Routes>
        {/* Open to everyone, signed in or not. */}
        <Route path={paths.privacy} element={<Fetched><Privacy /></Fetched>} />
        <Route path={paths.terms} element={<Fetched><Terms /></Fetched>} />
        <Route path={paths.verify} element={<Verify />} />
        <Route path={paths.reset} element={<Reset />} />
        <Route path={paths.forgot} element={<Forgot />} />
        <Route path={paths.unsubscribe} element={<Fetched><Unsubscribe /></Fetched>} />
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
            {/* In no menu; the API shows it to admins alone. */}
            <Route path={paths.admin} element={<AdminPage />} />
            <Route path="*" element={<NotFound />} />
          </Route>
        </Route>
      </Routes>
    </UploadProvider>
  );
}
