// The stand-in for Boost (see mock.ts): set-up, two ad accounts, the limit, and boosts that go from in review to running. It follows the engine's rules
// (the confirm, the total, the limit, one boost per reel) in the words it answers with, so the screens can be built and tested without Meta.

import { toProblem } from "../lib/problem";
import { BOOST_SETUP_SUBJECT, type AdAccount, type Boost, type BoostGoal, type BoostStage, type BoostStatus } from "./boost";
import type { Bridge, InstagramPost } from "./types";

const ACCOUNTS: AdAccount[] = [
  { id: "act_1111", name: "Clipkit India", currency: "INR", status: 1 },
  { id: "act_2222", name: "Old US account", currency: "USD", status: 2 },
];

/** "off": Boost is not set up. "ready": set up, no boosts yet. "boosts": set up, with a finished, a running and a rejected boost on the sample reels. */
export type BoostScenario = "off" | "ready" | "boosts";

const NOW = () => Math.floor(Date.now() / 1000);
const DAY = 86_400;
const EU = new Set(["AT", "BE", "BG", "HR", "CY", "CZ", "DK", "EE", "FI", "FR", "DE", "GR", "HU", "IE", "IT", "LV", "LT", "LU", "MT", "NL", "PL", "PT", "RO", "SK", "SI", "ES", "SE"]);

const bad = (message: string, fix: string | null = null) => toProblem({ code: "bad_input", message, fix, subject: null, detail: null });
const setUpFirst = () => toProblem({ code: "not_signed_in", message: "Boost needs your permission to run ads.", fix: "Press Set up Boost, and tick every permission Facebook asks about.", subject: BOOST_SETUP_SUBJECT, detail: null });

type BoostMethods = "instagramCancelConnect" | "instagramBoostStatus" | "instagramBoostSetUp" | "instagramBoostAdAccounts" | "instagramBoostChooseAccount" | "instagramBoostSetCap" | "instagramBoosts" | "instagramBoostStart" | "instagramBoostRefresh" | "instagramBoostPause" | "instagramBoostResume" | "instagramBoostStop";

export function createBoostMock({ scenario, posts, fast, cancelConnect }: { scenario: BoostScenario; posts: () => Promise<InstagramPost[]>; fast: boolean; /** The Instagram login's own Stop: Boost's login is stopped by the same button. */ cancelConnect: Bridge["instagramCancelConnect"] }): Pick<Bridge, BoostMethods> {
  let loggedIn = scenario !== "off";
  let account: AdAccount | null = scenario !== "off" ? ACCOUNTS[0] : null;
  let cap: number | null = null;
  let boosts: Boost[] = [];
  let seeded = scenario !== "boosts";

  const capNow = () => (account?.currency === "INR" ? (cap ?? 500) : cap);
  const status = (): BoostStatus => ({ logged_in: loggedIn, ad_account: account, ready: loggedIn && account !== null, cap: account ? capNow() : null, cap_is_default: cap === null, most_days: 30, practice: false, scopes: ["ads_management", "ads_read"] });
  const delay = (ms: number) => (fast ? Promise.resolve() : new Promise((done) => setTimeout(done, ms)));
  /** The Facebook login of "Set up Boost": done after a moment, or stopped. */
  let waiting: ((done: boolean) => void) | null = null;
  const waitForLogin = (ms: number) =>
    new Promise<boolean>((done) => {
      waiting = done;
      void delay(ms).then(() => {
        if (waiting === done) {
          waiting = null;
          done(true);
        }
      });
    });

  const make = (post: InstagramPost, n: number, stage: BoostStage, over: Partial<Boost>): Boost => {
    const goal: BoostGoal = "profile_visits";
    const created = NOW() - 3 * DAY + n * 1000;
    return {
      id: `boost-${n}`, key: `key-${n}`, post_id: post.id, media_id: post.media_id ?? "", account: post.account, username: post.username, ad_account: "act_1111", currency: "INR", goal, daily: 100, days: 2, total: 200,
      countries: ["IN"], age_min: 18, age_max: 34, stage, reason: null, created_at: created, start_at: created + 60, end_at: created + 60 + 2 * DAY, numbers: null, last_checked: NOW() - 600, final_read: false, leftovers: [], ...over,
    };
  };
  const seed = async () => {
    if (seeded) return;
    seeded = true;
    const posted = (await posts()).filter((post) => post.state === "posted");
    const [first, second, third] = posted;
    if (first) boosts.push(make(first, 1, "finished", { numbers: { spend: 199.4, reach: 18_400, impressions: 29_000, clicks: 640, results: 512, result_label: "profile visits", cost_per_result: 0.39, taken_at: NOW() - 3600 }, final_read: true }));
    if (second) boosts.push(make(second, 2, "rejected", { reason: "The ad uses music Instagram cannot promote.", created_at: NOW() - 5 * 3600, start_at: NOW() - 5 * 3600, end_at: NOW() + 2 * DAY }));
    if (third) boosts.push(make(third, 3, "running", { created_at: NOW() - 20 * 3600, start_at: NOW() - 20 * 3600, end_at: NOW() + 28 * 3600, numbers: { spend: 83.2, reach: 6_100, impressions: 9_700, clicks: 240, results: 188, result_label: "profile visits", cost_per_result: 0.44, taken_at: NOW() - 900 } }));
  };
  const find = (id: string) => {
    const found = boosts.find((boost) => boost.id === id);
    if (!found) throw bad("That boost is not in the list any more.");
    return found;
  };
  const change = (id: string, patch: Partial<Boost>) => {
    boosts = boosts.map((boost) => (boost.id === id ? { ...boost, ...patch } : boost));
    return find(id);
  };

  return {
    async instagramCancelConnect() {
      const stop = waiting;
      waiting = null;
      if (!stop) return cancelConnect();
      stop(false);
      return true;
    },
    instagramBoostStatus: async () => status(),
    async instagramBoostSetUp() {
      const done = await waitForLogin(1200);
      if (!done) throw toProblem({ code: "cancelled", message: "Stopped.", fix: null, subject: null, detail: null });
      loggedIn = true;
      return { status: status(), ad_accounts: ACCOUNTS.map((a) => ({ ...a })) };
    },
    async instagramBoostAdAccounts() {
      if (!loggedIn) throw setUpFirst();
      return ACCOUNTS.map((a) => ({ ...a }));
    },
    async instagramBoostChooseAccount(id) {
      if (!loggedIn) throw setUpFirst();
      const chosen = ACCOUNTS.find((a) => a.id === id);
      if (!chosen) throw bad("That ad account is not one of yours any more.", "Press Set up Boost to see the list again.");
      if (chosen.status !== 1) throw bad("This ad account is disabled by Meta.", "Fix it in Meta's Ads Manager, or choose another ad account.");
      account = chosen;
      return status();
    },
    async instagramBoostSetCap(max) {
      if (!Number.isInteger(max) || max < 1 || max > 1_000_000) throw bad("That limit does not make sense.", "Type a whole amount, such as 500.");
      if (!account) throw bad("Choose an ad account first: the limit is in its currency.");
      cap = max;
      return status();
    },
    async instagramBoosts() {
      await seed();
      return boosts.map((boost) => ({ ...boost }));
    },
    async instagramBoostStart(request) {
      await seed();
      if (!loggedIn || !account) throw setUpFirst();
      if (!request.confirmed) throw bad("A boost starts only when you confirm it.", "Tick the box that says you agree to spend that amount, then press Boost.");
      const total = request.daily * request.days;
      if (!Number.isInteger(request.daily) || request.daily < 1) throw bad("The daily amount must be at least 1.", "Type a whole amount.");
      if (!Number.isInteger(request.days) || request.days < 1 || request.days > 30) throw bad("A boost runs for 1 to 30 days.");
      if (request.confirmed_total !== total) throw bad("The total you confirmed is not the total of this boost.", "Look at the total in the box, then confirm again.");
      const limit = capNow();
      if (limit === null) throw bad(`Set the most you will ever spend on one boost first, in ${account.currency}.`);
      if (total > limit) throw bad(`This boost would cost up to ${total} ${account.currency}, but your limit per boost is ${limit} ${account.currency}.`, "Lower the daily amount or the days, or raise the limit in the Boost settings.");
      if (request.countries.some((code) => EU.has(code))) throw bad("Boosting to that country is not supported yet: Meta asks for extra paperwork for the European Union.");
      const same = boosts.find((boost) => boost.key === request.key);
      if (same) return { ...same };
      const post = (await posts()).find((p) => p.id === request.post_id);
      if (!post || post.state !== "posted") throw bad("Only a reel that is posted to Instagram can be boosted.");
      if (boosts.some((boost) => boost.post_id === post.id && ["creating", "in_review", "running", "paused", "needs_payment", "problem"].includes(boost.stage))) throw bad("This reel already has a boost that is not over.", "Stop it first, or wait until it ends.");
      await delay(900);
      const now = NOW();
      const boost: Boost = {
        id: `boost-${boosts.length + 1}`, key: request.key, post_id: post.id, media_id: post.media_id ?? "", account: post.account, username: post.username, ad_account: account.id, currency: account.currency, goal: request.goal, daily: request.daily,
        days: request.days, total, countries: request.countries, age_min: request.age_min, age_max: request.age_max, stage: "in_review", reason: null, created_at: now, start_at: now + 60, end_at: now + 60 + request.days * DAY, numbers: null, last_checked: 0,
        final_read: false, leftovers: [],
      };
      boosts = [...boosts, boost];
      return { ...boost };
    },
    async instagramBoostRefresh() {
      await seed();
      await delay(400);
      // Meta's review ends: whatever was in review is now running, with its first numbers.
      boosts = boosts.map((boost) =>
        boost.stage === "in_review" ? { ...boost, stage: "running", last_checked: NOW(), numbers: { spend: 4.5, reach: 310, impressions: 420, clicks: 12, results: 9, result_label: "profile visits", cost_per_result: 0.5, taken_at: NOW() } } : boost,
      );
      return boosts.map((boost) => ({ ...boost }));
    },
    async instagramBoostPause(id) {
      if (!["in_review", "running"].includes(find(id).stage)) throw bad("This boost is not running, so there is nothing to pause.");
      return { ...change(id, { stage: "paused" }) };
    },
    async instagramBoostResume(id) {
      if (find(id).stage !== "paused") throw bad("This boost is not paused.");
      return { ...change(id, { stage: "running" }) };
    },
    async instagramBoostStop(id) {
      if (!["in_review", "running", "paused", "needs_payment", "problem"].includes(find(id).stage)) throw bad("This boost is already over.");
      return { ...change(id, { stage: "stopped", reason: "You stopped it.", final_read: true }) };
    },
  };
}
