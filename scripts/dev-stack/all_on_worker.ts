// The API for `dev-stack.mjs --all-on`: the real Worker, with every service it would pay, sell through or post to
// answered here. Nothing but this computer is ever fetched: any other address throws. Local only.
import api from "../../apps/api/src/index";
import type { Env } from "../../apps/api/src/env";
import { makePlatforms } from "../../apps/api/test/platforms";

const real = globalThis.fetch.bind(globalThis);
const platforms = makePlatforms();
const LOCAL = new Set(["127.0.0.1", "localhost"]);
const local = (address: string) => URL.canParse(address) && LOCAL.has(new URL(address).hostname);
const POSTING = /(^|\.)(googleapis\.com|tiktokapis\.com|facebook\.com)$/;

/** The pages a browser would be sent to, and the stand-in page it gets instead (same query). */
const PAGES: [string, string][] = [
  ["https://accounts.google.com/o/oauth2/v2/auth?", "/api/__fake/consent?"],
  ["https://www.tiktok.com/v2/auth/authorize/?", "/api/__fake/consent?"],
  ["https://www.facebook.com/v27.0/dialog/oauth?", "/api/__fake/consent?"],
];

interface Checkout {
  product: string;
  back: string;
}
/** Kept in the isolate: a restart forgets unpaid checkouts, which is no loss here. */
const checkouts = new Map<string, Checkout>();
const PRICES: Record<string, number> = { local_small: 500, local_medium: 1000, local_large: 2500 };
/** The publish address of the site, for the stock video the fake "service" offers. */
let appUrl = "";

function payment(id: string): object {
  const session = id.replace(/^pay_/, "");
  const product = checkouts.get(session)?.product ?? "";
  return {
    payment_id: id,
    status: "succeeded",
    checkout_session_id: session,
    product_cart: [{ product_id: product, quantity: 1 }],
    currency: "USD",
    total_amount: PRICES[product] ?? 0,
    tax: 0,
    refunds: [],
    disputes: [],
  };
}

async function fake(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
  const url = new URL(input instanceof Request ? input.url : String(input));
  if (LOCAL.has(url.hostname)) return real(input, init);
  if (url.hostname === "test.dodopayments.com") {
    const request = new Request(input, init);
    if (url.pathname === "/checkouts") {
      const asked = (await request.json()) as { product_cart: { product_id: string }[]; return_url: string };
      const session = `cks_${crypto.randomUUID().replaceAll("-", "")}`;
      checkouts.set(session, { product: asked.product_cart[0]!.product_id, back: asked.return_url });
      return Response.json({ session_id: session, checkout_url: `https://test.dodopayments.com/pay/${session}` });
    }
    if (url.pathname.startsWith("/payments/")) return Response.json(payment(url.pathname.slice("/payments/".length)));
  }
  if (url.hostname === "api.pexels.com") {
    return Response.json({
      videos: [
        {
          id: 1,
          url: "https://www.pexels.com/video/a-quiet-blue-sky-1/",
          duration: 6,
          user: { name: "A stand-in" },
          video_files: [{ file_type: "video/mp4", link: "https://videos.pexels.com/video-files/1/1.mp4", width: 720, height: 1280, size: 100_000 }],
        },
      ],
    });
  }
  if (url.hostname === "videos.pexels.com") return real(`${appUrl}/__broll.mp4`);
  if (POSTING.test(url.hostname)) return platforms.handle(new Request(input, init));
  throw new Error(`the local stack fetches nothing outside this computer: ${url.hostname}`);
}
globalThis.fetch = fake as typeof fetch;

const redirect = (to: string) => new Response(null, { status: 302, headers: { location: to } });

/** "The person pays": the signed webhook Dodo would send, then back to the site. */
async function pay(session: string, env: Env, ctx: ExecutionContext): Promise<Response> {
  const checkout = checkouts.get(session);
  if (!checkout) return new Response("no such checkout", { status: 404 });
  const id = `msg_${crypto.randomUUID().replaceAll("-", "")}`;
  const at = String(Math.floor(Date.now() / 1000));
  const body = JSON.stringify({ type: "payment.succeeded", data: { payment_id: `pay_${session}` } });
  const key = Uint8Array.from(atob(env.DODO_WEBHOOK_SECRET!.slice("whsec_".length)), (c) => c.charCodeAt(0));
  const hmac = await crypto.subtle.importKey("raw", key, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const signature = btoa(String.fromCharCode(...new Uint8Array(await crypto.subtle.sign("HMAC", hmac, new TextEncoder().encode(`${id}.${at}.${body}`)))));
  const sent = new Request(`${env.API_URL}/internal/payments/dodo`, {
    method: "POST",
    headers: { "content-type": "application/json", "webhook-id": id, "webhook-timestamp": at, "webhook-signature": `v1,${signature}` },
    body,
  });
  const answer = await api.fetch(sent as never, env, ctx);
  if (!answer.ok) return new Response(`the webhook was refused: ${answer.status}`, { status: 502 });
  return redirect(checkout.back);
}

export default {
  async fetch(request: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
    // It gives credits away to whoever asks: deployed anywhere, it serves nothing.
    if (!local(env.APP_URL) || !local(env.API_URL)) return new Response("this API serves only this computer", { status: 503 });
    appUrl = env.APP_URL;
    const url = new URL(request.url);
    // The login of a platform: allowed at once.
    if (url.pathname === "/api/__fake/consent") {
      // The way back is the API's own address, which here is another origin than the site: the session cookie is the
      // site's, so the site's address is taken (it passes /api on). A deployed Clipkit has one domain for both.
      const back = new URL(url.searchParams.get("redirect_uri")!);
      back.host = new URL(env.APP_URL).host;
      back.searchParams.set("code", "local-code");
      back.searchParams.set("state", url.searchParams.get("state")!);
      return redirect(back.href);
    }
    if (url.pathname === "/api/__fake/pay") return pay(url.searchParams.get("session") ?? "", env, ctx);

    const answer = await api.fetch(request as never, env, ctx);
    if (request.method !== "POST" || !/\/(connect|checkout)$/.test(url.pathname) || !answer.ok) return answer;
    let text = await answer.text();
    for (const [theirs, ours] of PAGES) text = text.replace(theirs, `${env.APP_URL}${ours}`);
    text = text.replace("https://test.dodopayments.com/pay/", `${env.APP_URL}/api/__fake/pay?session=`);
    return new Response(text, answer);
  },
  queue: api.queue,
  scheduled: (controller: ScheduledController, env: Env, ctx: ExecutionContext) => {
    appUrl = env.APP_URL;
    return api.scheduled(controller as never, env, ctx as never);
  },
};
