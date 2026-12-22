/** The web app's access token: the server asks for it when the page was not opened with `/?token=…` (which sets a cookie). */
const KEY = "clipkit-token";

export function getToken(): string | null {
  try {
    return sessionStorage.getItem(KEY);
  } catch {
    return null;
  }
}

export function setToken(token: string): void {
  try {
    sessionStorage.setItem(KEY, token);
  } catch {
    /* A browser that keeps nothing still gets the cookie. */
  }
}

/** The header every request to the server carries when a token is kept. */
export function authHeaders(): Record<string, string> {
  const token = getToken();
  return token ? { Authorization: `Bearer ${token}` } : {};
}

const listeners = new Set<() => void>();
let denied = false;

/** A request came back 401: the page shows the token screen. */
export function notifyUnauthorized(): void {
  denied = true;
  listeners.forEach((listener) => listener());
}

export function isDenied(): boolean {
  return denied;
}

export function subscribeDenied(listener: () => void): () => void {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}

/** For tests. */
export function resetToken(): void {
  denied = false;
  try {
    sessionStorage.removeItem(KEY);
  } catch {
    /* nothing kept */
  }
}
