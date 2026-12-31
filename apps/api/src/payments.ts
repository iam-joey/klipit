// Buying credit packs through Dodo Payments, the merchant of record (docs/integrations/dodo.md).
//
// - What is sold and for how much is `PACKS` below. Nothing a browser or a webhook says about amounts is believed.
// - A webhook only says "look at payment X": it is read back from Dodo, matched to a checkout this API opened, and checked.
// - What a payment is worth to the account now (its credits, less the refunded share, nothing while disputed) is worked
//   out from what has been seen, and the ledger is moved to it. So a repeated or late message changes nothing.
// - Credits already spent cannot be taken back: they stay owed, no new video can be made, and the next free credits pay.
//
// `PAYMENTS_ENABLED=true` is what sells. The webhook works whenever its secrets are set, also with selling switched off:
// what was sold must still be refunded and disputed.
import { audit } from "./audit";
import { sendMail } from "./email";
import { alertEmail } from "./emails";
import { now, secretIsGood, type Env } from "./env";
import { badInput, json, jsonObject, notFound, Problem, readBody, readJson, text, type Context } from "./http";
import { finishJob } from "./lifecycle";
import { attempt, limit } from "./ratelimit";
import { scrub } from "./scrub";
import { report } from "./sentry";
import { requireUser } from "./session";

export const CURRENCY = "USD";

/** Under these names the webhook counts what it could not take, for watch.ts to tell the founder. */
export const WEBHOOK_REFUSED = "payments:refused";
export const WEBHOOK_FAILED = "payments:failed";

/** PLACEHOLDER prices, for the founder to decide. 1 credit is 1 US cent. Each Dodo product must have the same price. */
export const PACKS = [
  { id: "small", credits: 500, priceCents: 500, product: "DODO_PRODUCT_SMALL" },
  { id: "medium", credits: 1000, priceCents: 1000, product: "DODO_PRODUCT_MEDIUM" },
  { id: "large", credits: 2500, priceCents: 2500, product: "DODO_PRODUCT_LARGE" },
] as const;

/** How old or how far ahead a signed message may be (Standard Webhooks). */
const TOLERANCE_SECONDS = 5 * 60;
/** Disputes that were not lost. Every other status, open or lost, keeps the credits taken. */
const NOT_LOST = "'dispute_won', 'dispute_cancelled'";

const canAsk = (env: Env) => Boolean(env.DODO_API_URL?.startsWith("https://") && env.DODO_API_KEY);

/** The webhook's key, or null: `whsec_` and at least 24 bytes in base64. */
function webhookKey(env: Env): Uint8Array | null {
  const found = /^whsec_([A-Za-z0-9+/]+={0,2})$/.exec(env.DODO_WEBHOOK_SECRET ?? "");
  if (!found || !secretIsGood(env.DODO_WEBHOOK_SECRET)) return null;
  const key = Buffer.from(found[1]!, "base64");
  return key.length >= 24 ? key : null;
}

/** Whether packs are offered: switched on, and everything needed to take and confirm a payment is there. */
export const selling = (env: Env) => env.PAYMENTS_ENABLED === "true" && canAsk(env) && webhookKey(env) !== null && PACKS.every((pack) => env[pack.product]);

/** What the website may show; empty while nothing is sold. */
export const offers = (env: Env) => (selling(env) ? PACKS.map(({ id, credits, priceCents }) => ({ id, credits, priceCents, currency: CURRENCY })) : []);

const unavailable = () => new Problem(503, "service_down", "Payments are not working right now.", "Try again later.");

async function askDodo(env: Env, path: string, body?: object): Promise<Record<string, unknown>> {
  let response: Response;
  try {
    response = await fetch(`${env.DODO_API_URL}${path}`, {
      method: body ? "POST" : "GET",
      headers: { authorization: `Bearer ${env.DODO_API_KEY}`, ...(body && { "content-type": "application/json" }) },
      body: body && JSON.stringify(body),
      redirect: "manual",
      signal: AbortSignal.timeout(10_000),
    });
  } catch (error) {
    console.error("dodo not reached", scrub(error, env));
    throw unavailable();
  }
  const answer = response.ok ? jsonObject(new Uint8Array(await response.arrayBuffer())) : null;
  if (!answer) {
    console.error("dodo answered", response.status);
    throw unavailable();
  }
  return answer;
}

/** `POST /api/payments/checkout {pack}` → `{url}`, Dodo's page for it. */
export async function createCheckout(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env, request } = context;
  if (!selling(env)) throw notFound();
  const asked = await readJson(request);
  const pack = PACKS.find((one) => one.id === asked.pack);
  if (!pack) throw badInput("There is no such pack.");
  await limit(env.DB, `checkout:user:${user.id}`, 10, 60 * 60);
  const product = env[pack.product]!;
  const made = await askDodo(env, "/checkouts", {
    product_cart: [{ product_id: product, quantity: 1 }],
    customer: { email: user.email },
    return_url: `${env.APP_URL}/account?checkout=returned`,
    cancel_url: `${env.APP_URL}/account`,
    billing_currency: CURRENCY,
    // Either would make the amount paid another than the one checked.
    feature_flags: { allow_discount_code: false, allow_currency_selection: false },
  });
  const session = text(made.session_id);
  const url = text(made.checkout_url);
  if (!session || !url.startsWith("https://")) throw unavailable();
  await env.DB.prepare(
    "INSERT INTO checkouts (session_id, user_id, product_id, credits, price_cents, currency, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
  )
    .bind(session, user.id, product, pack.credits, pack.priceCents, CURRENCY, now())
    .run();
  await audit(env, "checkout", user.id);
  return json({ url });
}

// --- what a payment is worth, and the ledger -----------------------------------------------------------------------

/** The credits payment `p` has added, less those taken back. */
const GIVEN = "(SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE key >= 'pay:' || p.id || ':' AND key < 'pay:' || p.id || ';')";
/** The credits it is worth now: the refunded share is taken off, rounded up; a dispute not won takes all. */
const WORTH = `(CASE WHEN EXISTS (SELECT 1 FROM payment_disputes d WHERE d.payment_id = p.id AND d.status NOT IN (${NOT_LOST})) THEN 0
  ELSE p.credits - (p.credits * p.refunded_cents + p.total_cents - 1) / p.total_cents END)`;

/**
 * Moves the ledger to what payment `?1` is worth, in one statement: adds what is missing, or takes back what it can of
 * what is too much, never below zero. These are `grant` rows without `refund`, so paid credits lift the account's cost
 * cap (costcap.ts) and taken back ones lower it again.
 */
const move = (env: Env, paymentId: string) =>
  env.DB.prepare(
    `INSERT INTO credit_ledger (user_id, delta, kind, key, detail_json, created_at)
     SELECT user_id, delta, 'grant', 'pay:' || id || ':' || n, json_object('by', 'dodo', 'payment', id), ?2 FROM
       (SELECT id, user_id, n, CASE WHEN worth >= given THEN worth - given
          ELSE -MIN(given - worth, MAX(0, (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger f WHERE f.user_id = s.user_id))) END AS delta
        FROM (SELECT p.id, p.user_id, ${WORTH} AS worth, ${GIVEN} AS given,
            (SELECT COUNT(*) FROM credit_ledger WHERE key >= 'pay:' || p.id || ':' AND key < 'pay:' || p.id || ';') AS n
          FROM payments p WHERE p.id = ?1) s)
     WHERE delta <> 0`,
  ).bind(paymentId, now());

/** Takes back what is owed out of credits that have become free; `userId` null: for everybody. */
export async function collectOwed(env: Env, userId: string | null = null): Promise<void> {
  const { results } = await env.DB.prepare(
    `SELECT p.id FROM payments p WHERE (?1 IS NULL OR p.user_id = ?1) AND ${GIVEN} > ${WORTH}
       AND (SELECT COALESCE(SUM(delta), 0) FROM credit_ledger WHERE user_id = p.user_id) > 0 LIMIT 100`,
  )
    .bind(userId)
    .all<{ id: string }>();
  for (const payment of results) await move(env, payment.id).run();
}

/** Credits of refunded or disputed payments that were spent before they could be taken back. */
export async function owedCredits(env: Env, userId: string): Promise<number> {
  const row = await env.DB.prepare(`SELECT COALESCE(SUM(MAX(0, ${GIVEN} - ${WORTH})), 0) AS owed FROM payments p WHERE p.user_id = ?1`)
    .bind(userId)
    .first<{ owed: number }>();
  return row!.owed;
}

// --- the webhook ----------------------------------------------------------------------------------------------------

/** Whether one of the `v1,<base64>` signatures is ours over `id.timestamp.body` (compared in constant time). */
async function signed(key: Uint8Array, id: string, timestamp: string, body: Uint8Array, header: string): Promise<boolean> {
  const hmac = await crypto.subtle.importKey("raw", key, { name: "HMAC", hash: "SHA-256" }, false, ["verify"]);
  const content = Buffer.concat([Buffer.from(`${id}.${timestamp}.`), body]);
  for (const part of header.split(" ").slice(0, 10)) {
    const [version, signature] = part.split(",");
    if (version === "v1" && signature && (await crypto.subtle.verify("HMAC", hmac, Buffer.from(signature, "base64"), content))) return true;
  }
  return false;
}

/** The events after which a payment is looked at again. */
const ABOUT_A_PAYMENT = /^(payment\.succeeded|refund\.succeeded|dispute\.[a-z_]+)$/;
const ID = /^[A-Za-z0-9_-]{1,100}$/;

const whole = (value: unknown): value is number => Number.isSafeInteger(value) && (value as number) >= 0;
const items = (value: unknown): Record<string, unknown>[] =>
  Array.isArray(value) ? value.filter((item) => typeof item === "object" && item !== null) : [];

/**
 * Emails the founder what has not reached him yet (`name`: that one notice only). One that cannot be sent stays, for the
 * next minute's run; the key makes Resend send it once.
 */
export async function sendNotices(env: Env, name: string | null = null): Promise<void> {
  if (!env.ALERT_EMAIL) return;
  const { results } = await env.DB.prepare(
    "SELECT name, subject, line FROM payment_notices WHERE sent_at IS NULL AND (?1 IS NULL OR name = ?1) ORDER BY created_at LIMIT 20",
  )
    .bind(name)
    .all<{ name: string; subject: string; line: string }>();
  for (const notice of results) {
    try {
      await sendMail(env, { to: env.ALERT_EMAIL, key: notice.name, alert: true, ...alertEmail(env.APP_URL, notice.subject, [notice.line]) });
    } catch (error) {
      // 409: Resend has had this key already. It went.
      if ((error as Error).message !== "Resend answered 409") {
        console.error("alert email not sent", notice.name, scrub(error, env));
        await report(env, error, { where: "cron" });
        continue;
      }
    }
    await env.DB.prepare("UPDATE payment_notices SET sent_at = ?2 WHERE name = ?1").bind(notice.name, now()).run();
  }
}

/**
 * Money moved in a way somebody should look at: kept until the founder has been emailed, so the webhook need not fail for
 * it. Ids and amounts only: the rest is in Dodo's dashboard.
 */
async function tell(env: Env, name: string, subject: string, line: string): Promise<void> {
  const added = await env.DB.prepare("INSERT INTO payment_notices (name, subject, line, created_at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(name) DO NOTHING")
    .bind(name, subject, line, now())
    .run();
  if (!added.meta.changes) return;
  console.error("alert", JSON.stringify({ alert: name }));
  await sendNotices(env, name);
}

/** How much of the payment has been given back, in its smallest unit. A refund that does not say how much counts as all. */
function refunded(payment: Record<string, unknown>, total: number): number {
  if (payment.refund_status === "full") return total;
  let sum = 0;
  for (const refund of items(payment.refunds)) {
    if (refund.status === "succeeded") sum += whole(refund.amount) ? refund.amount : total;
  }
  return Math.min(sum, total);
}

/** Why a confirmed payment is not the one the checkout asked for; null when it is. */
function mismatch(payment: Record<string, unknown>, checkout: { product_id: string; price_cents: number; currency: string }): string | null {
  const cart = items(payment.product_cart);
  const line = cart[0];
  if (cart.length !== 1 || line!.product_id !== checkout.product_id || line!.quantity !== 1 || items(line!.addons).length) return "another product";
  if (payment.currency !== checkout.currency) return "another currency";
  const total = payment.total_amount;
  const tax = payment.tax ?? 0;
  // The price with the tax on top, or with the tax inside it.
  if (!whole(total) || !whole(tax) || total <= 0 || (total - tax !== checkout.price_cents && total !== checkout.price_cents)) return "another amount";
  return null;
}

/** Reads a payment back from Dodo and brings our books to it. Safe to run any number of times, in any order. */
async function sync(env: Env, paymentId: string): Promise<void> {
  const payment = await askDodo(env, `/payments/${paymentId}`);
  if (payment.payment_id !== paymentId) throw unavailable();
  const at = now();
  let ours = await env.DB.prepare("SELECT user_id, total_cents FROM payments WHERE id = ?1").bind(paymentId).first<{ user_id: string; total_cents: number }>();
  const statements: D1PreparedStatement[] = [];
  if (!ours) {
    if (payment.status !== "succeeded") return;
    const session = text(payment.checkout_session_id);
    const checkout = await env.DB.prepare("SELECT * FROM checkouts WHERE session_id = ?1")
      .bind(session)
      .first<{ user_id: string; product_id: string; credits: number; price_cents: number; currency: string }>();
    const wrong = checkout ? mismatch(payment, checkout) : "no checkout of ours";
    if (wrong) {
      await tell(env, `pay_unmatched_${paymentId}`, "a payment gave no credits", `Payment ${paymentId} succeeded but has ${wrong}. No credits were added: look at it in Dodo, and refund it if it is ours.`);
      return;
    }
    if (!(await env.DB.prepare("SELECT 1 FROM users WHERE id = ?1").bind(checkout!.user_id).first())) {
      await tell(env, `pay_deleted_${paymentId}`, "a deleted account paid", `Payment ${paymentId} is for an account that no longer exists. Refund it in Dodo.`);
      return;
    }
    ours = { user_id: checkout!.user_id, total_cents: payment.total_amount as number };
    statements.push(
      env.DB.prepare(
        `INSERT INTO payments (id, session_id, user_id, credits, total_cents, currency, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(id) DO NOTHING`,
      ).bind(paymentId, session, ours.user_id, checkout!.credits, ours.total_cents, checkout!.currency, at),
    );
  }
  const back = refunded(payment, ours.total_cents);
  statements.push(env.DB.prepare("UPDATE payments SET refunded_cents = MAX(refunded_cents, ?2) WHERE id = ?1").bind(paymentId, back));
  const disputes = items(payment.disputes);
  for (const dispute of disputes) {
    const id = text(dispute.dispute_id);
    const status = text(dispute.dispute_status);
    if (!ID.test(id) || !status) continue;
    // A decided dispute stays decided, whatever older news says; a loss is believed over a win.
    statements.push(
      env.DB.prepare(
        `INSERT INTO payment_disputes (id, payment_id, status, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(id) DO UPDATE SET status = excluded.status, updated_at = excluded.updated_at
         WHERE payment_disputes.status IN ('dispute_opened', 'dispute_challenged') OR excluded.status = 'dispute_lost'`,
      ).bind(id, paymentId, status, at),
    );
  }
  statements.push(move(env, paymentId));
  await env.DB.batch(statements);
  if (back > 0 || disputes.length) {
    // What waits in line would be made with the credits now owed: it is cancelled, and its hold taken back.
    if (await owedCredits(env, ours.user_id)) {
      const { results: waiting } = await env.DB.prepare("SELECT id FROM jobs WHERE user_id = ?1 AND status = 'queued'").bind(ours.user_id).all<{ id: string }>();
      for (const job of waiting) await finishJob(env, job.id, "cancelled");
      await collectOwed(env, ours.user_id);
    }
    const owed = await owedCredits(env, ours.user_id);
    const what = disputes.length ? "disputed" : "refunded";
    await tell(env, `pay_${what}_${paymentId}${back ? `_${back}` : ""}`, `a payment was ${what}`, `Payment ${paymentId} was ${what}; its credits were taken back${owed ? `, except ${owed} already spent, which the account now owes` : ""}. Disputes are answered in Dodo within 10 days.`);
  }
}

/** `POST /internal/payments/dodo`: signed by Dodo (Standard Webhooks). Anything but a 2xx is sent again. */
export async function dodoWebhook(context: Context): Promise<Response> {
  const { env, request } = context;
  const key = webhookKey(env);
  if (!key || !canAsk(env)) throw notFound();
  const id = request.headers.get("webhook-id") ?? "";
  const timestamp = request.headers.get("webhook-timestamp") ?? "";
  const body = await readBody(request, 256 * 1024);
  const fresh = /^\d{1,12}$/.test(timestamp) && Math.abs(now() - Number(timestamp)) <= TOLERANCE_SECONDS;
  if (!ID.test(id) || !fresh || !(await signed(key, id, timestamp, body, request.headers.get("webhook-signature") ?? ""))) {
    await attempt(env.DB, WEBHOOK_REFUSED, 100, 60 * 60);
    throw new Problem(401, "bad_input", "That signature is not right.");
  }
  if (await env.DB.prepare("SELECT 1 FROM payment_events WHERE id = ?1").bind(id).first()) return json({ ok: true, duplicate: true });
  const event = jsonObject(body);
  if (!event) throw badInput("Send a JSON object.");
  const data = (typeof event.data === "object" && event.data !== null ? event.data : {}) as Record<string, unknown>;
  const paymentId = text(data.payment_id);
  if (ABOUT_A_PAYMENT.test(text(event.type)) && ID.test(paymentId)) {
    try {
      await sync(env, paymentId);
    } catch (error) {
      await attempt(env.DB, WEBHOOK_FAILED, 100, 60 * 60);
      throw error;
    }
  }
  // Only now: a message that failed half way is wanted again.
  await env.DB.prepare("INSERT INTO payment_events (id, at) VALUES (?1, ?2) ON CONFLICT(id) DO NOTHING").bind(id, now()).run();
  return json({ ok: true });
}
