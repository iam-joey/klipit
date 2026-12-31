// Product analytics: PostHog, five named events, off unless VITE_POSTHOG_KEY is set (docs/integrations/posthog.md). Nothing personal goes:
// no email, user id, video link, file name, clip title or one-time token (docs/security/phase1-requirements.md, W8).

import type { PostHog } from "posthog-js";
import { cleanAddress } from "./scrub";

export type AnalyticsEvent = "signed_up" | "verified" | "job_started" | "first_clip_seen" | "clip_downloaded";

let client: Promise<PostHog | null> | null = null;

export function startAnalytics(env: { VITE_POSTHOG_KEY?: string; VITE_POSTHOG_HOST?: string } = import.meta.env): void {
  const key = env.VITE_POSTHOG_KEY;
  if (!key) return;
  // Loaded only when there is a key. A blocked or failed load must never break the site.
  client = import("posthog-js").then(
    ({ default: posthog }) => {
      posthog.init(key, {
        api_host: env.VITE_POSTHOG_HOST || "https://us.i.posthog.com",
        autocapture: false,
        capture_pageview: false,
        capture_pageleave: false,
        capture_performance: false,
        disable_session_recording: true,
        disable_surveys: true,
        disable_external_dependency_loading: true,
        advanced_disable_flags: true,
        persistence: "localStorage",
        person_profiles: "identified_only",
        save_referrer: false,
        save_campaign_params: false,
        // PostHog puts the page's address on every event.
        before_send: (event) => {
          if (event) for (const part of [event.properties, event.$set, event.$set_once]) scrubProperties(part);
          return event;
        },
      });
      return posthog;
    },
    () => null,
  );
}

function scrubProperties(properties: Record<string, unknown> | undefined) {
  for (const [name, value] of Object.entries(properties ?? {})) {
    if (typeof value === "string" && /url|pathname|referrer|href/i.test(name)) properties![name] = cleanAddress(value);
  }
}

export function track(event: AnalyticsEvent, properties?: Record<string, string | number>): void {
  void client?.then((posthog) => posthog?.capture(event, properties));
}

const seen = new Set<string>();

/** `event` once for each `key` in this browser. */
export function trackOnce(key: string, event: AnalyticsEvent): void {
  const stored = `clipkit.tracked.${event}.${key}`;
  if (seen.has(stored)) return;
  seen.add(stored);
  try {
    if (localStorage.getItem(stored)) return;
    localStorage.setItem(stored, "1");
  } catch {
    /* once a visit will do */
  }
  track(event);
}

/** On sign out and account deletion: the next person on this browser is someone else. */
export function resetAnalytics(): void {
  void client?.then((posthog) => posthog?.reset());
}
