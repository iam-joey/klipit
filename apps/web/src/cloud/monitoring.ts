// Error reports: Sentry, off unless VITE_SENTRY_DSN is set (docs/integrations/sentry.md). main.tsx loads this file only then.

import { breadcrumbsIntegration, init, reactErrorHandler } from "@sentry/react";
import type { RootOptions } from "react-dom/client";
import { cleanAddress } from "./scrub";

const scrubAddresses = (data: Record<string, unknown> | undefined) => {
  for (const name of ["url", "from", "to", "Referer"]) if (typeof data?.[name] === "string") data[name] = cleanAddress(data[name]);
};

/** Starts Sentry and gives back what React has to report its errors with. */
export function startMonitoring(dsn: string): RootOptions {
  init({
    dsn,
    dataCollection: { userInfo: false, cookies: false, httpHeaders: false, httpBodies: [], urlQueryParams: false },
    // Clicks would carry what is written on the page (a clip's title), and the console anything at all. Sessions count visitors.
    integrations: (defaults) => [...defaults.filter(({ name }) => !["Breadcrumbs", "Console", "BrowserSession"].includes(name)), breadcrumbsIntegration({ dom: false })],
    beforeBreadcrumb(breadcrumb) {
      scrubAddresses(breadcrumb.data);
      return breadcrumb;
    },
    beforeSend(event) {
      if (event.request?.url) event.request.url = cleanAddress(event.request.url);
      scrubAddresses(event.request?.headers);
      return event;
    },
  });
  return { onUncaughtError: reactErrorHandler(), onCaughtError: reactErrorHandler(), onRecoverableError: reactErrorHandler() };
}
