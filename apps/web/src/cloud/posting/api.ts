// Posting clips to YouTube, TikTok and Facebook (apps/api/src/posting, docs/phase6-posting.md), over the Cloud website's client. Answers are held to their shape.

import { webAddress, type ApiRequest } from "../../bridge/cloudApi";

export type Platform = "youtube" | "tiktok" | "facebook";
export const PLATFORM_NAMES: Record<Platform, string> = { youtube: "YouTube", tiktok: "TikTok", facebook: "Facebook" };

export interface SocialAccount {
  id: string;
  platform: Platform;
  name: string;
  /** The platform no longer takes its login. */
  reconnect: boolean;
}

export interface Social {
  /** Where posting is open. */
  platforms: Platform[];
  accounts: SocialAccount[];
}

/** What an account allows now. */
export interface AccountOptions {
  privacy: string[];
  /** The clip's cover picture can be set (YouTube, Facebook). */
  cover: boolean;
  nickname: string;
  commentOff: boolean;
  duetOff: boolean;
  stitchOff: boolean;
  /** 0: no limit said. */
  maxSeconds: number;
}

export type PostState = "waiting" | "sending" | "processing" | "posted" | "failed" | "unsure";

export interface SocialPost {
  id: string;
  accountId: string;
  account: string;
  platform: Platform;
  clip: number;
  state: PostState;
  postAt: string;
  note: string | null;
  url: string | null;
}

export interface NewPost {
  jobId: string;
  clip: number;
  accountId: string;
  title: string;
  text: string;
  hashtags: string;
  privacy: string;
  /** ISO time; left out: now. */
  at?: string;
  cover?: boolean;
  coverSecond?: number;
  ai?: boolean;
  madeForKids?: boolean;
  comment?: boolean;
  duet?: boolean;
  stitch?: boolean;
  yourBrand?: boolean;
  branded?: boolean;
}

export interface PostingApi {
  social(): Promise<Social>;
  /** The address of the platform's login. */
  connect(platform: Platform): Promise<{ url: string }>;
  disconnect(accountId: string): Promise<void>;
  options(accountId: string): Promise<AccountOptions>;
  posts(jobId: string): Promise<SocialPost[]>;
  create(post: NewPost): Promise<void>;
  /** Takes back a waiting post, or removes a finished one from the list. */
  remove(postId: string): Promise<void>;
  retry(postId: string): Promise<void>;
  /** For an unsure post: whether the person found it on the platform. */
  answer(postId: string, posted: boolean): Promise<void>;
}

type Body = Record<string, unknown>;
const bodies = (value: unknown): Body[] => (Array.isArray(value) ? value.filter((v): v is Body => typeof v === "object" && v !== null) : []);
const texts = (value: unknown): string[] => (Array.isArray(value) ? value.filter((v): v is string => typeof v === "string") : []);
const platform = (value: unknown): value is Platform => value === "youtube" || value === "tiktok" || value === "facebook";
const STATES: PostState[] = ["waiting", "sending", "processing", "posted", "failed", "unsure"];

export function createHttpPosting(request: ApiRequest): PostingApi {
  const id = encodeURIComponent;
  const done = async (promise: Promise<Body>) => void (await promise);
  return {
    async social() {
      const body = await request("GET", "/api/social");
      return {
        platforms: texts(body.platforms).filter(platform),
        accounts: bodies(body.accounts)
          .filter((row) => platform(row.platform))
          .map((row) => ({ id: String(row.id), platform: row.platform as Platform, name: String(row.name ?? ""), reconnect: row.reconnect === true })),
      };
    },
    async connect(where) {
      const body = await request("POST", `/api/social/${id(where)}/connect`);
      // Only a web address is gone to.
      if (!webAddress(body.url)) throw new Error("The login address is not a web address.");
      return { url: String(body.url) };
    },
    disconnect: (accountId) => done(request("DELETE", `/api/social/accounts/${id(accountId)}`)),
    async options(accountId) {
      const body = await request("GET", `/api/social/accounts/${id(accountId)}/options`);
      return {
        privacy: texts(body.privacy),
        cover: body.cover === true,
        nickname: typeof body.nickname === "string" ? body.nickname : "",
        commentOff: body.commentOff === true,
        duetOff: body.duetOff === true,
        stitchOff: body.stitchOff === true,
        maxSeconds: Number(body.maxSeconds) || 0,
      };
    },
    async posts(jobId) {
      const body = await request("GET", `/api/posts?jobId=${id(jobId)}`);
      return bodies(body.posts)
        .filter((row) => platform(row.platform) && STATES.includes(row.state as PostState))
        .map((row) => ({
          id: String(row.id),
          accountId: String(row.accountId),
          account: String(row.account ?? ""),
          platform: row.platform as Platform,
          clip: Number(row.clip),
          state: row.state as PostState,
          postAt: String(row.postAt),
          note: typeof row.note === "string" ? row.note : null,
          // Never `javascript:` or the like behind a link.
          url: webAddress(row.url) ? String(row.url) : null,
        }));
    },
    create: (post) => done(request("POST", "/api/posts", post)),
    remove: (postId) => done(request("DELETE", `/api/posts/${id(postId)}`)),
    retry: (postId) => done(request("POST", `/api/posts/${id(postId)}/retry`)),
    answer: (postId, posted) => done(request("POST", `/api/posts/${id(postId)}/answer`, { posted })),
  };
}
