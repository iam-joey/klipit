/** The tab the Facebook login ends in (the server's `/instagram/callback` page) says on this channel that the login is over. */
export const LOGIN_CHANNEL = "clipkit-instagram";

export interface LoginMessage {
  type: "instagram-login";
  ok: boolean;
}

/** Calls `listener` when the login page, in another tab, says it ended. Returns the way to stop listening. */
export function onInstagramLogin(listener: (message: LoginMessage) => void): () => void {
  const stops: Array<() => void> = [];
  if (typeof BroadcastChannel !== "undefined") {
    const channel = new BroadcastChannel(LOGIN_CHANNEL);
    channel.onmessage = (event) => event.data?.type === "instagram-login" && listener(event.data as LoginMessage);
    stops.push(() => channel.close());
  }
  if (typeof window !== "undefined") {
    const heard = (event: MessageEvent) => event.origin === window.location.origin && event.data?.type === "instagram-login" && listener(event.data as LoginMessage);
    window.addEventListener("message", heard);
    stops.push(() => window.removeEventListener("message", heard));
  }
  return () => stops.forEach((stop) => stop());
}
