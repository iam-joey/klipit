// The stand-in for posting to Instagram (see mock.ts): keys, the login, two connected accounts, and posts that go through their steps. It follows the
// engine's rules in the words it answers with, so that the screens can be built and tested without Meta.

import { toProblem } from "../lib/problem";
import type { Boost } from "./boost";
import type { Bridge, BoostPick, EngineEvent, InstagramAccount, InstagramLessons, InstagramNumbers, InstagramPost, InstagramPostStats, InstagramState, InstagramStatus } from "./types";

const REDIRECT = "http://localhost:47813/instagram/callback";
const SCOPES = ["instagram_basic", "instagram_content_publish", "instagram_manage_insights", "pages_show_list", "pages_read_engagement", "pages_manage_posts", "business_management"];

const ACCOUNTS: InstagramAccount[] = [
  { ig_user_id: "17841400000001", username: "podcastpage", picture: null, page_id: "PAGE1", page_name: "Podcast FB Page", needs_reconnect: false, needs_stats_reconnect: false },
  { ig_user_id: "17841400000002", username: "gamingpage", picture: null, page_id: "PAGE2", page_name: "Gaming FB Page", needs_reconnect: false, needs_stats_reconnect: false },
  { ig_user_id: "17841400000003", username: "clipsdaily", picture: null, page_id: "PAGE3", page_name: "Clips Daily", needs_reconnect: false, needs_stats_reconnect: false },
];

const STEPS: [InstagramState, string][] = [
  ["exporting", "Making the clip at full quality…"],
  ["uploading", "Uploading the video to Instagram…"],
  ["processing", "Instagram is processing the video…"],
  ["publishing", "Publishing…"],
];

/** "posted": two accounts with reels already posted and their numbers; "statsreconnect": the same, but the second account's login cannot read the numbers;
 * "lessons": eight reels that have all had their two days, so that "What works" has lessons to show. */
export type InstagramScenario = "empty" | "keys" | "connected" | "reconnect" | "posted" | "statsreconnect" | "lessons" | "http";

const NOW = () => Math.floor(Date.now() / 1000);
const HOUR = 3600;

/** A reel that went out `agoSeconds` ago, for the screens that list what was posted. */
function postedReel(n: number, account: InstagramAccount, title: string, caption: string, agoSeconds: number): InstagramPost {
  const at = NOW() - agoSeconds;
  return {
    id: `post-${at}-${n}`,
    video_key: `yt-sample${n}`,
    clip_id: `clip-${n}`,
    title,
    account: account.ig_user_id,
    username: account.username,
    caption,
    cover: null,
    share_to_feed: true,
    post_at: null,
    state: "posted",
    progress: { since: 0, fraction: null, bytes_sent: 0, bytes_total: 0 },
    failed_step: null,
    detail: null,
    cover_note: null,
    late_secs: null,
    late_closed: false,
    media_id: `1790000000000${n}`,
    permalink: `https://www.instagram.com/reel/SAMPLE${n}/`,
    attempts: 1,
    retry_at: null,
    unsure: false,
    created_at: at - 300,
    updated_at: at,
    posted_at: at,
    practice: false,
  };
}

/** Made-up numbers for a reel that grow with its age, the same each time for the same post. */
function numbersFor(post: InstagramPost, ageSeconds: number): InstagramNumbers {
  const seed = (Number(post.media_id?.slice(-1)) || 1) + 1;
  const grown = Math.min(1, ageSeconds / (48 * HOUR));
  const views = Math.round(seed * 4200 * (0.2 + grown));
  return {
    views,
    reach: Math.round(views * 0.72),
    likes: Math.round(views * 0.06),
    comments: Math.round(views * 0.004),
    shares: Math.round(views * 0.011),
    saved: Math.round(views * 0.013),
    total_interactions: Math.round(views * 0.09),
    avg_watch_ms: 6500 + seed * 2300,
    total_watch_ms: views * (6500 + seed * 2300),
  };
}

export function createInstagramMock({ scenario, say, freeze, fast, stopAt, boosts }: { scenario: InstagramScenario; say: (event: EngineEvent) => void; freeze: boolean; fast: boolean; stopAt?: InstagramState; /** The boosts made so far (Boost's own mock keeps them): a reel with one is "already boosted". */ boosts?: () => Promise<Boost[]> }): Pick<Bridge, "instagramStatus" | "instagramSaveApp" | "instagramConnect" | "instagramCancelConnect" | "instagramRemoveAccount" | "instagramCheckAccounts" | "instagramPosts" | "instagramStats" | "instagramRefreshStats" | "instagramLessons" | "instagramBoostPicks" | "instagramPost" | "instagramRetry" | "instagramRemovePost"> {
  let appId: string | null = scenario === "empty" ? null : "1234567890123456";
  let secret = scenario !== "empty";
  const connected = scenario === "connected" || scenario === "posted" || scenario === "statsreconnect" || scenario === "lessons";
  let accounts: InstagramAccount[] = connected
    ? ACCOUNTS.slice(0, 2).map((a, index) => ({ ...a, needs_stats_reconnect: scenario === "statsreconnect" && index === 1 }))
    : scenario === "reconnect"
      ? ACCOUNTS.slice(0, 2).map((a, index) => ({ ...a, needs_reconnect: index === 1 }))
      : [];
  let posts: InstagramPost[] =
    scenario === "lessons"
      ? Array.from({ length: 8 }, (_, index) => postedReel(index + 1, ACCOUNTS[index % 2], `Reel ${index + 1}`, `Reel number ${index + 1} #podcast`, (3 + index * 2) * 24 * HOUR))
      : scenario === "posted" || scenario === "statsreconnect"
      ? [
          postedReel(1, ACCOUNTS[0], "Kai waited", "Kai waited three years for this answer.\n#podcast #startup", 9 * 24 * HOUR),
          postedReel(2, ACCOUNTS[1], "The last-second clutch", "You will not believe how this round ended, and the chat lost it completely after the second kill", 30 * HOUR),
          postedReel(3, ACCOUNTS[0], "Why sleep beats coffee", "Why sleep beats coffee #health", 5 * HOUR),
          postedReel(4, ACCOUNTS[1], "Brand new", "Posted a minute ago", 90),
        ]
      : [];
  let next = 1;
  let waiting: ((value: InstagramStatus | null) => void) | null = null;
  /** When the Refresh button was last pressed: the numbers it gives are read at that time. */
  let asked = 0;
  /** The readings of each posted reel: one about every few hours from when it was posted, as if the hourly asking had been running; none for a reel that is minutes old. */
  const stats = (): InstagramPostStats[] =>
    posts
      .filter((post) => post.state === "posted" && post.media_id && post.posted_at)
      .map((post): InstagramPostStats => {
        const age = NOW() - post.posted_at!;
        const blocked = accounts.find((a) => a.ig_user_id === post.account)?.needs_stats_reconnect ?? false;
        const times = age < 600 || blocked ? [] : [...new Set([Math.min(age, 3 * HOUR), Math.min(age, 26 * HOUR), age].filter((t) => t >= 600))].sort((a, b) => a - b);
        return {
          post_id: post.id,
          media_id: post.media_id!,
          last_try: asked || NOW() - 120,
          thumbnail_url: null,
          note: blocked ? "Reconnect Instagram to see stats." : null,
          snapshots: times.map((t) => ({ taken_at: post.posted_at! + t, ...numbersFor(post, t) })),
        };
      });
  /** What works: for "lessons" a made-up answer with lessons in it; otherwise the same counting as the engine does, which is "not enough yet" for these few reels. */
  const lessons = (): InstagramLessons => {
    const done = posts.filter((post) => post.state === "posted" && post.posted_at && NOW() - post.posted_at >= 48 * HOUR);
    const waiting = posts.filter((post) => post.state === "posted" && post.posted_at && NOW() - post.posted_at < 48 * HOUR).length;
    const top = [...done].sort((a, b) => (numbersFor(b, 48 * HOUR).views ?? 0) - (numbersFor(a, 48 * HOUR).views ?? 0))[0];
    const best = top
      ? { post_id: top.id, title: top.title, caption: top.caption, username: top.username, permalink: top.permalink, posted_at: top.posted_at!, views: numbersFor(top, 48 * HOUR).views ?? 0, from_first_reading: false, traits: ["Hook at the start", "No music", "Podcast", "38 s long", "Podcast punch captions"] }
      : null;
    if (scenario !== "lessons") return { status: "not_enough", counted: done.length, needed: 6, waiting, from_first_reading: 0, lessons: [], best };
    return {
      status: "ready",
      counted: done.length,
      needed: 6,
      waiting,
      from_first_reading: 0,
      best,
      lessons: [
        { factor: "hook", metric: "views", text: "Clips with a hook at the start got 2.3\u00d7 more views (5 vs 4 posts)", also: ["They were shared more per view, too."], ratio: 2.3, better_posts: 5, other_posts: 4 },
        { factor: "length", metric: "views", text: "Clips 30 to 45 s long got 1.7\u00d7 more views than clips under 30 s long (4 vs 3 posts)", also: [], ratio: 1.7, better_posts: 4, other_posts: 3 },
        { factor: "hour", metric: "watch_time", text: "Reels posted in the evening kept people watching 1.4\u00d7 longer than reels posted in the morning (3 vs 3 posts)", also: [], ratio: 1.4, better_posts: 3, other_posts: 3 },
      ],
    };
  };
  /** Boost pick: a reel with a boost is "already boosted", under a day is too early, over three weeks too old; of the rest the first one (two for "lessons") is
   * good to boost, the next few maybe, and the others not worth it. The real rules are in the engine (crates/instagram/src/boost_pick.rs). */
  const picks = async () => {
    const made = (await boosts?.()) ?? [];
    const open = new Set(made.filter((boost) => boost.stage !== "failed" && boost.stage !== "rejected").map((boost) => boost.post_id));
    const sorted = posts.filter((post) => post.state === "posted" && post.posted_at).sort((a, b) => b.posted_at! - a.posted_at! || (a.id < b.id ? 1 : -1));
    let rank = 0;
    const found: BoostPick[] = sorted.map((post) => {
      const age = NOW() - post.posted_at!;
      const pick = (verdict: BoostPick["verdict"], reason: string, score: number | null = null): BoostPick => ({ post_id: post.id, verdict, reason, score });
      if (open.has(post.id)) return pick("already_boosted", "You already boosted this reel");
      if (age > 21 * 24 * HOUR) return pick("too_old", "Posted over 3 weeks ago. Boosting an old reel rarely pays");
      if (age < 24 * HOUR) return pick("too_early", "Posted less than a day ago. Give it time to show how it does");
      const place = rank++;
      if (place < (scenario === "lessons" ? 2 : 1)) return pick("good", place === 0 ? "People share it 3\u00d7 more than your other reels" : "People save it 2.1\u00d7 more than your other reels", 1.9 - place * 0.3);
      if (place < 5) return pick("maybe", "About as well as your usual reel", 1);
      return pick("dont", place % 2 ? "People leave early: average watch 4 s of 38 s" : "Fewer views and shares than your usual reel", 0.6);
    });
    const best = found.filter((pick) => pick.verdict === "good").map((pick) => pick.post_id);
    return { picks: found, best };
  };
  // "http": the web app reached over plain http on a Tailscale name, which Facebook refuses.
  const redirectOf = () =>
    scenario === "http"
      ? { redirect_url: "http://macmini.tail1234.ts.net:47820/instagram/callback", redirect_ok: false, redirect_problem: "Facebook only accepts https addresses to come back to, and this one is http://macmini.tail1234.ts.net:47820/instagram/callback. Reach Clipkit over https and start the server with --public-url https://your-address.", web: true }
      : { redirect_ok: true, redirect_problem: null, web: false };
  const status = (): InstagramStatus => ({ redirect_url: REDIRECT, app_id: appId, has_secret: secret, accounts: accounts.map((a) => ({ ...a })), practice: false, scopes: SCOPES, ...redirectOf() });
  const delay = (ms: number) => (fast ? Promise.resolve() : new Promise((done) => setTimeout(done, ms)));
  const change = (id: string, patch: Partial<InstagramPost>) => {
    const old = posts.find((p) => p.id === id);
    if (!old) return;
    const post = { ...old, ...patch, updated_at: Math.floor(Date.now() / 1000) };
    posts = posts.map((p) => (p.id === id ? post : p));
    say({ type: "instagram", post });
  };

  /** Takes a post through its steps, the export and the upload with a percentage, Instagram's processing and the publishing without. A post for later
   * waits; with `freeze` it stays where it is. A caption with "[fail]" in it fails while uploading, to see what the screen says. */
  async function run(id: string) {
    const clock = () => Math.floor(Date.now() / 1000);
    const size = 48_000_000;
    for (const [state, detail] of STEPS) {
      await delay(1100);
      if (freeze) return;
      const counted = state === "exporting" || state === "uploading";
      change(id, { state, detail, progress: { since: clock(), fraction: counted ? 0 : null, bytes_sent: 0, bytes_total: state === "uploading" ? size : 0 }, failed_step: null });
      // For pictures of the screen: stop at a step, with a progress that shows well ("failed" stops there for good, at the upload).
      if (stopAt === state || (stopAt === "failed" && state === "uploading")) {
        const fraction = state === "exporting" ? 0.42 : state === "uploading" ? (stopAt === "failed" ? 0.4 : 0.6) : null;
        const progress = { since: clock() - 42, fraction, bytes_sent: state === "uploading" ? Math.round(size * (fraction ?? 0)) : 0, bytes_total: state === "uploading" ? size : 0 };
        return stopAt === "failed" ? change(id, { state: "failed", failed_step: "uploading", progress, detail: "Instagram does not accept this video's format." }) : change(id, { progress });
      }
      const parts = counted ? 5 : state === "processing" ? 3 : 0;
      for (let part = 1; part <= parts; part++) {
        await delay(counted ? 260 : 1000);
        if (freeze) return;
        if (state === "uploading" && part === 3 && posts.find((p) => p.id === id)?.caption.includes("[fail]")) {
          await delay(900);
          return change(id, { state: "failed", failed_step: "uploading", detail: "Instagram does not accept this video's format." });
        }
        if (counted) change(id, { progress: { since: clock(), fraction: part / parts, bytes_sent: state === "uploading" ? Math.round((size * part) / parts) : 0, bytes_total: state === "uploading" ? size : 0 } });
      }
    }
    await delay(1100);
    if (freeze) return;
    change(id, { state: "posted", detail: null, media_id: `1790000${Date.now()}`, permalink: `https://www.instagram.com/reel/PRACTICE${id}/`, posted_at: clock() });
  }

  return {
    instagramStatus: async () => status(),
    async instagramSaveApp(id, appSecret) {
      if (!/^\d+$/.test(id.trim())) throw toProblem({ code: "bad_input", message: "That does not look like an App ID.", fix: "It is a number of about 15 digits, at the top of your app's Settings → Basic page on Meta's website.", subject: null, detail: null });
      if (!appSecret.trim() && !secret) throw toProblem({ code: "bad_input", message: "The App Secret is empty.", fix: "Press Show next to App Secret on your app's Settings → Basic page, and copy it here.", subject: null, detail: null });
      appId = id.trim();
      if (appSecret.trim()) secret = true;
      return status();
    },
    async instagramConnect() {
      if (!appId || !secret) throw toProblem({ code: "bad_input", message: "The App ID and App Secret are not saved yet.", fix: "Paste both from your Meta app into the boxes above, then press Connect Instagram.", subject: null, detail: null });
      const found = await new Promise<InstagramStatus | null>((done) => {
        waiting = (value) => done(value);
        void delay(1200).then(() => {
          if (!waiting) return;
          waiting = null;
          accounts = ACCOUNTS.slice(0, 2).map((a) => ({ ...a }));
          done(status());
        });
      });
      if (!found) throw toProblem({ code: "cancelled", message: "Stopped.", fix: null, subject: null, detail: null });
      return found;
    },
    async instagramCancelConnect() {
      const was = waiting !== null;
      const stop = waiting;
      waiting = null;
      stop?.(null);
      return was;
    },
    async instagramRemoveAccount(id) {
      accounts = accounts.filter((a) => a.ig_user_id !== id);
      return status();
    },
    instagramCheckAccounts: async () => accounts.map((a) => ({ ...a })),
    instagramStats: async () => stats(),
    instagramLessons: async () => lessons(),
    instagramBoostPicks: picks,
    async instagramRefreshStats() {
      await delay(600);
      asked = NOW();
      const blocked = accounts.filter((a) => a.needs_stats_reconnect).map((a) => a.ig_user_id);
      return { stats: stats(), round: { read: posts.filter((p) => p.state === "posted").length - posts.filter((p) => blocked.includes(p.account)).length, failed: blocked.length ? 1 : 0, needs_reconnect: blocked } };
    },
    instagramPosts: async (videoKey) => posts.filter((p) => !videoKey || p.video_key === videoKey),
    async instagramPost(request) {
      const now = Math.floor(Date.now() / 1000);
      const added = request.accounts.map((account): InstagramPost => {
        const found = accounts.find((a) => a.ig_user_id === account);
        if (!found) throw toProblem({ code: "bad_input", message: "That Instagram account is not connected any more.", fix: "Connect it again in Settings.", subject: null, detail: null });
        if (found.needs_reconnect) throw toProblem({ code: "bad_input", message: `The login of @${found.username} no longer works.`, fix: "Press Reconnect in Settings → Instagram, then post again.", subject: null, detail: null });
        return {
          id: `post-${now}-${next++}`,
          video_key: request.video_key,
          clip_id: request.clip_id,
          title: request.title,
          account,
          username: found.username,
          caption: request.caption,
          cover: request.cover,
          share_to_feed: request.share_to_feed,
          post_at: request.post_at && request.post_at > now ? request.post_at : null,
          state: "queued",
          progress: { since: 0, fraction: null, bytes_sent: 0, bytes_total: 0 },
          failed_step: null,
          detail: null,
          cover_note: null,
          late_secs: null,
          late_closed: false,
          media_id: null,
          permalink: null,
          attempts: 0,
          retry_at: null,
          unsure: false,
          created_at: now,
          updated_at: now,
          posted_at: null,
          practice: false,
        };
      });
      posts = [...posts, ...added];
      for (const post of added) {
        say({ type: "instagram", post });
        if (!post.post_at) void run(post.id);
      }
      return added;
    },
    async instagramRetry(id) {
      change(id, { state: "queued", detail: null, unsure: false, failed_step: null, progress: { since: 0, fraction: null, bytes_sent: 0, bytes_total: 0 } });
      void run(id);
      return posts.find((p) => p.id === id)!;
    },
    async instagramRemovePost(id) {
      posts = posts.filter((p) => p.id !== id);
      return true;
    },
  };
}
