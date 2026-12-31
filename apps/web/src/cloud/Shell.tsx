import { Link, Outlet, useLocation } from "react-router-dom";
import { creditsText } from "../lib/credits";
import { APP_NAME } from "../lib/steps";
import { Brand } from "./Brand";
import { useCreditBalance } from "./credits";
import { paths } from "./paths";
import { useUser } from "./session";

/** The sidebar (a top bar on a narrow screen) around the signed-in pages. */
export function Shell() {
  const { pathname } = useLocation();
  const { email } = useUser();
  const credits = useCreditBalance();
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
        {item(paths.account, "Account", pathname === paths.account)}
        {credits ? (
          <Link to={paths.account} className={`credits-badge${credits.balance <= 0 ? " out" : ""}`}>
            {credits.balance <= 0 ? "Out of credits" : creditsText(credits.balance)}
          </Link>
        ) : null}
        <span className="cloud-email muted small" title={email}>
          {email}
        </span>
      </nav>
      <main className="main">
        <Outlet />
      </main>
    </div>
  );
}
