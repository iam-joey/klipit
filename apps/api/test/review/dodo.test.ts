// Security review of the payments work (SECURITY-REVIEW-dodo.md). Each test states what must hold; it fails until its
// finding is fixed. Dodo is the fake of test/helpers.ts; no real key, product or payment exists.
import { env } from "cloudflare:workers";
import { beforeAll, describe, expect, it } from "vitest";
import type { Env } from "../../src/env";
import { maintain } from "../../src/maintenance";
import { account, call, dodo, fakeOutside, outside, read } from "../helpers";

beforeAll(fakeOutside);

const KEY = Buffer.from("made-up-webhook-key-made-up-webhook-key");
const ON: Partial<Env> = {
  PAYMENTS_ENABLED: "true",
  DODO_API_URL: "https://dodo.test",
  DODO_API_KEY: "made-up-dodo-key",
  DODO_WEBHOOK_SECRET: `whsec_${KEY.toString("base64")}`,
  DODO_PRODUCT_SMALL: "pdt_small",
  DODO_PRODUCT_MEDIUM: "pdt_medium",
  DODO_PRODUCT_LARGE: "pdt_large",
  ALERT_EMAIL: "founder@example.com",
};

async function send(id: string, paymentId: string): Promise<Response> {
  const at = Math.floor(Date.now() / 1000);
  const body = JSON.stringify({ type: "payment.succeeded", data: { payment_id: paymentId } });
  const hmac = await crypto.subtle.importKey("raw", KEY, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const signature = Buffer.from(await crypto.subtle.sign("HMAC", hmac, new TextEncoder().encode(`${id}.${at}.${body}`))).toString("base64");
  return call("POST", "/internal/payments/dodo", body, {
    headers: { origin: "", "webhook-id": id, "webhook-timestamp": String(at), "webhook-signature": `v1,${signature}` },
    env: ON,
  });
}

describe("payments review", () => {
  it("L1: word of a payment that gave no credits reaches the founder even when the first email fails", async () => {
    const who = await account();
    const bought = await read(await call("POST", "/api/payments/checkout", { pack: "small" }, { cookie: who.cookie, env: ON }));
    // Paid, but not our price: nothing is credited, and only this email says that somebody's money is waiting.
    dodo.payments.set("pay_review", {
      payment_id: "pay_review",
      status: "succeeded",
      checkout_session_id: bought.url.split("/").at(-1),
      product_cart: [{ product_id: "pdt_small", quantity: 1 }],
      currency: "USD",
      total_amount: 100,
      tax: 0,
      refunds: [],
      disputes: [],
    });
    outside.resendStatus = 500;
    const first = await send("evt_review", "pay_review");
    outside.resendStatus = 200;
    // Dodo sends again only what was not answered with a 2xx.
    if (first.status >= 300) await send("evt_review", "pay_review");
    await maintain({ ...env, ...ON });
    const told = outside.mails.filter((mail) => mail.to === "founder@example.com").map((mail) => mail.subject);
    expect(told).toContainEqual(expect.stringMatching(/no credits/i));
  });
});
