// The question PostHog waits for. Shown only in a build with analytics, until it is answered.

import { useSyncExternalStore } from "react";
import { Link } from "react-router-dom";
import { Button } from "../ui";
import { analyticsAvailable, analyticsChoice, chooseAnalytics, onAnalyticsChange } from "./analytics";
import { paths } from "./paths";

/** The answer so far; "off" in a build without analytics. */
export const useAnalyticsChoice = () => useSyncExternalStore(onAnalyticsChange, () => (analyticsAvailable() ? analyticsChoice() : "off"));

export function AnalyticsBanner() {
  if (useAnalyticsChoice() !== null) return null;
  return (
    <section className="notice consent" aria-label="Analytics">
      <div>
        May we count how the site is used? PostHog would record a few actions, such as that a video was started, without your email address, links or file names. It keeps a
        random identifier in this browser. <Link to={paths.privacy}>Privacy Policy</Link>
      </div>
      <div className="row">
        <Button onClick={() => chooseAnalytics("no")}>No thanks</Button>
        <Button onClick={() => chooseAnalytics("yes")}>Allow analytics</Button>
      </div>
    </section>
  );
}
