// The Cloud website's entry (`npm run dev:cloud`, `npm run build:cloud`: vite.config.ts puts this in place of ../main.tsx).

import { StrictMode } from "react";
import { createRoot, type RootOptions } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import { startAnalytics } from "./analytics";
import { CloudApp } from "./CloudApp";
import { ErrorBoundary } from "./ErrorBoundary";
import { paths } from "./paths";
import { cleanedReturn } from "./returnAddress";
import { detectServices, ServicesProvider } from "./services";
import { SessionProvider } from "./session";
import "../ui/styles.css";
import "./cloud.css";

/** Sentry's part of the page, when the build has a DSN. Failing to load it must not stop the site. */
async function monitoring(): Promise<RootOptions> {
  const dsn = import.meta.env.VITE_SENTRY_DSN;
  if (!dsn) return {};
  try {
    return (await import("./monitoring")).startMonitoring(dsn);
  } catch {
    return {};
  }
}

// Back from paying, the address holds the buyer's email: out with it before error reports or analytics start.
const cleaned = window.location.pathname === paths.account ? cleanedReturn(window.location.search) : null;
if (cleaned !== null) window.history.replaceState(window.history.state, "", paths.account + cleaned);

void (async () => {
  const errors = await monitoring();
  startAnalytics();
  const services = await detectServices();
  createRoot(document.getElementById("root")!, errors).render(
    <StrictMode>
      <ErrorBoundary>
        <ServicesProvider services={services}>
          <BrowserRouter>
            <SessionProvider>
              <CloudApp />
            </SessionProvider>
          </BrowserRouter>
        </ServicesProvider>
      </ErrorBoundary>
    </StrictMode>,
  );
})();
