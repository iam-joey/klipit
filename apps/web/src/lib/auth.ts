import { useSyncExternalStore } from "react";
import type { Problem } from "../bridge/types";
import { isCloud, setCloud } from "./cloud";
import { notifyUnauthorized } from "./token";

/**
 * Accounts for Clipkit Cloud (the gateway's `/auth/*` routes, see docs/cloud-foundation.md). The state is one small store the gate and the
 * account menu read. Anything about the gateway's exact answers is kept in this file, so a change on that side is a change here.
 */
export type AuthState =
  /** Not asked yet. */
  | { kind: "unknown" }
  /** A self-hosted `clipkit-server` (no `/auth`): the token gate decides, as before. */
  | { kind: "self-hosted" }
  | { kind: "signed-in"; email: string }
  /** `inviteRequired` is true when the gateway said so up front; otherwise the sign-up's own refusal says it. */
  | { kind: "signed-out"; inviteRequired: boolean };

let state: AuthState = { kind: "unknown" };
const listeners = new Set<() => void>();
const set = (next: AuthState) => {
  state = next;
  listeners.forEach((listener) => listener());
};

export const authState = (): AuthState => state;

/** Called when who is signed in changes (signed in, out, or the session ended). Returns what stops listening. */
export function onAuthChange(listener: () => void): () => void {
  let last = state.kind === "signed-in" ? state.email : null;
  const wrapped = () => {
    const now = state.kind === "signed-in" ? state.email : null;
    if (now !== last) {
      last = now;
      listener();
    }
  };
  return subscribe(wrapped);
}
const subscribe = (listener: () => void) => (listeners.add(listener), () => void listeners.delete(listener));
export const useAuth = (): AuthState => useSyncExternalStore(subscribe, authState);

/** For tests. */
export function resetAuth(): void {
  state = { kind: "unknown" };
  setCloud(false);
  listeners.forEach((listener) => listener());
}

async function json(response: Response): Promise<Record<string, unknown> | null> {
  try {
    const body: unknown = JSON.parse(await response.text());
    return body !== null && typeof body === "object" && !Array.isArray(body) ? (body as Record<string, unknown>) : null;
  } catch {
    return null;
  }
}

/**
 * Asks `GET /auth/me`. 200 with an email: Cloud, signed in. 401 with a JSON body: Cloud, show the sign-in page. Anything else (404, or a
 * self-hosted server's own page answering instead) is a self-hosted server, and the page works as it always did.
 */
export async function detectCloud(probe: typeof fetch = fetch): Promise<AuthState> {
  let next: AuthState = { kind: "self-hosted" };
  try {
    const response = await probe("/auth/me", { headers: { Accept: "application/json" }, credentials: "same-origin" });
    const body = response.status === 200 || response.status === 401 ? await json(response) : null;
    if (response.status === 200 && body && typeof body.email === "string") next = { kind: "signed-in", email: body.email };
    else if (response.status === 401 && body) next = { kind: "signed-out", inviteRequired: body.invite_required === true };
  } catch {
    /* no gateway to ask: treat it as a plain server and let the usual errors show */
  }
  setCloud(next.kind === "signed-in" || next.kind === "signed-out");
  set(next);
  return next;
}

/** Any `/api` answer of 401 lands here. In Cloud the session has ended: back to the sign-in page. On a self-hosted server it is the token screen. */
export function handleUnauthorized(): void {
  if (isCloud()) set({ kind: "signed-out", inviteRequired: false });
  else notifyUnauthorized();
}

/** What a refused request says, for whoever catches it (the page itself has already gone to the sign-in page or the token screen). */
export function unauthorizedProblem(): Problem {
  return isCloud()
    ? { code: "unauthorized", message: "Your session has ended.", fix: "Sign in again.", subject: null, detail: null }
    : { code: "unauthorized", message: "The server needs your Clipkit token.", fix: "Paste it and try again.", subject: null, detail: null };
}

/** What the person is told, in plain English. */
export class AuthError extends Error {
  constructor(
    message: string,
    /** The gateway wants an invite code (none was given, or the one given is wrong). */
    readonly needsInvite = false,
  ) {
    super(message);
  }
}

export const MIN_PASSWORD = 10;

/** Checks the form before anything is sent; null when it is fine. */
export function validate(mode: "signin" | "signup", email: string, password: string): string | null {
  if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email.trim())) return "Enter your email address, like name@example.com.";
  if (mode === "signup" && password.length < MIN_PASSWORD) return `Choose a password of at least ${MIN_PASSWORD} characters.`;
  if (!password) return "Enter your password.";
  return null;
}

const mentionsInvite = (code: string, message: string) => /invite/i.test(code) || /invite/i.test(message);

/** Turns a refused sign-in or sign-up into words for the person. The gateway's own message is used where it is a plain sentence. */
export function explain(mode: "signin" | "signup", status: number, body: Record<string, unknown> | null): AuthError {
  const code = typeof body?.code === "string" ? body.code : "";
  const said = typeof body?.message === "string" && body.message.trim() ? body.message.trim() : null;
  if (mentionsInvite(code, said ?? "")) return new AuthError(said ?? "Clipkit is invite-only for now. Enter your invite code.", true);
  if (status === 429) return new AuthError("Too many tries. Wait a few minutes, then try again.");
  if (status === 401) return new AuthError("That email and password do not match. Check them and try again.");
  if (status === 409) return new AuthError("There is already an account with that email. Sign in instead.");
  if (status === 403 && mode === "signup") return new AuthError(said ?? "New accounts are closed right now.");
  if ((status === 400 || status === 422) && said) return new AuthError(said);
  if (status >= 500) return new AuthError("Clipkit had a problem on its side. Try again in a minute.");
  return new AuthError(said ?? "That did not work. Check what you typed and try again.");
}

async function send(mode: "signin" | "signup", payload: Record<string, string>): Promise<void> {
  let response: Response;
  try {
    response = await fetch(mode === "signin" ? "/auth/login" : "/auth/signup", {
      method: "POST",
      headers: { "Content-Type": "application/json", Accept: "application/json" },
      credentials: "same-origin",
      body: JSON.stringify(payload),
    });
  } catch {
    throw new AuthError("Cannot reach Clipkit. Check your internet connection and try again.");
  }
  if (!response.ok) throw explain(mode, response.status, await json(response));
  const body = await json(response);
  // The answer may carry the account; when it does not, ask who is signed in.
  if (body && typeof body.email === "string") return set({ kind: "signed-in", email: body.email });
  const me = await detectCloud();
  if (me.kind !== "signed-in") throw new AuthError("Signed in, but Clipkit could not load your account. Reload the page.");
}

export const signIn = (email: string, password: string) => send("signin", { email: email.trim(), password });

export const signUp = (email: string, password: string, invite: string) => send("signup", { email: email.trim(), password, ...(invite.trim() ? { invite: invite.trim() } : {}) });

/** Ends the session. The page goes back to the sign-in page even when the request fails (the cookie is then useless anyway). */
export async function signOut(): Promise<void> {
  try {
    await fetch("/auth/logout", { method: "POST", credentials: "same-origin" });
  } catch {
    /* nothing more to do */
  }
  set({ kind: "signed-out", inviteRequired: false });
}
