// Who is signed in. The API's cookie is HttpOnly, so the only way to know is to ask `GET /api/me`.

import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import type { Me } from "../bridge/cloudApi";
import type { Problem } from "../bridge/types";
import { toProblem } from "../lib/problem";
import { useServices } from "./services";

export type SessionState =
  | { kind: "loading" }
  | { kind: "error"; problem: Problem }
  /** `returnTo`: the session ran out under the person, so signing in again should bring them back to where they were. */
  | { kind: "out"; returnTo: boolean; notice: string | null }
  | { kind: "in"; user: Me };

export interface Session {
  state: SessionState;
  /** Asks the API again; answers who is signed in. */
  refresh(): Promise<Me | null>;
  /** The person left on purpose (signed out, or deleted the account). */
  end(notice?: string): void;
}

const Context = createContext<Session | null>(null);

export function SessionProvider({ children }: { children: ReactNode }) {
  const { api, onSignedOut } = useServices();
  const [state, setState] = useState<SessionState>({ kind: "loading" });

  const refresh = useCallback(async () => {
    try {
      const user = await api.me();
      setState(user ? { kind: "in", user } : { kind: "out", returnTo: true, notice: null });
      return user;
    } catch (thrown) {
      // Only the first look can fail the page; a later one that cannot be asked changes nothing.
      setState((now) => (now.kind === "loading" || now.kind === "error" ? { kind: "error", problem: toProblem(thrown) } : now));
      return null;
    }
  }, [api]);

  useEffect(() => void refresh(), [refresh]);
  useEffect(() => onSignedOut(() => setState((now) => (now.kind === "in" ? { kind: "out", returnTo: true, notice: "Your session has ended. Sign in again." } : now))), [onSignedOut]);

  const value = useMemo<Session>(() => ({ state, refresh, end: (notice) => setState({ kind: "out", returnTo: false, notice: notice ?? null }) }), [state, refresh]);
  return <Context.Provider value={value}>{children}</Context.Provider>;
}

export function useSession(): Session {
  const session = useContext(Context);
  if (!session) throw new Error("useSession needs a SessionProvider");
  return session;
}

/** The signed-in person, on pages only they can reach. */
export function useUser(): Me {
  const { state } = useSession();
  if (state.kind !== "in") throw new Error("useUser needs a signed-in session");
  return state.user;
}
