// Buying credits against a fake Dodo (test/helpers.ts). Every message is signed here as Dodo signs them (Standard
// Webhooks); no real key, product or payment exists.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import type { Env } from "../src/env";
import { maintain } from "../src/maintenance";
import { watch } from "../src/watch";
import { account, call, dodo, fakeOutside, grant, outside, read, type Account, type Options } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  dodo.reset();
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM alerts"].map((sql) => env.DB.prepare(sql)));
});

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
/** The credits every account here starts with (the welcome ones). */
const WELCOME = 100;

const as = (who: Account, more: Partial<Env> = {}): Options => ({ cookie: who.cookie, env: { ...ON, ...more } });
const buy = (who: Account, pack: unknown = "small", more: Partial<Env> = {}) => call("POST", "/api/payments/checkout", { pack }, as(who, more));
const credits = async (who: Account) => read(await call("GET", "/api/credits", undefined, as(who)));
const balance = async (who: Account) => (await credits(who)).balance as number;
const rows = async (sql: string, ...values: unknown[]) => (await env.DB.prepare(sql).bind(...values).all<Record<string, any>>()).results;

let serial = 0;
/** Buys a pack and pays for it at the fake Dodo; no message has arrived yet. `change` alters what Dodo says of it. */
async function paid(who: Account, change: Record<string, unknown> = {}, pack = "small"): Promise<string> {
  const response = await buy(who, pack);
  expect(response.status).toBe(200);
  const session = (await read(response)).url.split("/").at(-1) as string;
  const cents = { small: 500, medium: 1000, large: 2500 }[pack]!;
  const id = `pay_${++serial}`;
  dodo.payments.set(id, {
    payment_id: id,
    status: "succeeded",
    checkout_session_id: session,
    product_cart: [{ product_id: `pdt_${pack}`, quantity: 1 }],
    currency: "USD",
    total_amount: cents + 90,
    tax: 90,
    refunds: [],
    disputes: [],
    ...change,
  });
  return id;
}

interface Sent {
  id?: string;
  at?: number;
  key?: Buffer;
  signature?: string;
  /** Sent instead of what was signed. */
  body?: string;
  env?: Partial<Env>;
}

async function send(type: string, paymentId: string, how: Sent = {}): Promise<Response> {
  const id = how.id ?? `evt_${++serial}`;
  const at = how.at ?? Math.floor(Date.now() / 1000);
  const body = JSON.stringify({ type, business_id: "biz", timestamp: new Date().toISOString(), data: { payment_id: paymentId } });
  const hmac = await crypto.subtle.importKey("raw", how.key ?? KEY, { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const signature = Buffer.from(await crypto.subtle.sign("HMAC", hmac, new TextEncoder().encode(`${id}.${at}.${body}`))).toString("base64");
  return call("POST", "/internal/payments/dodo", how.body ?? body, {
    // Dodo sends neither a cookie nor an origin.
    headers: { origin: "", "webhook-id": id, "webhook-timestamp": String(at), "webhook-signature": how.signature ?? `v1,AAAA v1,${signature}` },
    env: how.env ?? ON,
  });
}

const refund = (id: string, amount: number | undefined, status = "succeeded") => {
  const payment = dodo.payments.get(id)!;
  payment.refunds.push({ refund_id: `ref_${++serial}`, status, amount, is_partial: amount !== undefined && amount < payment.total_amount });
};
const dispute = (id: string, status: string, disputeId = `dp_${id}`) => {
  dodo.payments.get(id)!.disputes = [{ dispute_id: disputeId, dispute_status: status }];
};
/** Spends credits as a delivered clip does. */
const spend = (who: Account, amount: number) =>
  env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, ?2, 'charge', ?3, unixepoch())")
    .bind(who.id, -amount, `spent:${++serial}`)
    .run();

describe("while payments are off", () => {
  it("offers nothing and takes nothing", async () => {
    const who = await account();
    for (const off of [{ PAYMENTS_ENABLED: "false" }, { PAYMENTS_ENABLED: undefined }, { DODO_PRODUCT_LARGE: undefined }, { DODO_WEBHOOK_SECRET: "whsec_c2hvcnQ=" }]) {
      expect((await buy(who, "small", off)).status).toBe(404);
      expect((await read(await call("GET", "/api/credits", undefined, as(who, off)))).packs).toEqual([]);
    }
    expect((await call("POST", "/api/payments/checkout", { pack: "small" }, { cookie: who.cookie })).status).toBe(404);
    expect((await send("payment.succeeded", "pay_x", { env: {} })).status).toBe(404);
    expect(dodo.checkouts).toEqual([]);
  });

  it("still handles what was sold before selling was switched off", async () => {
    const who = await account();
    const id = await paid(who);
    const off = { ...ON, PAYMENTS_ENABLED: "false" };
    expect((await send("payment.succeeded", id, { env: off })).status).toBe(200);
    refund(id, 590);
    expect((await send("refund.succeeded", id, { env: off })).status).toBe(200);
    expect(await balance(who)).toBe(WELCOME);
  });
});

describe("checkout", () => {
  it("asks Dodo for our product at our price, whatever the browser says", async () => {
    const who = await account();
    const response = await call("POST", "/api/payments/checkout", { pack: "medium", priceCents: 1, credits: 999999, product_id: "pdt_mine" }, as(who));
    expect(response.status).toBe(200);
    expect((await read(response)).url).toMatch(/^https:\/\/checkout\.dodo\.test\//);
    expect(dodo.checkouts).toHaveLength(1);
    expect(dodo.checkouts[0]!.authorization).toBe("Bearer made-up-dodo-key");
    expect(dodo.checkouts[0]!.body).toMatchObject({
      product_cart: [{ product_id: "pdt_medium", quantity: 1 }],
      customer: { email: who.email },
      return_url: "https://app.test/account?checkout=returned",
      billing_currency: "USD",
      feature_flags: { allow_discount_code: false, allow_currency_selection: false },
    });
    expect(await rows("SELECT credits, price_cents, currency FROM checkouts WHERE user_id = ?1", who.id)).toEqual([{ credits: 1000, price_cents: 1000, currency: "USD" }]);
    expect((await credits(who)).packs.map((pack: { id: string }) => pack.id)).toEqual(["small", "medium", "large"]);
    // Opening a checkout gives nothing.
    expect(await balance(who)).toBe(WELCOME);
  });

  it("needs a signed-in person, a known pack and our own page, and is limited", async () => {
    const who = await account();
    expect((await call("POST", "/api/payments/checkout", { pack: "small" }, { env: ON })).status).toBe(401);
    expect((await buy(who, "huge")).status).toBe(400);
    expect((await call("POST", "/api/payments/checkout", { pack: "small" }, { ...as(who), headers: { origin: "https://evil.test" } })).status).toBe(403);
    dodo.status = 500;
    expect((await buy(who)).status).toBe(503);
    dodo.status = 200;
    for (let i = 0; i < 9; i++) expect((await buy(who)).status).toBe(200);
    expect((await buy(who)).status).toBe(429);
  });
});

describe("the webhook", () => {
  it("adds the credits of a confirmed payment once, however often it is told", async () => {
    const who = await account();
    const id = await paid(who);
    expect((await send("payment.succeeded", id, { id: "evt_same" })).status).toBe(200);
    expect(await balance(who)).toBe(WELCOME + 500);
    expect(await read(await send("payment.succeeded", id, { id: "evt_same" }))).toMatchObject({ duplicate: true });
    await send("payment.succeeded", id);
    await Promise.all([send("payment.succeeded", id), send("payment.succeeded", id)]);
    expect(await balance(who)).toBe(WELCOME + 500);
    expect(await rows("SELECT delta, kind, key FROM credit_ledger WHERE user_id = ?1 AND kind = 'grant'", who.id)).toEqual([{ delta: 500, kind: "grant", key: `pay:${id}:0` }]);
    expect(outside.mails.filter((mail) => mail.to === "founder@example.com")).toEqual([]);
  });

  it("takes only a signature of ours, made now", async () => {
    const who = await account();
    const id = await paid(who);
    const now = Math.floor(Date.now() / 1000);
    for (const forged of [
      { key: Buffer.from("another-made-up-key-another-made-up-key") },
      { signature: "v1,AAAA" },
      { signature: "" },
      { at: now - 6 * 60 },
      { at: now + 6 * 60 },
      { body: JSON.stringify({ type: "payment.succeeded", data: { payment_id: id, total_amount: 1 } }) },
      { id: "not an id!" },
    ]) {
      expect((await send("payment.succeeded", id, forged)).status, JSON.stringify(forged)).toBe(401);
    }
    expect(await balance(who)).toBe(WELCOME);
    expect((await send("payment.succeeded", id, { at: now - 4 * 60 })).status).toBe(200);
    expect(await balance(who)).toBe(WELCOME + 500);
  });

  it("believes Dodo's record of the payment, not the message", async () => {
    const who = await account();
    for (const status of ["processing", "failed", "cancelled", "requires_payment_method"]) {
      expect((await send("payment.succeeded", await paid(who, { status }))).status).toBe(200);
    }
    expect((await send("payment.succeeded", "pay_nobody_made")).status).toBe(503);
    expect(await balance(who)).toBe(WELCOME);
  });

  it("gives nothing for another amount, currency, product, quantity or checkout, and says so", async () => {
    const who = await account();
    for (const wrong of [
      { total_amount: 100, tax: 0 },
      { total_amount: 500, tax: 90, currency: "INR" },
      { product_cart: [{ product_id: "pdt_large", quantity: 1 }] },
      { product_cart: [{ product_id: "pdt_small", quantity: 3 }] },
      { product_cart: [{ product_id: "pdt_small", quantity: 1 }, { product_id: "pdt_large", quantity: 1 }] },
      { product_cart: null },
      { checkout_session_id: "cks_somebody_elses", metadata: { userId: who.id } },
      { checkout_session_id: null },
    ]) {
      const id = await paid(who, wrong);
      expect((await send("payment.succeeded", id)).status, JSON.stringify(wrong)).toBe(200);
      expect(await balance(who), JSON.stringify(wrong)).toBe(WELCOME);
    }
    expect(await rows("SELECT * FROM payments WHERE user_id = ?1", who.id)).toEqual([]);
    expect(outside.mails.filter((mail) => mail.to === "founder@example.com")).toHaveLength(8);
    // A price with the tax inside it is the same price.
    await send("payment.succeeded", await paid(who, { total_amount: 500, tax: 90 }));
    expect(await balance(who)).toBe(WELCOME + 500);
  });

  it("is asked again when Dodo cannot be read, and then works", async () => {
    const who = await account();
    const id = await paid(who);
    dodo.status = 500;
    expect((await send("payment.succeeded", id, { id: "evt_retry" })).status).toBe(503);
    dodo.status = 200;
    expect((await send("payment.succeeded", id, { id: "evt_retry" })).status).toBe(200);
    expect(await balance(who)).toBe(WELCOME + 500);
  });
});

describe("refunds and disputes", () => {
  it("takes back the refunded share, once", async () => {
    const who = await account();
    const id = await paid(who);
    await send("payment.succeeded", id);
    refund(id, 100, "pending");
    await send("refund.succeeded", id);
    expect(await balance(who)).toBe(WELCOME + 500);
    refund(id, 118); // a fifth of 590
    await send("refund.succeeded", id);
    await send("refund.succeeded", id);
    expect(await balance(who)).toBe(WELCOME + 400);
    refund(id, 472);
    await send("refund.succeeded", id);
    expect(await balance(who)).toBe(WELCOME);
    // Each further refund is told of once.
    expect(outside.mails.filter((mail) => mail.to === "founder@example.com")).toHaveLength(2);
  });

  it("gives nothing when the refund is heard of before the payment, and nothing back after", async () => {
    const who = await account();
    const id = await paid(who);
    refund(id, 590);
    await send("refund.succeeded", id);
    expect(await balance(who)).toBe(WELCOME);
    await send("payment.succeeded", id);
    expect(await balance(who)).toBe(WELCOME);
    // Old news without the refund cannot bring the credits back.
    dodo.payments.get(id)!.refunds = [];
    await send("payment.succeeded", id);
    expect(await balance(who)).toBe(WELCOME);
  });

  it("holds the credits while disputed, gives them back when won, and keeps them when lost", async () => {
    const who = await account();
    const won = await paid(who);
    await send("payment.succeeded", won);
    dispute(won, "dispute_opened");
    await send("dispute.opened", won);
    expect(await balance(who)).toBe(WELCOME);
    dispute(won, "dispute_won");
    await send("dispute.won", won);
    expect(await balance(who)).toBe(WELCOME + 500);
    // A late "opened" changes nothing.
    dispute(won, "dispute_opened");
    await send("dispute.opened", won);
    expect(await balance(who)).toBe(WELCOME + 500);

    const lost = await paid(who, {}, "medium");
    await send("payment.succeeded", lost);
    dispute(lost, "dispute_lost");
    await send("dispute.lost", lost);
    expect(await balance(who)).toBe(WELCOME + 500);
    dispute(lost, "dispute_opened");
    await send("dispute.opened", lost);
    expect(await balance(who)).toBe(WELCOME + 500);
  });

  it("after the credits were spent, never goes below zero, stops new videos, and is paid from what comes free", async () => {
    const who = await account();
    const id = await paid(who);
    await send("payment.succeeded", id);
    await spend(who, 560);
    refund(id, 590);
    expect((await send("refund.succeeded", id)).status).toBe(200);
    expect(await credits(who)).toMatchObject({ balance: 0, owed: 460 });
    expect(outside.mails.at(-1)!.text).toContain("460 already spent");

    const job = () => call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, as(who));
    const refused = await job();
    expect(refused.status).toBe(402);
    expect(await read(refused)).toMatchObject({ code: "payment_reversed", owed: 460 });

    // A gift, or a job giving back its hold: the next free credits pay first.
    await grant(who.id, 200);
    await maintain({ ...env, ...ON });
    expect(await credits(who)).toMatchObject({ balance: 0, owed: 260 });
    // Buying again pays the rest first.
    const next = await paid(who);
    await send("payment.succeeded", next);
    await maintain({ ...env, ...ON });
    expect(await credits(who)).toMatchObject({ balance: 240, owed: 0 });
    expect((await job()).status).toBe(200);
  });

  it("lifts the account's cost cap while paid for, and drops it when taken back", async () => {
    const who = await account();
    const lifted = async () =>
      (await rows(`SELECT COALESCE(SUM(delta), 0) AS n FROM credit_ledger WHERE user_id = ?1 AND kind = 'grant' AND json_extract(detail_json, '$.refund') IS NULL`, who.id))[0]!.n > 0;
    const id = await paid(who);
    expect(await lifted()).toBe(false);
    await send("payment.succeeded", id);
    expect(await lifted()).toBe(true);
    refund(id, undefined);
    await send("refund.succeeded", id);
    expect(await lifted()).toBe(false);
  });
});

describe("the account's records", () => {
  it("are in the export, stay as books when the account is deleted, and a payment after that gives nothing", async () => {
    const who = await account();
    const id = await paid(who);
    await send("payment.succeeded", id);
    const late = await paid(who);
    const data = await read(await call("POST", "/api/me/export", undefined, as(who)));
    expect(data.payments).toMatchObject([{ id, credits: 500, paidCents: 590, refundedCents: 0, currency: "USD" }]);
    expect(data.checkouts).toHaveLength(2);

    expect((await call("DELETE", "/api/me", { password: "correct horse battery" }, as(who))).status).toBe(200);
    expect(await rows("SELECT id FROM payments WHERE user_id = ?1", who.id)).toEqual([{ id }]);
    expect((await send("payment.succeeded", late)).status).toBe(200);
    expect(await rows("SELECT id FROM payments WHERE user_id = ?1", who.id)).toEqual([{ id }]);
    expect(outside.mails.at(-1)!.subject).toMatch(/deleted account paid/i);
  });
});

// The whole-system review, round 2: M2 (a broken webhook is told of) and L4 (nothing waiting starts on money taken back).
describe("the founder is told when payment messages go wrong", () => {
  const owner: Env = { ...env, ...ON };
  const subjects = () => outside.mails.filter((mail) => mail.to === "founder@example.com").map((mail) => mail.subject);
  beforeEach(async () => {
    await env.DB.batch(["DELETE FROM payment_events", "DELETE FROM checkouts", "DELETE FROM checks"].map((sql) => env.DB.prepare(sql)));
  });

  it("when signatures are refused over and over", async () => {
    for (let n = 0; n < 3; n++) expect((await send("payment.succeeded", "pay_x", { signature: "v1,wrong" })).status).toBe(401);
    await watch(owner);
    expect(subjects().some((subject) => subject.includes("signatures are being refused"))).toBe(true);
  });

  it("when a signed message cannot be handled", async () => {
    dodo.status = 500;
    expect((await send("payment.succeeded", "pay_x")).status).toBeGreaterThanOrEqual(500);
    await watch(owner);
    expect(subjects().some((subject) => subject.includes("could not be handled"))).toBe(true);
  });

  it("when checkouts are opened and no message comes at all", async () => {
    const who = await account();
    for (let n = 0; n < 3; n++) await paid(who);
    await env.DB.prepare("UPDATE checkouts SET created_at = created_at - 7200").run();
    await watch(owner);
    expect(subjects().some((subject) => subject.includes("no payment webhook"))).toBe(true);
  });
});

describe("money taken back", () => {
  it("cancels what waits in line", async () => {
    const who = await account();
    const id = await paid(who);
    await send("payment.succeeded", id);
    await spend(who, WELCOME + 400);
    const made = await call("POST", "/api/jobs", { source: { type: "youtube", url: "https://youtu.be/dQw4w9WgXcQ" }, options: { maxClips: 3 } }, as(who, { MAX_RUNNING_PER_USER: "0" }));
    expect(made.status).toBe(200);
    const job = (await read(made)).jobId as string;
    expect((await rows("SELECT status FROM jobs WHERE id = ?1", job))[0]!.status).toBe("queued");
    refund(id, 590);
    await send("refund.succeeded", id);
    expect((await rows("SELECT status FROM jobs WHERE id = ?1", job))[0]!.status).toBe("cancelled");
  });
});
