import { createExecutionContext, waitOnExecutionContext } from "cloudflare:test";
import { env } from "cloudflare:workers";
import { vi } from "vitest";
import type { Env } from "../src/env";
import worker from "../src/index";

export interface Mail {
  to: string;
  subject: string;
  text: string;
  html: string;
}

export interface Started {
  authorization: string | null;
  body: { jobId: string; userId: string; source: unknown; options: unknown; r2Prefix: string; callbackUrl: string };
}

/** What the fake `probe` says unless a test says otherwise: half an hour. */
export const VIDEO = { durationSeconds: 1800, title: "A long talk", width: 1920, height: 1080 };

/** Every outside service, faked. Nothing in the tests leaves the machine. */
export const outside = {
  mails: [] as Mail[],
  started: [] as Started[],
  modalStatus: 200,
  turnstileOk: true,
  /** Every call to `probe`, and what it answers. */
  probed: [] as { authorization: string | null; body: unknown }[],
  probeStatus: 200,
  probeAnswer: { ...VIDEO } as object,
  /** Every envelope sent to Sentry. */
  sentry: [] as { url: string; auth: string | null; body: string }[],
  sentryStatus: 200,
  /** Every look at the engine's address, and what it answers. */
  engineSeen: [] as { method: string; authorization: string | null }[],
  engineStatus: 405,
  resendStatus: 200,
  /** The stock video services and their file hosts; null: a test that reaches them fails. */
  stock: null as null | ((request: Request) => Response),
  /** The platforms clips are posted to (test/platforms.ts); null: a test that reaches them fails. */
  platforms: null as null | ((request: Request) => Promise<Response>),
  reset() {
    this.stock = null;
    this.platforms = null;
    this.mails.length = 0;
    this.started.length = 0;
    this.modalStatus = 200;
    this.turnstileOk = true;
    this.probed.length = 0;
    this.probeStatus = 200;
    this.probeAnswer = { ...VIDEO };
    this.sentry.length = 0;
    this.sentryStatus = 200;
    this.engineSeen.length = 0;
    this.engineStatus = 405;
    this.resendStatus = 200;
  },
};

/** A stand-in for Dodo Payments: what was asked of it, and the payments it knows. */
export const dodo = {
  checkouts: [] as { authorization: string | null; body: any }[],
  payments: new Map<string, Record<string, any>>(),
  status: 200,
  reset() {
    this.checkouts.length = 0;
    this.payments.clear();
    this.status = 200;
  },
};

export function fakeOutside(): void {
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const request = new Request(input, init);
    const url = new URL(request.url);
    if (url.host === "sentry.test") {
      outside.sentry.push({ url: request.url, auth: request.headers.get("x-sentry-auth"), body: new TextDecoder().decode(await request.arrayBuffer()) });
      return new Response("{}", { status: outside.sentryStatus });
    }
    if (outside.stock && ["pixabay.com", "api.pexels.com", "cdn.pixabay.com", "videos.pexels.com"].includes(url.host)) return outside.stock(request);
    if (outside.platforms && /(^|\.)(googleapis\.com|tiktokapis\.com|facebook\.com)$/.test(url.host)) return outside.platforms(request);
    if (url.host === "turnstile.test") return Response.json({ success: outside.turnstileOk });
    if (url.host === "resend.test" && outside.resendStatus !== 200) return new Response("{}", { status: outside.resendStatus });
    if (url.host === "resend.test") {
      const mail = (await request.json()) as { to: string[] } & Omit<Mail, "to">;
      outside.mails.push({ to: mail.to[0]!, subject: mail.subject, text: mail.text, html: mail.html });
      return Response.json({ id: "mail" });
    }
    if (url.host === "modal.test" && request.method === "GET") {
      outside.engineSeen.push({ method: request.method, authorization: request.headers.get("authorization") });
      return new Response(null, { status: outside.engineStatus });
    }
    if (url.host === "modal.test" && url.pathname === "/probe") {
      outside.probed.push({ authorization: request.headers.get("authorization"), body: await request.json() });
      return Response.json(outside.probeAnswer, { status: outside.probeStatus });
    }
    if (url.host === "modal.test") {
      outside.started.push({ authorization: request.headers.get("authorization"), body: await request.json() });
      return new Response("{}", { status: outside.modalStatus });
    }
    if (url.host === "dodo.test") {
      if (dodo.status !== 200) return new Response("{}", { status: dodo.status });
      if (request.method === "POST" && url.pathname === "/checkouts") {
        dodo.checkouts.push({ authorization: request.headers.get("authorization"), body: await request.json() });
        const id = `cks_${crypto.randomUUID()}`;
        return Response.json({ session_id: id, checkout_url: `https://checkout.dodo.test/${id}` });
      }
      const payment = dodo.payments.get(url.pathname.replace("/payments/", ""));
      return payment ? Response.json(payment) : new Response("{}", { status: 404 });
    }
    throw new Error(`a test tried to reach ${url.host}`);
  });
}

export interface Options {
  cookie?: string;
  ip?: string;
  headers?: Record<string, string>;
  env?: Partial<Env>;
}

/** One request through the Worker, with everything it put in `waitUntil` finished. */
export async function call(method: string, path: string, body?: unknown, options: Options = {}): Promise<Response> {
  const headers: Record<string, string> = { "cf-connecting-ip": options.ip ?? "203.0.113.1", origin: "https://app.test", ...options.headers };
  if (options.cookie) headers.cookie = options.cookie;
  if (body !== undefined) headers["content-type"] = "application/json";
  const request = new Request(`https://api.test${path}`, {
    method,
    headers,
    body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body),
  });
  const ctx = createExecutionContext();
  const response = await worker.fetch(request, { ...env, ...options.env }, ctx);
  await waitOnExecutionContext(ctx);
  return response;
}

export const read = async <T = Record<string, any>>(response: Response): Promise<T> => (await response.json()) as T;

/** The token in the newest email of this kind to this address. */
export function mailToken(to: string, kind: "verify" | "reset"): string {
  const mail = outside.mails.filter((mail) => mail.to === to && mail.text.includes(`/${kind}#token=`)).at(-1);
  if (!mail) throw new Error(`no ${kind} email to ${to}`);
  return /token=([0-9a-f]+)/.exec(mail.text)![1]!;
}

export const cookieOf = (response: Response): string => response.headers.get("set-cookie")!.split(";")[0]!;

let count = 0;
export const PASSWORD = "correct horse battery";

export async function invite(code: string, maxUses = 1): Promise<void> {
  await env.DB.prepare("INSERT OR REPLACE INTO invites (code, max_uses) VALUES (?1, ?2)").bind(code, maxUses).run();
}

export interface Account {
  id: string;
  email: string;
  cookie: string;
  ip: string;
}

/** A signed-up, confirmed and signed-in account with its own address. */
export async function account(): Promise<Account> {
  const n = ++count;
  const email = `person${n}-${crypto.randomUUID().slice(0, 8)}@example.com`;
  const ip = `203.0.${Math.floor(n / 250)}.${n % 250}`;
  await invite(`code-${email}`);
  const made = await call("POST", "/api/auth/signup", { email, password: PASSWORD, invite: `code-${email}`, turnstile: "token" }, { ip });
  if (made.status !== 200) throw new Error(`signup: ${made.status} ${await made.text()}`);
  await call("POST", "/api/auth/verify", { token: mailToken(email, "verify"), password: PASSWORD }, { ip });
  const signedIn = await call("POST", "/api/auth/signin", { email, password: PASSWORD }, { ip });
  const { id } = await read(signedIn);
  return { id, email, cookie: cookieOf(signedIn), ip };
}

export async function grant(userId: string, credits: number): Promise<void> {
  await env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, ?2, 'grant', ?3, unixepoch())")
    .bind(userId, credits, `grant:${crypto.randomUUID()}`)
    .run();
}
