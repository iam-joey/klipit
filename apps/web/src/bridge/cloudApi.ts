// The client of Clipkit Cloud's API (apps/api), one method per endpoint of docs/phase1-plan.md ("Website ↔ API"). JSON over HTTPS with the
// `__Host-clipkit_session` cookie. Every failure is thrown as a `CloudError`, which has the contract's `{ code, message, fix }` and so shows in
// `ErrorNotice` like any other Problem. Not the self-hosted server's API: that is `http.ts`.

export interface Me {
  id: string;
  email: string;
  /** The API has editing on (`EDITOR_ENABLED`): the editor, templates and the brand kit. */
  editor?: boolean;
  /** The API makes videos from an idea (`FACELESS_ENABLED`). */
  faceless?: boolean;
  /** The API draws motion graphics (`MOTION_ENABLED`): "Edit my video" offers them. */
  motion?: boolean;
  /** The API makes the clean look (`CLEAN_ENABLED`): "Edit my video" offers a style. */
  clean?: boolean;
  /** The API has b-roll on (`BROLL_ENABLED`): "Edit my video" offers it. */
  broll?: boolean;
  /** Where clips can be posted to (`*_POST_ENABLED`). */
  posting?: string[];
  /** Whether they are emailed when a video is ready. Left out by an API that sends no such email. */
  emailReady?: boolean;
}

export type JobSource =
  | { type: "youtube"; url: string }
  | { type: "upload"; key: string }
  /** "Edit my video" of several files, joined in this order. */
  | { type: "upload"; keys: string[] };

export interface JobOptions {
  contentType: "auto";
  language: "auto";
  maxClips: number;
}

/**
 * What makes clips of a video, or ("Edit my video") cuts the whole of an uploaded one tight, or makes a video from an idea
 * (and, before it, writes its script).
 */
export type JobKind = "clips" | "edit_full" | "faceless" | "faceless_script";

/** The choices of "Edit my video": how hard the talk is cut, the shape of the video made, and whether motion graphics and b-roll are added. */
export interface AutoEdit {
  strength: "light" | "normal" | "strong";
  format: "9:16" | "16:9";
  /** Only sent where the API offers them. */
  motion?: boolean;
  /** Stock footage over the video. Only sent when asked for, where the API offers it. */
  broll?: boolean;
  /** The clean look: opening words, captions with one word highlighted, punch-ins. Only sent where the API offers it. */
  style?: "clean";
}

export interface JobRequest {
  source: JobSource;
  options: JobOptions;
  /** Left out: clips. */
  kind?: "edit_full";
  autoEdit?: AutoEdit;
}

// A video from a typed idea (docs/phase3-faceless.md).

export type FacelessLanguage = "en" | "hi" | "hinglish";

export interface FacelessLength {
  seconds: number;
  /** The most its video costs: what is held. */
  credits: number;
  maxLines: number;
  maxWords: number;
  maxChars: number;
}

export interface FacelessOptions {
  scriptCredits: number;
  lengths: FacelessLength[];
}

export interface ScriptLine {
  /** What is shown as the caption. */
  text: string;
  /** What the voice reads, where that is not `text`. */
  say?: string;
  /** What is drawn; left out, the picture is drawn from the line. */
  picture?: string;
}

export interface Script {
  status: "working" | "ready" | "failed";
  seconds: number;
  title: string | null;
  lines: ScriptLine[];
  error: { code: string; message: string; fix: string | null } | null;
}

export interface Estimate {
  credits: number;
  etaSeconds: number;
  /** For several files joined: their length together. */
  seconds?: number;
}

export type JobStatus = "queued" | "running" | "done" | "failed" | "canceled";

export interface JobStep {
  /** `fetch`, `transcript`, `pick`, `render` or `finish`. */
  name: string;
  state: "waiting" | "running" | "done" | "failed";
}

export interface Clip {
  n: number;
  title: string;
  seconds: number;
  previewUrl: string;
  downloadUrl: string;
  thumbnailUrl: string | null;
  /** In a line, why this moment was picked; only clips picked from a longer video have it. */
  reason?: string;
}

export interface Job {
  kind: JobKind;
  status: JobStatus;
  /** Place in line, 1 first; null once it is running. */
  queuePosition: number | null;
  etaSeconds: number | null;
  steps: JobStep[];
  clips: Clip[];
  /** Whether these clips can be opened in the editor, as the API says. */
  editable: boolean;
  /** Why a failed job failed, when the API says. */
  error: { code: string; message: string; fix: string | null } | null;
  title: string | null;
  /** The video of an edit that was exported. */
  exported?: boolean;
  /** "Edit my video" ended where the recording's picture stops: the seconds of it that were edited, and the seconds it has. */
  cutShort?: { kept: number; of: number };
  /** "Edit my video" was asked for b-roll and the video made has none; it was not paid for. */
  noBroll?: boolean;
}

export interface JobSummary {
  jobId: string;
  kind: JobKind;
  status: JobStatus;
  title: string | null;
  /** Unix seconds. */
  createdAt: number | null;
  exported?: boolean;
}

export interface Credits {
  /** Everything the account has, `held` included. */
  balance: number;
  /** Set aside for jobs that are running. */
  held: number;
  /** What can be bought; empty while nothing is sold. */
  packs: Pack[];
  /** Credits of a refunded or disputed payment that were already used. */
  owed: number;
}

export interface Pack {
  id: string;
  credits: number;
  priceCents: number;
  currency: string;
}

export interface UploadPlan {
  uploadId: string;
  key: string;
  partSize: number;
  parts: { n: number; url: string }[];
}

export interface DonePart {
  n: number;
  etag: string;
}

export class CloudError extends Error {
  readonly fix: string | null;
  readonly subject = null;
  readonly detail: string | null;
  /** The API's id of this request (`x-request-id`), shown when the fault was ours. */
  readonly reference: string | null;
  constructor(
    /** The HTTP status, or 0 when the API could not be reached. */
    readonly status: number,
    readonly code: string,
    message: string,
    fix: string | null = null,
    readonly requestId: string | null = null,
    /** What else the API's answer said (a stale edit's `rev`, the faults of a change). */
    readonly extra: Readonly<Record<string, unknown>> = {},
  ) {
    super(message);
    this.name = "CloudError";
    this.fix = fix;
    this.detail = status ? `HTTP ${status}${requestId ? ` · request ${requestId}` : ""}` : null;
    this.reference = status >= 500 ? requestId : null;
  }
}

/** `degraded`: new videos may wait or be refused. `down`: much of the site does not work. */
export type ServiceStatus = "ok" | "degraded" | "down";

export interface CloudApi {
  /** How Clipkit is doing. "ok" too when there was no telling: the screens say so themselves when a request fails. */
  health(): Promise<ServiceStatus>;
  signup(input: { email: string; password: string; invite: string; turnstile: string }): Promise<void>;
  /** The link proves the address; the password, that whoever signed up is the one reading it. */
  verify(token: string, password: string): Promise<void>;
  /** `turnstile` is asked for after three failed tries. */
  signin(email: string, password: string, turnstile?: string): Promise<void>;
  signout(): Promise<void>;
  /** `turnstile` is sent with it (docs/security: the form is bot-checked). */
  forgot(email: string, turnstile: string): Promise<void>;
  reset(token: string, password: string): Promise<void>;
  /** Who is signed in; null when nobody is. */
  me(): Promise<Me | null>;
  /** The password again: a borrowed, signed-in browser must not be enough. */
  deleteAccount(password: string): Promise<void>;
  setEmailReady(on: boolean): Promise<void>;
  /** The link at the foot of that email: works signed out. */
  unsubscribe(token: string): Promise<void>;
  /** The account's data and the list of its files, as the API puts it together. */
  exportData(): Promise<Record<string, unknown>>;
  /** `take`: one of several files to be joined. `silentOk`: kept even with no sound, as more files may be joined to it. */
  createUpload(file: { name: string; size: number; type: string; take?: boolean; silentOk?: boolean }): Promise<UploadPlan>;
  /** The same upload with fresh part links, when the first ones have run out. */
  refreshUpload(uploadId: string): Promise<UploadPlan>;
  /** Asking again about a finished upload gives the same answer. */
  completeUpload(uploadId: string, parts: DonePart[]): Promise<{ key: string }>;
  abortUpload(uploadId: string): Promise<void>;
  estimate(request: JobRequest): Promise<Estimate>;
  createJob(request: JobRequest): Promise<{ jobId: string }>;
  jobs(): Promise<JobSummary[]>;
  /** `away`: nobody can learn from this asking that the job has ended (the tab is behind others and cannot say so), so the API still emails. */
  job(jobId: string, away?: boolean): Promise<Job>;
  cancelJob(jobId: string): Promise<void>;
  credits(): Promise<Credits>;
  /** The address of the payment page for a pack. */
  checkout(pack: string): Promise<{ url: string }>;
  facelessOptions(): Promise<FacelessOptions>;
  writeScript(input: { idea: string; language: FacelessLanguage; seconds: number }): Promise<{ jobId: string }>;
  script(jobId: string): Promise<Script>;
  /** `lines`: the script as the person approved it. */
  makeVideo(scriptJobId: string, lines: Pick<ScriptLine, "text" | "picture">[]): Promise<{ jobId: string }>;
}

type Body = Record<string, unknown>;
const isBody = (value: unknown): value is Body => typeof value === "object" && value !== null && !Array.isArray(value);
const text = (value: unknown): string | null => (typeof value === "string" && value ? value : null);
const num = (value: unknown): number | null => (typeof value === "number" && Number.isFinite(value) ? value : null);
const list = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);

/** A path on this site, https, or plain http on this machine (development). Read as a browser reads it, so `/\\host` is another host. */
export function webAddress(value: unknown): boolean {
  if (typeof value !== "string") return false;
  if (value.startsWith("/")) return new URL(value, "https://this.invalid").host === "this.invalid";
  if (!URL.canParse(value)) return false;
  const { protocol, hostname } = new URL(value);
  return protocol === "https:" || (protocol === "http:" && ["localhost", "127.0.0.1", "[::1]"].includes(hostname));
}

// The contract names the fields of a job but not the words for its states, so the obvious synonyms are read too.
const STATUS: Record<string, JobStatus> = { queued: "queued", pending: "queued", running: "running", done: "done", completed: "done", succeeded: "done", failed: "failed", canceled: "canceled", cancelled: "canceled" };
const status = (value: unknown): JobStatus => STATUS[String(value)] ?? "running";
const jobKind = (value: unknown): JobKind => (value === "edit_full" || value === "faceless" || value === "faceless_script" ? value : "clips");

const problemOf = (value: unknown) => (isBody(value) ? { code: text(value.code) ?? "job_failed", message: text(value.message) ?? "The job failed.", fix: text(value.fix) } : null);

function step(value: unknown): JobStep {
  const raw = isBody(value) ? value : {};
  const state = String(raw.state ?? raw.status ?? "waiting");
  return {
    name: text(raw.name) ?? text(raw.step) ?? text(raw.id) ?? "",
    state: state === "done" || state === "running" || state === "failed" ? state : "waiting",
  };
}

export function readJob(value: unknown): Job {
  const raw = isBody(value) ? value : {};
  const cut = isBody(raw.cutShort) ? raw.cutShort : {};
  const [kept, of] = [num(cut.kept), num(cut.of)];
  return {
    ...(kept !== null && of !== null && { cutShort: { kept, of } }),
    ...(raw.noBroll === true && { noBroll: true }),
    kind: jobKind(raw.kind),
    status: status(raw.status),
    editable: raw.editable === true,
    queuePosition: num(raw.queuePosition),
    etaSeconds: num(raw.etaSeconds),
    steps: list(raw.steps).map(step),
    clips: list(raw.clips)
      .filter(isBody)
      // A link is only followed when it is a web address or a path: never `javascript:` or the like.
      .filter((clip) => webAddress(clip.previewUrl) && webAddress(clip.downloadUrl))
      .map((clip) => ({ n: num(clip.n) ?? 0, title: text(clip.title) ?? "Clip", seconds: num(clip.seconds) ?? 0, previewUrl: String(clip.previewUrl), downloadUrl: String(clip.downloadUrl), thumbnailUrl: webAddress(clip.thumbnailUrl) ? String(clip.thumbnailUrl) : null, ...(text(clip.reason) && { reason: String(clip.reason) }) }))
      .sort((a, b) => a.n - b.n),
    error: problemOf(raw.error),
    title: text(raw.title),
    ...(raw.exported === true && { exported: true }),
  };
}

/** What to say when a refusal does not carry the contract's error shape (a proxy's page, say). */
function fallback(statusCode: number, requestId: string | null = null): CloudError {
  if (statusCode === 429) return new CloudError(429, "rate_limited", "Too many tries.", "Wait a few minutes, then try again.", requestId);
  if (statusCode >= 500) return new CloudError(statusCode, "server_error", "Clipkit had a problem on its side.", "Try again in a minute.", requestId);
  return new CloudError(statusCode, "request_failed", "That did not work.", "Reload the page and try again.", requestId);
}

export interface CloudApiConfig {
  /** Where the API is; empty when it is on the website's own address. */
  baseUrl?: string;
  fetch?: typeof fetch;
  /** A signed-in request was answered 401: the session has ended. */
  onSignedOut?: () => void;
  timeoutMs?: number;
}

/** One request to the API, answered with its JSON; every failure is a `CloudError`. */
export type ApiRequest = (method: string, path: string, body?: unknown, options?: { session?: boolean; /** Sent even when the page is closed on it. */ keepalive?: boolean }) => Promise<Record<string, unknown>>;

export function createRequest({ baseUrl = "", fetch: send, onSignedOut, timeoutMs = 30_000 }: CloudApiConfig = {}): ApiRequest {
  return async function request(method: string, path: string, body?: unknown, options: { session?: boolean; keepalive?: boolean } = {}): Promise<Body> {
    const session = options.session ?? true;
    let response: Response;
    try {
      response = await (send ?? fetch)(`${baseUrl}${path}`, {
        method,
        credentials: "include",
        headers: { Accept: "application/json", ...(body === undefined ? {} : { "Content-Type": "application/json" }) },
        body: body === undefined ? undefined : JSON.stringify(body),
        signal: AbortSignal.timeout(timeoutMs),
        ...(options.keepalive ? { keepalive: true } : {}),
      });
    } catch {
      throw new CloudError(0, "offline", "Cannot reach Clipkit.", "Check your internet connection, then try again.");
    }
    let parsed: unknown = null;
    try {
      parsed = JSON.parse(await response.text());
    } catch {
      /* no body, or not JSON */
    }
    if (response.ok) return (Array.isArray(parsed) ? { items: parsed } : isBody(parsed) ? parsed : {}) as Body;
    if (response.status === 401 && session) onSignedOut?.();
    const header = response.headers.get("x-request-id");
    const requestId = header && /^[\w-]{1,64}$/.test(header) ? header : null;
    if (isBody(parsed) && text(parsed.code) && text(parsed.message)) throw new CloudError(response.status, String(parsed.code), String(parsed.message), text(parsed.fix), requestId, parsed);
    throw fallback(response.status, requestId);
  };
}

export function createCloudApi(config: CloudApiConfig = {}): CloudApi {
  const { baseUrl = "", fetch: send, timeoutMs = 30_000 } = config;
  const request = createRequest(config);
  const id = encodeURIComponent;
  const nothing = async (promise: Promise<Body>): Promise<void> => void (await promise);
  const started = async (promise: Promise<Body>) => {
    const jobId = text((await promise).jobId);
    if (!jobId) throw fallback(502);
    return { jobId };
  };
  const open = { session: false };

  return {
    async health() {
      try {
        // Its own request: "down" is answered with 503, and the answer is what counts.
        const response = await (send ?? fetch)(`${baseUrl}/api/health`, { headers: { Accept: "application/json" }, signal: AbortSignal.timeout(timeoutMs) });
        const { status: found } = (await response.json()) as { status?: unknown };
        return found === "degraded" || found === "down" ? found : "ok";
      } catch {
        return "ok";
      }
    },
    signup: (input) => nothing(request("POST", "/api/auth/signup", input, open)),
    verify: (token, password) => nothing(request("POST", "/api/auth/verify", { token, password }, open)),
    signin: (email, password, turnstile) => nothing(request("POST", "/api/auth/signin", { email, password, ...(turnstile ? { turnstile } : {}) }, open)),
    signout: () => nothing(request("POST", "/api/auth/signout", undefined, open)),
    forgot: (email, turnstile) => nothing(request("POST", "/api/auth/forgot", { email, turnstile }, open)),
    reset: (token, password) => nothing(request("POST", "/api/auth/reset", { token, password }, open)),
    async me() {
      try {
        const body = await request("GET", "/api/me", undefined, open);
        const user = isBody(body.user) ? body.user : body;
        const email = text(user.email);
        // Anything else answering here (a static host's page for an unknown path) is not an account.
        if (!email) throw fallback(502);
        return { id: String(user.id ?? email), email, ...(user.editor === true ? { editor: true } : {}), ...(user.faceless === true ? { faceless: true } : {}), ...(user.motion === true ? { motion: true } : {}), ...(user.clean === true ? { clean: true } : {}), ...(user.broll === true ? { broll: true } : {}), ...(Array.isArray(user.posting) ? { posting: user.posting.map(String) } : {}), ...(typeof user.emailReady === "boolean" ? { emailReady: user.emailReady } : {}) };
      } catch (thrown) {
        if (thrown instanceof CloudError && thrown.status === 401) return null;
        throw thrown;
      }
    },
    deleteAccount: (password) => nothing(request("DELETE", "/api/me", { password })),
    setEmailReady: (on) => nothing(request("PATCH", "/api/me", { emailReady: on })),
    unsubscribe: (token) => nothing(request("POST", "/api/unsubscribe", { token }, open)),
    exportData: () => request("POST", "/api/me/export"),
    async createUpload(file) {
      return (await request("POST", "/api/uploads", file)) as unknown as UploadPlan;
    },
    async refreshUpload(uploadId) {
      return (await request("GET", `/api/uploads/${id(uploadId)}`)) as unknown as UploadPlan;
    },
    async completeUpload(uploadId, parts) {
      const body = await request("POST", `/api/uploads/${id(uploadId)}/complete`, { parts });
      return { key: String(body.key ?? "") };
    },
    abortUpload: (uploadId) => nothing(request("DELETE", `/api/uploads/${id(uploadId)}`)),
    async estimate(job) {
      const body = await request("POST", "/api/jobs/estimate", job);
      const seconds = num(body.seconds);
      return { credits: num(body.credits) ?? 0, etaSeconds: num(body.etaSeconds) ?? 0, ...(seconds != null && { seconds }) };
    },
    createJob: (job) => started(request("POST", "/api/jobs", job)),
    async jobs() {
      const body = await request("GET", "/api/jobs");
      return list(body.jobs ?? body.items)
        .filter(isBody)
        .map((job) => ({ jobId: String(job.jobId ?? job.id ?? ""), kind: jobKind(job.kind), status: status(job.status), title: text(job.title), createdAt: num(job.createdAt), ...(job.exported === true && { exported: true }) }))
        .filter((job) => job.jobId);
    },
    job: async (jobId, away) => readJob(await request("GET", `/api/jobs/${id(jobId)}${away ? "?away=1" : ""}`)),
    cancelJob: (jobId) => nothing(request("DELETE", `/api/jobs/${id(jobId)}`)),
    async credits() {
      const body = await request("GET", "/api/credits");
      const packs = list(body.packs)
        .filter(isBody)
        .map((pack) => ({ id: text(pack.id) ?? "", credits: num(pack.credits) ?? 0, priceCents: num(pack.priceCents) ?? 0, currency: text(pack.currency) ?? "" }))
        .filter((pack) => pack.id && pack.credits > 0 && pack.priceCents > 0 && /^[A-Z]{3}$/.test(pack.currency));
      return { balance: num(body.balance) ?? 0, held: num(body.held) ?? 0, packs, owed: num(body.owed) ?? 0 };
    },
    async facelessOptions() {
      const body = await request("GET", "/api/faceless");
      const lengths = list(body.lengths)
        .filter(isBody)
        .map((length) => ({ seconds: num(length.seconds) ?? 0, credits: num(length.credits) ?? 0, maxLines: num(length.maxLines) ?? 0, maxWords: num(length.maxWords) ?? 0, maxChars: num(length.maxChars) ?? 0 }))
        .filter((length) => length.seconds > 0 && length.maxLines > 0);
      return { scriptCredits: num(body.scriptCredits) ?? 0, lengths };
    },
    writeScript: (input) => started(request("POST", "/api/faceless/scripts", input)),
    async script(jobId) {
      const body = await request("GET", `/api/faceless/scripts/${id(jobId)}`);
      return {
        status: body.status === "ready" || body.status === "failed" ? body.status : "working",
        seconds: num(body.seconds) ?? 0,
        title: text(body.title),
        lines: list(body.lines)
          .filter(isBody)
          .map((line) => ({ text: text(line.text) ?? "", ...(text(line.say) ? { say: String(line.say) } : {}), ...(text(line.picture) ? { picture: String(line.picture) } : {}) })),
        error: problemOf(body.error),
      };
    },
    makeVideo: (scriptJobId, lines) => started(request("POST", "/api/faceless/videos", { scriptJobId, lines })),
    async checkout(pack) {
      const body = await request("POST", "/api/payments/checkout", { pack });
      // As with clip links: only a web address is followed.
      if (!webAddress(body.url)) throw fallback(502);
      return { url: String(body.url) };
    },
  };
}
