// Product analytics: PostHog, five named events, off unless VITE_POSTHOG_KEY is set and the person has said yes
// (docs/integrations/posthog.md). Nothing personal goes:
// no email, user id, video link, file name, clip title or one-time token (docs/security/phase1-requirements.md, W8).

import type { PostHog } from "posthog-js";
import { cleanAddress } from "./scrub";

export type AnalyticsEvent = "signed_up" | "verified" | "job_started" | "first_clip_seen" | "clip_downloaded";

export type AnalyticsChoice = "yes" | "no";

/** Where the person's answer is kept, in this browser. */
const CHOICE = "clipkit.analytics";

type Settings = { VITE_POSTHOG_KEY?: string; VITE_POSTHOG_HOST?: string };

let settings: Settings = {};
let client: Promise<PostHog | null> | null = null;
/** The answer given on this visit, for a browser that keeps nothing. */
let chosen: AnalyticsChoice | null = null;
const listeners = new Set<() => void>();

/** Global Privacy Control, or the older Do Not Track: taken as "no", and the person is not asked. */
const asksNotToBeTracked = () => (navigator as Navigator & { globalPrivacyControl?: boolean }).globalPrivacyControl === true || navigator.doNotTrack === "1";

/** Whether the browser's signal keeps analytics off, whatever was answered. */
export const analyticsBlocked = () => asksNotToBeTracked();

/** null: not asked yet. */
export function analyticsChoice(): AnalyticsChoice | null {
  if (asksNotToBeTracked()) return "no";
  if (chosen) return chosen;
  try {
    const kept = localStorage.getItem(CHOICE);
    return kept === "yes" || kept === "no" ? kept : null;
  } catch {
    return null;
  }
}

/** Whether this build has analytics at all. */
export const analyticsAvailable = () => !!settings.VITE_POSTHOG_KEY;

export function onAnalyticsChange(listener: () => void): () => void {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

let listening = false;

/** An answer given in another tab counts in this one at once. */
function followOtherTabs(): void {
  if (listening) return;
  listening = true;
  window.addEventListener("storage", (event) => {
    if (event.key !== CHOICE && event.key !== null) return;
    chosen = null;
    if (analyticsChoice() === "yes") load();
    else stop();
    listeners.forEach((listener) => listener());
  });
}

/** Nothing of PostHog is loaded, stored or sent until the person has said yes. */
export function startAnalytics(env: Settings = import.meta.env): void {
  settings = env;
  followOtherTabs();
  if (analyticsChoice() === "yes") load();
  listeners.forEach((listener) => listener());
}

export function chooseAnalytics(choice: AnalyticsChoice): void {
  // The browser's signal wins: a yes is neither acted on nor kept.
  if (choice === "yes" && asksNotToBeTracked()) return;
  chosen = choice;
  try {
    localStorage.setItem(CHOICE, choice);
  } catch {
    /* asked again next visit */
  }
  if (choice === "yes") load();
  else stop();
  listeners.forEach((listener) => listener());
}

function load(): void {
  const { VITE_POSTHOG_KEY: key, VITE_POSTHOG_HOST: host } = settings;
  if (!key || client || asksNotToBeTracked()) return;
  // Loaded only when there is a key. A blocked or failed load must never break the site.
  client = import("posthog-js").then(
    ({ default: posthog }) => {
      posthog.init(key, {
        api_host: host || "https://us.i.posthog.com",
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

/** Stops sending, and takes away what PostHog kept in this browser. */
function stop(): void {
  const stopped = client;
  client = null;
  void stopped?.then((posthog) => {
    posthog?.reset();
    try {
      for (const name of Object.keys(localStorage)) if (name.startsWith("ph_")) localStorage.removeItem(name);
    } catch {
      /* nothing kept */
    }
  });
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
  // Nothing is noted in the browser for someone who has not said yes.
  if (!client) return;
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
