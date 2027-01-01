import { Suspense } from "react";
import { Link, Outlet, useLocation } from "react-router-dom";
import { Spinner } from "../ui";
import { creditsText } from "../lib/credits";
import { APP_NAME } from "../lib/steps";
import { Brand } from "./Brand";
import { useCreditBalance } from "./credits";
import { PageBoundary } from "./lazyPage";
import { LegalLinks } from "./LegalLinks";
import { paths } from "./paths";
import { useServices } from "./services";
import { useUser } from "./session";

/** The sidebar (a top bar on a narrow screen) around the signed-in pages. */
export function Shell() {
  const { pathname } = useLocation();
  const { email, editor, faceless } = useUser();
  const { brand } = useServices();
  const credits = useCreditBalance();
  const free = credits ? credits.balance - credits.held : null;
  const item = (to: string, label: string, on: boolean) => (
    <Link to={to} className="nav-item" aria-current={on ? "page" : undefined}>
      {label}
    </Link>
  );
  return (
    <div className="app cloud-app">
      <nav className="sidebar" aria-label="Pages">
        <Link className="brand" to={paths.home}>
          <Brand />
          {APP_NAME}
        </Link>
        {item(paths.home, "Home", pathname === paths.home || pathname.startsWith("/jobs/"))}
        {faceless ? item(paths.faceless, "Idea to video", pathname.startsWith(paths.faceless)) : null}
        {brand && editor ? item(paths.templates, "Templates", pathname === paths.templates) : null}
        {item(paths.account, "Account", pathname === paths.account)}
        {free !== null ? (
          <Link to={paths.account} className={`credits-badge${free <= 0 ? " out" : ""}`}>
            {free <= 0 ? "Out of credits" : creditsText(free)}
          </Link>
        ) : null}
        <span className="cloud-email muted small" title={email}>
          {email}
        </span>
      </nav>
      <main className="main">
        {/* A page whose code is on its way: the way around stays. */}
        <PageBoundary at={pathname}>
          <Suspense
            fallback={
              <div className="cloud-centre">
                <Spinner />
              </div>
            }
          >
            <Outlet />
          </Suspense>
        </PageBoundary>
        <LegalLinks />
      </main>
    </div>
  );
}
