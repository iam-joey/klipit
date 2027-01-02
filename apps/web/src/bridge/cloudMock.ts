// A stand-in for apps/api that follows docs/phase1-plan.md, kept in memory: for tests (vitest), for developing the website without the API
// (`npm run dev:cloud`, then `?mock`), and, served over HTTP by e2e-phase1/server.ts, for the browser tests. NOT the real API: no hashing, no R2, and
// a job just moves along a clock. It must stay runnable by plain Node (types only erased, no imports of the app).

export interface MockOptions {
  /** The clock, in milliseconds. */
  now?: () => number;
  /** How long a new job waits in line, and how long each of its steps and clips takes. */
  queueMs?: number;
  stepMs?: number;
  partSize?: number;
  /** Credits a new account starts with. */
  credits?: number;
  /** Where part URLs and clip files point. */
  filesUrl?: string;
  /** Offer credit packs, as the API does with PAYMENTS_ENABLED. */
  selling?: boolean;
  /** Credits owed after a refunded payment. */
  owed?: number;
  /** Offer editing of finished clips, as the API does with EDITOR_ENABLED. On unless said otherwise. */
  editable?: boolean;
  /** Make videos from an idea, as the API does with FACELESS_ENABLED. On unless said otherwise. */
  faceless?: boolean;
  /** Draw motion graphics, as the API does with MOTION_ENABLED. On unless said otherwise. */
  motion?: boolean;
  /** Offer the clean look, as the API does with CLEAN_ENABLED. Off unless said otherwise. */
  clean?: boolean;
  /** Offer b-roll with "Edit my video", as the API does with BROLL_ENABLED. Off unless said otherwise. */
  broll?: boolean;
  /** Post clips to YouTube, TikTok and Facebook, as the API does with its *_POST_ENABLED flags. Off unless said otherwise. */
  posting?: boolean;
}

export interface MockRequest {
  method: string;
  path: string;
  /** The session id from the cookie, if any. */
  session: string | null;
  body: unknown;
}

export interface MockResponse {
  status: number;
  body: unknown;
  /** A session to set as the cookie; "" clears it. */
  session?: string;
}

export interface MockMail {
  to: string;
  kind: "verify" | "reset";
  token: string;
  /** The website's address for it, which the real API's email holds. */
  path: string;
}

interface User {
  id: string;
  email: string;
  password: string;
  verified: boolean;
  balance: number;
  /** Whether they are emailed when a video is ready; unset: yes. */
  emailReady?: boolean;
}
interface MockAccount {
  id: string;
  userId: string;
  platform: string;
  name: string;
  reconnect: boolean;
}

interface MockPost {
  id: string;
  userId: string;
  accountId: string;
  platform: string;
  jobId: string;
  clip: number;
  title: string;
  postAt: string;
  fails: boolean;
  lost: boolean;
  /** What the person said of an unsure post. */
  answered: string | null;
}

interface Upload {
  id: string;
  userId: string;
  key: string;
  size: number;
  partSize: number;
  parts: Map<number, { etag: string; size: number }>;
  completed: boolean;
}
interface MockJob {
  id: string;
  userId: string;
  title: string;
  createdAt: number;
  clips: number;
  /** An "Edit my video" job. */
  whole: boolean;
  /** A whole recording asked for with b-roll. */
  broll?: boolean;
  /** A video from an idea, or (`script`) the job that writes its script. */
  faceless?: { seconds: number; script?: { title: string; lines: { text: string; say?: string; picture?: string }[] } };
  credits: number;
  canceled: boolean;
  fails: Failure;
  settled: boolean;
}

export const MOCK_INVITE = "BETA-1";
export const MOCK_USER = { email: "me@example.com", password: "correct horse battery" };

const MOCK_PACKS = [
  { id: "small", credits: 500, priceCents: 500, currency: "USD" },
  { id: "medium", credits: 1000, priceCents: 1000, currency: "USD" },
  { id: "large", credits: 2500, priceCents: 2500, currency: "USD" },
];
const STEPS = ["fetch", "transcript", "pick", "render", "finish"];
const WHOLE_STEPS = ["fetch", "transcript", "clean", "render", "finish"];
/** What the API adds for b-roll at the usual margin (`brollPrice`). */
const MOCK_BROLL_CREDITS = 12;
const CLIP_TITLES = ["The part nobody tells you", "Why it took ten years", "He said it on air", "The one rule I keep", "What changed my mind", "Start before you are ready"];
const CLIP_REASONS = ["Opens on a surprise and answers it before the end.", "A short story with a clear turn people will want to finish.", "A bold line that people are likely to argue about.", "One piece of advice, said simply, that is easy to send to a friend.", "A change of mind, told honestly, with the reason for it.", "A strong first line that stops the scroll."];
/** A link with one of these in it is a video YouTube will not give, with the API's words (apps/api/src/failures.ts). */
const REFUSED_LINKS: Record<string, [code: string, message: string, fix: string]> = {
  private: ["private", "That video is private.", "Upload the file instead."],
  "age-limited": ["age_restricted", "That video is age-restricted.", "Upload the file instead."],
  "live-stream": ["live_stream", "That stream is still live.", "Try again when it has ended."],
  "missing-vid": ["not_found", "That video was not found.", "Check the link."],
  "hours-video": ["bad_input", "That video is more than 4 hours long, which is more than Clipkit takes.", "Try a shorter video."],
};

/** Why a mock job fails, in the API's codes and words (apps/api/src/failures.ts); null when it does not. */
type Failure = keyof typeof FAILURES | null;
const FAILURES = {
  no_speech: ["No speech was found in this video.", "Try a video where people talk."],
  too_long_for_credits: ["This video is longer than your credits pay for.", "Use a shorter video, or add credits."],
  not_allowed: ["We cannot make a video from that.", "Leave out real people, brands, adult content and violence, and try again."],
};

// A video from an idea (docs/phase3-faceless.md), with the API's numbers.
const MOCK_SCRIPT_CREDITS = 9;
const MOCK_SCRIPT_CHARGE = 5;
export const MOCK_LENGTHS = [
  { seconds: 30, credits: 36, maxLines: 8, maxWords: 85, maxChars: 600 },
  { seconds: 45, credits: 45, maxLines: 12, maxWords: 125, maxChars: 900 },
  { seconds: 60, credits: 51, maxLines: 15, maxWords: 170, maxChars: 1200 },
];
export const MOCK_SCRIPT = [
  { text: "Ek din chhote Hanuman ko bhookh lagi.", say: "एक दिन छोटे हनुमान को भूख लगी।", picture: "a small monkey child looking up at the sky" },
  { text: "Unhone sooraj ko aam samajh liya.", say: "उन्होंने सूरज को आम समझ लिया।", picture: "a glowing sun shaped like a mango" },
  { text: "Aur chhalaang laga di!", say: "और छलांग लगा दी!", picture: "a monkey child leaping into the clouds" },
  { text: "Poora aasmaan dekhta reh gaya.", picture: "clouds and birds watching in surprise" },
];

const fail = (status: number, code: string, message: string, fix: string): MockResponse => ({ status, body: { code, message, fix } });
const ok = (body: unknown = {}, session?: string): MockResponse => ({ status: 200, body, session });

export function createMockCloud(options: MockOptions = {}) {
  const now = options.now ?? Date.now;
  const settings = { queueMs: options.queueMs ?? 4000, stepMs: options.stepMs ?? 2000, partSize: options.partSize ?? 8 * 1024 * 1024, credits: options.credits ?? 100, filesUrl: options.filesUrl ?? "/__files" };
  let serial = 0;
  const nextId = (prefix: string) => `${prefix}_${++serial}_${Math.random().toString(36).slice(2, 8)}`;
  const users = new Map<string, User>();
  const sessions = new Map<string, string>();
  /** Failed sign-ins per address. */
  const failures = new Map<string, number>();
  const tokens = new Map<string, { email: string; kind: MockMail["kind"] }>();
  const uploads = new Map<string, Upload>();
  const jobs = new Map<string, MockJob>();
  const mail: MockMail[] = [];
  const accounts: MockAccount[] = [];
  const posts: MockPost[] = [];
  const addUser = (email: string, password: string, verified: boolean) => {
    const user = { id: nextId("u"), email, password, verified, balance: settings.credits };
    users.set(email, user);
    return user;
  };
  addUser(MOCK_USER.email, MOCK_USER.password, true);

  const sendMail = (to: string, kind: MockMail["kind"]) => {
    const token = nextId("t");
    tokens.set(token, { email: to, kind });
    mail.push({ to, kind, token, path: `/${kind}#token=${token}` });
  };

  const userOf = (session: string | null) => {
    const email = session ? sessions.get(session) : undefined;
    return email ? users.get(email) : undefined;
  };

  const kindOf = (job: MockJob) => (job.faceless ? (job.faceless.script ? "faceless_script" : "faceless") : job.whole ? "edit_full" : "clips");

  /** The routes of a video from an idea; null for any other. */
  function faceless(route: string, data: Record<string, unknown>, user: User): MockResponse | null {
    if (!route.includes(" /api/faceless")) return null;
    if (options.faceless === false) return fail(503, "not_yet", "Videos from an idea are not open yet.", "");
    if (route === "GET /api/faceless") return ok({ languages: ["en", "hi", "hinglish"], scriptCredits: MOCK_SCRIPT_CREDITS, lengths: MOCK_LENGTHS });
    const add = (title: string, credits: number, clips: number, made: NonNullable<MockJob["faceless"]>, fails: Failure) => {
      const id = nextId("job");
      jobs.set(id, { id, userId: user.id, title, createdAt: now(), clips, whole: false, faceless: made, credits, canceled: false, fails, settled: false });
      user.balance -= credits;
      return ok({ jobId: id, credits });
    };
    const out = (credits: number) => fail(402, "out_of_credits", "Out of credits.", `This video needs about ${credits} credits; you have ${user.balance}.`);
    if (route === "POST /api/faceless/scripts") {
      const idea = String(data.idea ?? "").trim();
      if (idea.length < 3) return fail(400, "bad_input", "Say what the video is about in 3 to 300 characters.", "");
      if (user.balance < MOCK_SCRIPT_CREDITS) return out(MOCK_SCRIPT_CREDITS);
      // An idea with "forbidden" in it is one the filter refuses.
      const script = { title: idea.length > 60 ? `${idea.slice(0, 57)}…` : idea, lines: MOCK_SCRIPT };
      return add("Video script", MOCK_SCRIPT_CREDITS, 0, { seconds: Number(data.seconds ?? 60), script }, idea.includes("forbidden") ? "not_allowed" : null);
    }
    const read = /^GET \/api\/faceless\/scripts\/([^/]+)$/.exec(route);
    if (read) {
      const job = jobs.get(decodeURIComponent(read[1]));
      if (!job || job.userId !== user.id || !job.faceless?.script) return fail(404, "not_found", "There is nothing here.", "");
      const state = view(job);
      const status = state.status === "done" ? "ready" : state.status === "failed" || state.status === "canceled" ? "failed" : "working";
      return ok({ jobId: job.id, status, seconds: job.faceless.seconds, ...(status === "ready" ? job.faceless.script : {}), ...(state.error ? { error: state.error } : {}) });
    }
    if (route === "POST /api/faceless/videos") {
      const job = jobs.get(String(data.scriptJobId));
      if (!job || job.userId !== user.id || !job.faceless?.script) return fail(404, "not_found", "There is nothing here.", "");
      if (view(job).status !== "done") return fail(409, "script_not_ready", "That script is not ready.", "Wait for it, or write a new one.");
      const length = MOCK_LENGTHS.find((one) => one.seconds === job.faceless!.seconds)!;
      const lines = (data.lines ?? []) as { text?: string }[];
      if (lines.length < 3 || lines.length > length.maxLines || lines.some((line) => !line.text)) return fail(400, "bad_input", "That script does not fit the length.", "");
      if (user.balance < length.credits) return out(length.credits);
      return add(job.faceless.script.title, length.credits, 1, { seconds: length.seconds }, null);
    }
    return fail(404, "not_found", "There is nothing here.", "");
  }

  /**
   * The routes of posting; null for any other. Connecting goes straight back, connected. A post for now is uploading, then posted two
   * steps later; one whose text says "fail" fails, one that says "lost" is unsure.
   */
  function posting(route: string, data: Record<string, unknown>, user: User): MockResponse | null {
    if (!/ \/api\/(social|posts)\b/.test(route)) return null;
    const notOpen = fail(503, "not_yet", "Posting there is not open yet.", "");
    const missing = fail(404, "not_found", "There is nothing here.", "");
    const mine = accounts.filter((account) => account.userId === user.id);
    const platforms = options.posting ? ["youtube", "tiktok", "facebook"] : [];
    if (route === "GET /api/social") return ok({ platforms, accounts: mine.map(({ id, platform, name, reconnect }) => ({ id, platform, name, reconnect })) });
    const connecting = /^POST \/api\/social\/(youtube|tiktok|facebook)\/connect$/.exec(route);
    if (connecting) {
      if (!options.posting) return notOpen;
      const platform = connecting[1];
      const name = platform === "youtube" ? "My Channel" : platform === "tiktok" ? "Tik Person" : "Podcast Page";
      if (!mine.some((account) => account.platform === platform)) accounts.push({ id: nextId("acc"), userId: user.id, platform, name, reconnect: false });
      return ok({ url: "/account?social=connected" });
    }
    const accountRoute = /^(DELETE|GET) \/api\/social\/accounts\/([^/]+?)(\/options)?$/.exec(route);
    if (accountRoute) {
      const account = mine.find((one) => one.id === decodeURIComponent(accountRoute[2]));
      if (!account) return missing;
      if (accountRoute[1] === "DELETE") {
        accounts.splice(accounts.indexOf(account), 1);
        for (let at = posts.length - 1; at >= 0; at--) if (posts[at].accountId === account.id) posts.splice(at, 1);
        return ok();
      }
      if (account.platform === "tiktok") return ok({ nickname: account.name, privacy: ["PUBLIC_TO_EVERYONE", "MUTUAL_FOLLOW_FRIENDS", "SELF_ONLY"], commentOff: false, duetOff: true, stitchOff: false, maxSeconds: 180 });
      return ok({ privacy: account.platform === "youtube" ? ["public", "unlisted", "private"] : ["public"], cover: account.platform === "youtube" });
    }
    /** Where a post stands, from the clock. */
    const shown = (post: MockPost) => {
      const since = now() - Date.parse(post.postAt);
      const state = post.answered ?? (since < 0 ? "waiting" : since < settings.stepMs ? "sending" : since < 2 * settings.stepMs ? "processing" : post.fails ? "failed" : post.lost ? "unsure" : "posted");
      return {
        id: post.id,
        accountId: post.accountId,
        account: accounts.find((account) => account.id === post.accountId)?.name ?? "",
        platform: post.platform,
        jobId: post.jobId,
        clip: post.clip,
        title: post.title,
        state,
        postAt: post.postAt,
        note: state === "failed" ? "The platform refused it." : state === "unsure" ? "Look there whether it is there." : null,
        url: state === "posted" ? `https://example.com/${post.platform}/${post.id}` : null,
      };
    };
    const own = posts.filter((post) => post.userId === user.id);
    if (route.startsWith("GET /api/posts")) {
      const jobId = new URLSearchParams(route.split("?")[1]).get("jobId");
      return ok({ posts: own.filter((post) => !jobId || post.jobId === jobId).map(shown).reverse() });
    }
    if (route === "POST /api/posts") {
      const account = mine.find((one) => one.id === data.accountId);
      if (!account) return missing;
      if (own.some((post) => post.accountId === account.id && post.jobId === data.jobId && post.clip === data.clip && shown(post).state !== "failed")) {
        return fail(409, "bad_input", "This clip is already posted, or waiting to be, on that account.", "");
      }
      const words = `${String(data.title)} ${String(data.text)}`;
      const post: MockPost = { id: nextId("post"), userId: user.id, accountId: account.id, platform: account.platform, jobId: String(data.jobId), clip: Number(data.clip), title: String(data.title), postAt: String(data.at ?? new Date(now()).toISOString()), fails: words.includes("fail"), lost: words.includes("lost"), answered: null };
      posts.push(post);
      return ok(shown(post));
    }
    const postRoute = /^(DELETE|POST) \/api\/posts\/([^/]+?)(\/retry|\/answer)?$/.exec(route);
    if (postRoute) {
      const post = own.find((one) => one.id === decodeURIComponent(postRoute[2]));
      if (!post) return missing;
      if (postRoute[1] === "DELETE") posts.splice(posts.indexOf(post), 1);
      else if (postRoute[3] === "/answer" && data.posted === true) post.answered = "posted";
      else Object.assign(post, { postAt: new Date(now()).toISOString(), fails: false, lost: false, answered: null });
      return ok();
    }
    return missing;
  }

  /** Where a job stands right now, from the clock: in line, then the steps one by one, clips appearing during `render`. */
  function view(job: MockJob) {
    const { queueMs, stepMs } = settings;
    const elapsed = now() - job.createdAt;
    // The render step lasts one stepMs for each clip.
    const names = job.faceless ? (job.faceless.script ? ["script"] : ["voice", "pictures", "render"]) : job.whole ? (job.broll ? WHOLE_STEPS.flatMap((step) => (step === "clean" ? [step, "broll"] : [step])) : WHOLE_STEPS) : STEPS;
    const lengths = names.map((name) => (name === "render" ? stepMs * job.clips : stepMs));
    const total = queueMs + lengths.reduce((a, b) => a + b, 0);
    let start = queueMs;
    let failedAt = -1;
    const steps = names.map((name, i) => {
      const from = start;
      start += lengths[i];
      // The engine finds a video too long as soon as it has it; the rest goes wrong later.
      if (job.fails && i === (job.fails === "no_speech" ? 2 : 0) && elapsed >= from) failedAt = i;
      const state = failedAt === i ? "failed" : failedAt >= 0 ? "waiting" : elapsed >= start ? "done" : elapsed >= from ? "running" : "waiting";
      return { name, state };
    });
    const renderStart = queueMs + lengths.slice(0, names.indexOf("render")).reduce((a, b) => a + b, 0);
    const ready = job.fails ? 0 : Math.max(0, Math.min(job.clips, Math.floor((elapsed - renderStart) / stepMs)));
    const status = job.canceled ? "canceled" : failedAt >= 0 ? "failed" : elapsed >= total ? "done" : elapsed >= queueMs ? "running" : "queued";
    if (!job.settled && status === "failed") {
      job.settled = true;
      const user = [...users.values()].find((u) => u.id === job.userId);
      if (user) user.balance += job.credits;
    }
    // A script is charged what it cost, which is less than was held.
    if (!job.settled && status === "done" && job.faceless?.script) {
      job.settled = true;
      const user = [...users.values()].find((u) => u.id === job.userId);
      if (user) user.balance += job.credits - MOCK_SCRIPT_CHARGE;
    }
    return {
      kind: kindOf(job),
      status,
      editable: job.faceless ? false : (options.editable ?? true),
      title: job.title,
      queuePosition: status === "queued" ? (elapsed < queueMs / 2 ? 2 : 1) : null,
      etaSeconds: status === "queued" || status === "running" ? Math.ceil((total - elapsed) / 1000) : null,
      steps,
      clips: Array.from({ length: job.canceled ? 0 : ready }, (_, i) => ({
        n: i + 1,
        title: job.whole || job.faceless ? job.title : CLIP_TITLES[i % CLIP_TITLES.length],
        seconds: 32 + ((i * 7) % 26),
        // Presigned links change with every answer, as these do.
        previewUrl: `${settings.filesUrl}/clips/${job.id}/${i + 1}.mp4?sig=${now()}`,
        downloadUrl: `${settings.filesUrl}/clips/${job.id}/${i + 1}.mp4?download=1&sig=${now()}`,
        thumbnailUrl: `${settings.filesUrl}/clips/${job.id}/${i + 1}.jpg?sig=${now()}`,
        ...(!job.whole && !job.faceless && { reason: CLIP_REASONS[i % CLIP_REASONS.length] }),
      })),
      ...(status === "failed" && job.fails ? { error: { code: job.fails, message: FAILURES[job.fails][0], fix: FAILURES[job.fails][1] } } : {}),
    };
  }

  /** An upload as the API answers it, with links signed now. */
  function plan(upload: Upload) {
    const signed = new Date(now()).toISOString().replace(/[-:]|\.\d{3}/g, "");
    const parts = Array.from({ length: Math.max(1, Math.ceil(upload.size / upload.partSize)) }, (_, i) => ({ n: i + 1, url: `${settings.filesUrl}/parts/${upload.id}/${i + 1}?X-Amz-Date=${signed}&X-Amz-Expires=3600` }));
    return { uploadId: upload.id, key: upload.key, partSize: upload.partSize, parts };
  }

  /**
   * What a source would cost. By its link or name: "long" is priced high, the marks of `REFUSED_LINKS` cannot be had,
   * "silent" and "overrun" fail later.
   */
  function price(source: unknown, user: User): { credits: number; etaSeconds: number; title: string; fails: Failure } | MockResponse {
    const from = source as { type?: string; url?: string; key?: string; keys?: string[] };
    const failure = (text: string): Failure => (text.includes("silent") ? "no_speech" : text.includes("overrun") ? "too_long_for_credits" : null);
    if (from?.type === "youtube" && from.url) {
      const refused = Object.entries(REFUSED_LINKS).find(([mark]) => from.url!.includes(mark))?.[1];
      if (refused) return fail(422, ...refused);
      return { credits: from.url.includes("long") ? 500 : 12, etaSeconds: 180, title: from.url, fails: failure(from.url) };
    }
    if (from?.type === "upload") {
      // Several files to be joined cost and last as much as all of them.
      const names: string[] = [];
      for (const key of from.keys ?? [from.key]) {
        const upload = [...uploads.values()].find((u) => u.key === key && u.userId === user.id && u.completed);
        if (!upload) return fail(404, "upload_missing", "That upload is not there any more.", "Upload the file again.");
        names.push(upload.key.split("/").pop() ?? "video");
      }
      // (A file named "long" anywhere among them makes the whole too long; the title is the first one's.)
      const title = names.find((name) => name.includes("long")) ?? names[0];
      return { credits: 8 * names.length, etaSeconds: 150, title, fails: failure(names.join(" ")) };
    }
    return fail(400, "bad_source", "Nothing to make clips from.", "Paste a link or upload a video.");
  }

  function handle({ method, path, session, body }: MockRequest): MockResponse {
    const data = (body ?? {}) as Record<string, never>;
    const route = `${method} ${path}`;
    // The test mailbox apps/api offers in local development (docs/security/phase1-requirements.md, section 13).
    if (method === "GET" && path.startsWith("/__test/outbox?to=")) {
      const to = decodeURIComponent(path.slice("/__test/outbox?to=".length));
      return ok({ messages: mail.filter((m) => m.to === to).map(({ kind, token }) => ({ kind, token })) });
    }
    const who = (u: User) => ({ id: u.id, email: u.email, emailVerified: u.verified });
    if (route === "POST /api/unsubscribe") {
      // The mock's token is not signed: "unsubscribe." and the address.
      const found = users.get(String(data.token).replace(/^unsubscribe\./, ""));
      if (!found || !String(data.token).startsWith("unsubscribe.")) return fail(400, "bad_token", "That link is not right.", "Sign in and switch the emails off on your Account page.");
      found.emailReady = false;
      return ok();
    }
    if (route === "POST /api/auth/signup") {
      const { email, password, invite, turnstile } = data as Record<string, string>;
      if (String(password ?? "").length < 10) return fail(400, "bad_input", "Use a password of at least 10 characters.", "");
      if (invite !== MOCK_INVITE) return fail(403, "invite_required", "That invite code is not right.", "");
      if (!turnstile) return fail(400, "turnstile_failed", "The check that you are a person did not pass.", "Try it again.");
      // The same answer for an address that has an account, and no session yet. An unconfirmed one gets one more link.
      const known = users.get(email) ?? addUser(email, password, false);
      if (!known.verified) sendMail(email, "verify");
      return ok({ ok: true });
    }
    if (route === "POST /api/auth/verify") {
      const known = tokens.get(String(data.token));
      const user = known?.kind === "verify" ? users.get(known.email) : undefined;
      if (!user) return fail(400, "bad_token", "That link is old or already used.", "Ask for a new one.");
      if (!data.password) return fail(400, "password_needed", "Type the password you chose when you signed up.", "");
      if (data.password !== user.password) return fail(403, "bad_input", "That is not the password chosen at sign-up.", 'Try again, or set a new one with "Forgot your password".');
      user.verified = true;
      return ok();
    }
    if (route === "POST /api/auth/signin") {
      const { email, password, turnstile } = data as Record<string, string>;
      const failed = failures.get(email) ?? 0;
      if (failed >= 3 && !turnstile) return fail(400, "turnstile_failed", "The check that you are a person did not pass.", "Try it again.");
      const user = users.get(email);
      // An unconfirmed account answers like a wrong password.
      if (!user || !user.verified || user.password !== password) {
        failures.set(email, failed + 1);
        return fail(401, "not_signed_in", "The email or the password is not right.", "If you have just signed up, open the link we emailed you first.");
      }
      failures.delete(email);
      const id = nextId("s");
      sessions.set(id, email);
      return ok(who(user), id);
    }
    if (route === "POST /api/auth/signout") {
      if (session) sessions.delete(session);
      return ok({}, "");
    }
    if (route === "POST /api/auth/forgot") {
      if (users.has(String(data.email))) sendMail(String(data.email), "reset");
      return ok();
    }
    if (route === "POST /api/auth/reset") {
      const { token, password } = data as Record<string, string>;
      const known = tokens.get(token);
      const user = known?.kind === "reset" ? users.get(known.email) : undefined;
      if (!user) return fail(400, "bad_token", "That link is old or already used.", "Ask for a new one.");
      if (String(password ?? "").length < 10) return fail(400, "weak_password", "That password is too short.", "Use at least 10 characters.");
      tokens.delete(token);
      user.password = password;
      user.verified = true;
      for (const [id, email] of sessions) if (email === user.email) sessions.delete(id);
      return ok();
    }

    const user = userOf(session);
    if (!user) return fail(401, "not_signed_in", "You are not signed in.", "Sign in and try again.");
    if (route === "PATCH /api/me") {
      user.emailReady = data.emailReady === true;
      return ok({ emailReady: user.emailReady });
    }
    if (route === "GET /api/me") return ok({ ...who(user), emailReady: user.emailReady !== false, editor: options.editable ?? true, faceless: options.faceless ?? true, motion: options.motion ?? true, clean: options.clean === true, broll: options.broll === true, posting: options.posting ? ["youtube", "tiktok", "facebook"] : [] });
    const social = posting(route, data, user);
    if (social) return social;
    const idea = faceless(route, data, user);
    if (idea) return idea;
    if (route === "POST /api/me/export") {
      const mine = [...jobs.values()].filter((j) => j.userId === user.id).map((j) => ({ id: j.id, status: view(j).status, title: j.title }));
      const files = [...uploads.values()].filter((u) => u.userId === user.id && u.completed).map((u) => ({ path: u.key, bytes: u.size }));
      return ok({ account: { id: user.id, email: user.email }, jobs: mine, files });
    }
    if (route === "DELETE /api/me") {
      if (data.password !== (user.password as never)) return fail(403, "bad_input", "That password is not right.", "Type it again.");
      users.delete(user.email);
      for (const [id, email] of sessions) if (email === user.email) sessions.delete(id);
      for (const [id, job] of jobs) if (job.userId === user.id) jobs.delete(id);
      return ok({}, "");
    }
    if (route === "GET /api/credits") {
      const held = [...jobs.values()].filter((j) => j.userId === user.id && ["queued", "running"].includes(view(j).status)).reduce((sum, j) => sum + j.credits, 0);
      // `balance` includes what is held, as the API answers.
      return ok({ balance: user.balance + held, held, packs: options.selling ? MOCK_PACKS : [], owed: options.owed ?? 0 });
    }
    if (route === "POST /api/payments/checkout") {
      // The real API answers with Dodo's payment page; the mock sends the browser straight back.
      if (!options.selling || !MOCK_PACKS.some((pack) => pack.id === data.pack)) return fail(404, "not_found", "There is nothing here.", "");
      return ok({ url: "/account?checkout=returned" });
    }
    if (route === "POST /api/uploads") {
      const { name, size, type } = data as unknown as { name: string; size: number; type: string };
      if (!String(type).startsWith("video/")) return fail(415, "bad_type", "That is not a video file.", "Choose an MP4, MOV, WebM or MKV file.");
      const id = nextId("up");
      const key = `u/${user.id}/uploads/${id}/${name}`;
      uploads.set(id, { id, userId: user.id, key, size, partSize: settings.partSize, parts: new Map(), completed: false });
      return ok(plan(uploads.get(id)!));
    }
    const uploadRoute = /^\/api\/uploads\/([^/]+)(\/complete)?$/.exec(path);
    if (uploadRoute) {
      const upload = uploads.get(decodeURIComponent(uploadRoute[1]));
      if (!upload || upload.userId !== user.id) return fail(404, "upload_missing", "That upload is not there any more.", "Upload the file again.");
      if (method === "GET" && !uploadRoute[2]) return upload.completed ? fail(409, "bad_input", "That upload is already finished.", "") : ok(plan(upload));
      if (method === "DELETE" && !uploadRoute[2]) {
        uploads.delete(upload.id);
        return ok();
      }
      if (method === "POST" && uploadRoute[2]) {
        const finished = () => ok({ uploadId: upload.id, key: upload.key, size: upload.size });
        if (upload.completed) return finished();
        const sent = (data as unknown as { parts: { n: number; etag: string }[] }).parts ?? [];
        const all = sent.every((p) => upload.parts.get(p.n)?.etag === p.etag) && [...upload.parts.values()].reduce((sum, p) => sum + p.size, 0) === upload.size && sent.length === upload.parts.size;
        if (!all) return fail(400, "upload_incomplete", "The upload is not complete.", "Upload the file again.");
        // A file named "broken" is one the engine cannot read: it is thrown away.
        if (upload.key.includes("broken")) {
          uploads.delete(upload.id);
          return fail(400, "bad_file", "That file could not be read.", "Export it again as MP4.");
        }
        upload.completed = true;
        return finished();
      }
    }
    if (route === "POST /api/jobs/estimate" || route === "POST /api/jobs") {
      const whole = (data as { kind?: string }).kind === "edit_full";
      const priced = price(data.source, user);
      if ("status" in priced) return priced;
      // B-roll asked for with the edit is paid for with it.
      const broll = whole && options.broll === true && (data as { autoEdit?: { broll?: boolean } }).autoEdit?.broll === true;
      if (broll) priced.credits += MOCK_BROLL_CREDITS;
      // A file named "long" is a recording of over 15 minutes.
      if (whole && (data.source as { type?: string }).type !== "upload") return fail(400, "bad_input", "Only a video you upload can be edited for now.", "Upload the file.");
      if (whole && (data.source as { keys?: string[] }).keys && priced.title.includes("long")) return fail(400, "too_long", "Together those files are over 15 minutes long, which is more than can be edited for now.", "Remove some of them, or edit them in two goes.");
      if (whole && priced.title.includes("long")) return fail(400, "too_long", "That recording is over 15 minutes long, which is more than can be edited for now.", "Record it in shorter parts, and edit each.");
      const keys = (data.source as { keys?: string[] }).keys;
      if (keys && !whole) return fail(400, "bad_input", "Only \"Edit my video\" joins several files.", "Choose one file to make clips from.");
      // (Every file is taken to be a minute long.)
      if (route.endsWith("estimate")) return ok({ credits: priced.credits, etaSeconds: priced.etaSeconds, ...(keys && { seconds: 60 * keys.length }) });
      if (priced.credits > user.balance) return fail(402, "out_of_credits", "Out of credits.", `This video needs about ${priced.credits} credits; you have ${user.balance}.`);
      const max = Number((data.options as unknown as { maxClips?: number })?.maxClips) || 10;
      const id = nextId("job");
      jobs.set(id, { id, userId: user.id, title: priced.title, createdAt: now(), clips: whole ? 1 : Math.min(3, max), whole, broll, credits: priced.credits, canceled: false, fails: priced.fails, settled: false });
      user.balance -= priced.credits;
      return ok({ jobId: id });
    }
    if (route === "GET /api/jobs") {
      // Scripts are not among a person's videos.
      const mine = [...jobs.values()].filter((j) => j.userId === user.id && !j.faceless?.script).reverse();
      return ok({ jobs: mine.map((j) => ({ jobId: j.id, kind: kindOf(j), status: view(j).status, title: j.title, createdAt: Math.floor(j.createdAt / 1000) })) });
    }
    const jobRoute = /^\/api\/jobs\/([^/]+)$/.exec(path);
    if (jobRoute) {
      const job = jobs.get(decodeURIComponent(jobRoute[1]));
      if (!job || job.userId !== user.id) return fail(404, "job_missing", "That video was not found.", "Go to Home to see your videos.");
      if (method === "GET") return ok(view(job));
      if (method === "DELETE") {
        const state = view(job).status;
        if (state === "queued" || state === "running") {
          job.canceled = true;
          job.settled = true;
          user.balance += job.credits;
        }
        return ok();
      }
    }
    return fail(404, "not_found", "There is nothing at this address.", "Reload the page.");
  }

  /** One part arriving at "R2". The ETag, or a status when it is refused. */
  function putPart(uploadId: string, n: number, size: number): { etag: string } | { status: number } {
    const upload = uploads.get(uploadId);
    if (!upload) return { status: 404 };
    const etag = `"${uploadId}-${n}-${size}"`;
    upload.parts.set(n, { etag, size });
    return { etag };
  }

  // A browser's own cookie jar, for calling the mock without a server.
  let jar: string | null = null;
  const fetcher = (async (input: RequestInfo | URL, init?: RequestInit) => {
    const url = new URL(String(input), "http://mock");
    // The one list that is asked for one video's.
    const answer = handle({ method: init?.method ?? "GET", path: url.pathname === "/api/posts" ? url.pathname + url.search : url.pathname, session: jar, body: init?.body ? JSON.parse(String(init.body)) : undefined });
    if (answer.session !== undefined) jar = answer.session || null;
    return new Response(JSON.stringify(answer.body), { status: answer.status, headers: { "Content-Type": "application/json" } });
  }) as typeof fetch;

  return {
    handle,
    putPart,
    fetch: fetcher,
    mail,
    settings,
    addUser,
    /** Ends every session, as an expired cookie would. */
    expireSessions: () => sessions.clear(),
  };
}

export type MockCloud = ReturnType<typeof createMockCloud>;
