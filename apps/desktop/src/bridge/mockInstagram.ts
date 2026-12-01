// The stand-in for posting to Instagram (see mock.ts): keys, the login, two connected accounts, and posts that go through their steps. It follows the
// engine's rules in the words it answers with, so that the screens can be built and tested without Meta.

import { toProblem } from "../lib/problem";
import type { Bridge, EngineEvent, InstagramAccount, InstagramPost, InstagramState, InstagramStatus } from "./types";

const REDIRECT = "http://localhost:47813/instagram/callback";
const SCOPES = ["instagram_basic", "instagram_content_publish", "pages_show_list", "pages_read_engagement", "pages_manage_posts", "business_management"];

const ACCOUNTS: InstagramAccount[] = [
  { ig_user_id: "17841400000001", username: "podcastpage", picture: null, page_id: "PAGE1", page_name: "Podcast FB Page", needs_reconnect: false },
  { ig_user_id: "17841400000002", username: "gamingpage", picture: null, page_id: "PAGE2", page_name: "Gaming FB Page", needs_reconnect: false },
  { ig_user_id: "17841400000003", username: "clipsdaily", picture: null, page_id: "PAGE3", page_name: "Clips Daily", needs_reconnect: false },
];

const STEPS: [InstagramState, string][] = [
  ["exporting", "Making the clip at full quality…"],
  ["uploading", "Uploading the video to Instagram…"],
  ["processing", "Instagram is processing the video…"],
  ["publishing", "Publishing…"],
];

export type InstagramScenario = "empty" | "keys" | "connected" | "reconnect";

export function createInstagramMock({ scenario, say, freeze, fast, stopAt }: { scenario: InstagramScenario; say: (event: EngineEvent) => void; freeze: boolean; fast: boolean; stopAt?: InstagramState }): Pick<Bridge, "instagramStatus" | "instagramSaveApp" | "instagramConnect" | "instagramCancelConnect" | "instagramRemoveAccount" | "instagramCheckAccounts" | "instagramPosts" | "instagramPost" | "instagramRetry" | "instagramRemovePost"> {
  let appId: string | null = scenario === "empty" ? null : "1234567890123456";
  let secret = scenario !== "empty";
  let accounts: InstagramAccount[] = scenario === "connected" ? ACCOUNTS.slice(0, 2).map((a) => ({ ...a })) : scenario === "reconnect" ? ACCOUNTS.slice(0, 2).map((a, index) => ({ ...a, needs_reconnect: index === 1 })) : [];
  let posts: InstagramPost[] = [];
  let next = 1;
  let waiting: ((value: InstagramStatus | null) => void) | null = null;
  const status = (): InstagramStatus => ({ redirect_url: REDIRECT, app_id: appId, has_secret: secret, accounts: accounts.map((a) => ({ ...a })), practice: false, scopes: SCOPES });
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
    change(id, { state: "posted", detail: null, permalink: `https://www.instagram.com/reel/PRACTICE${id}/`, posted_at: clock() });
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
