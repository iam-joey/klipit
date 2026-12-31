// Cloudflare Turnstile, the bot check on sign up, forgotten password, and sign in after three failures (docs/integrations/turnstile-widget.md). Without a site key the form says the check
// is off and sends the dummy token, which only a test secret accepts.

import { useEffect, useRef } from "react";

export const DUMMY_TOKEN = "XXXX.DUMMY.TOKEN.XXXX";
const SCRIPT = "https://challenges.cloudflare.com/turnstile/v0/api.js?render=explicit";

interface TurnstileApi {
  render(element: HTMLElement, options: Record<string, unknown>): string;
  remove(widget: string): void;
}
declare global {
  interface Window {
    turnstile?: TurnstileApi;
  }
}

let loading: Promise<TurnstileApi> | null = null;
function load(): Promise<TurnstileApi> {
  loading ??= new Promise((resolve, reject) => {
    if (window.turnstile) return resolve(window.turnstile);
    const script = document.createElement("script");
    script.src = SCRIPT;
    script.async = true;
    script.onload = () => (window.turnstile ? resolve(window.turnstile) : reject(new Error("no turnstile")));
    script.onerror = () => {
      loading = null;
      script.remove();
      reject(new Error("blocked"));
    };
    document.head.append(script);
  });
  return loading;
}

/** Gives a token through `onToken` ("" while there is none). A token works once: change `attempt` to get another. */
export function Turnstile({ siteKey, attempt, onToken, onBlocked }: { siteKey: string | null; attempt: number; onToken: (token: string) => void; onBlocked: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  const latest = useRef({ onToken, onBlocked });
  latest.current = { onToken, onBlocked };

  useEffect(() => {
    if (!siteKey) return latest.current.onToken(DUMMY_TOKEN);
    latest.current.onToken("");
    let widget: string | null = null;
    let gone = false;
    load().then(
      (api) => {
        if (gone || !box.current) return;
        widget = api.render(box.current, {
          sitekey: siteKey,
          callback: (token: string) => latest.current.onToken(token),
          "expired-callback": () => latest.current.onToken(""),
          "error-callback": () => latest.current.onBlocked(),
        });
      },
      () => !gone && latest.current.onBlocked(),
    );
    return () => {
      gone = true;
      if (widget) window.turnstile?.remove(widget);
    };
  }, [siteKey, attempt]);

  if (!siteKey) return <p className="muted small">The bot check is off in this build.</p>;
  return <div ref={box} />;
}
