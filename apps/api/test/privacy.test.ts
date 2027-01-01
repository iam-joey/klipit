// Data export and account deletion, checked against the whole schema: a new table has to be classed here, so that it
// cannot be forgotten by either.
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { account, call, fakeOutside, grant, outside, read, type Account } from "./helpers";

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  await env.DB.prepare("DELETE FROM rate_events").run();
});

/** Tables holding a person's rows, and the column that says whose: all of these go with the account. */
const ERASED: Record<string, string> = {
  users: "id",
  sessions: "user_id",
  email_tokens: "user_id",
  uploads: "user_id",
  jobs: "user_id",
  clips: "user_id",
  edits: "user_id",
  edit_steps: "user_id",
  probe_failures: "user_id",
  brand_kits: "user_id",
  broll_clips: "user_id",
  upload_links: "user_id",
  templates: "user_id",
  social_accounts: "user_id",
  social_posts: "user_id",
  social_states: "user_id",
  social_uploads: "user_id",
  test_outbox: "email",
};
/**
 * Tables that stay: ids, amounts and hashes (credit_ledger, the payment tables, job_events, audit), the folder still to be swept (purges),
 * hashed limits gone within a day (rate_events), and tables about nobody (the gallery of stock footage and the stock
 * searches, which hold a few words and no account, and go within a day).
 */
const KEPT = ["checkouts", "payments", "payment_disputes", "payment_events", "payment_notices", "credit_ledger", "job_events", "audit", "purges", "rate_events", "invites", "probes", "alerts", "checks", "gallery", "stock_searches", "admin_list"];

async function tables(): Promise<string[]> {
  const { results } = await env.DB.prepare(
    "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '_cf_%' AND name <> 'd1_migrations'",
  ).all<{ name: string }>();
  return results.map((row) => row.name).sort();
}

/** An account with a row in every table that can hold one, and files in every kind of place. */
async function lived(): Promise<Account & { job: string; files: string[] }> {
  const who = await account();
  const job = `job-${who.id}`;
  const upload = `u/${who.id}/uploads/up-${who.id}/talk.mp4`;
  const files = [upload, `u/${who.id}/j/${job}/transcript.json`, `u/${who.id}/j/${job}/clips/1.mp4`, `u/${who.id}/other.txt`];
  for (const key of files) await env.FILES.put(key, "bytes");
  await grant(who.id, 50);
  await env.DB.prepare(`INSERT INTO credit_ledger (user_id, delta, kind, key, detail_json, created_at) VALUES (?1, 1, 'grant', ?2, ?3, unixepoch())`)
    .bind(who.id, `note:${who.id}`, JSON.stringify({ by: "admin", reason: `Note about ${who.id}` }))
    .run();
  await env.DB.prepare("UPDATE invites SET note = ?2 WHERE code = ?1").bind(`code-${who.email}`, `Note about ${who.id}`).run();
  const sql = (text: string, ...values: unknown[]) => env.DB.prepare(text).bind(...values);
  await env.DB.batch([
    sql(
      "INSERT INTO uploads (id, user_id, key, r2_upload_id, name, size, type, part_size, status, created_at) VALUES (?1, ?2, ?3, 'r2', 'talk.mp4', 5, 'video/mp4', 5, 'complete', 1000)",
      `up-${who.id}`,
      who.id,
      upload,
    ),
    sql(
      `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, finished_at, estimate_credits, estimate_seconds)
       VALUES (?1, ?2, ?3, '{"maxClips":3}', 'done', 0, 1000, 1000, 2000, 7, 60)`,
      job,
      who.id,
      JSON.stringify({ type: "upload", key: upload, title: `Title of ${who.id}` }),
    ),
    sql("INSERT INTO clips (job_id, user_id, n, title, seconds, video_key, thumb_key) VALUES (?1, ?2, 1, ?3, 30, ?4, ?4)", job, who.id, `Clip of ${who.id}`, files[2]),
    sql("INSERT INTO job_events (job_id, seq, type, cost_microusd, created_at) VALUES (?1, 1, 'done', 987654, 2000)", job),
    sql("INSERT INTO edits (id, user_id, job_id, clip, rev, doc_json, mark, created_at, updated_at) VALUES (?1, ?2, ?3, 1, 1, ?4, '', 1000, 1000)", `edit-${who.id}`, who.id, job, `{"words":"Words of ${who.id}"}`),
    sql("INSERT INTO edit_steps (edit_id, seq, user_id, by, label, patch_json, inverse_json, created_at) VALUES (?1, 1, ?2, 'person', ?3, '{}', '{}', 1000)", `edit-${who.id}`, who.id, `Step of ${who.id}`),
    sql("INSERT INTO probe_failures (user_id, video, at) VALUES (?1, ?2, unixepoch())", who.id, `video-${who.id}`),
    sql("INSERT INTO brand_kits (user_id, colours_json, font, updated_at) VALUES (?1, '[\"#ff8800\"]', 'Inter Bold', 1000)", who.id),
    sql("INSERT INTO broll_clips (user_id, asset, status, source, bytes, created_at) VALUES (?1, 'broll_up_1', 'ready', 'upload', 5, 1000)", who.id),
    sql("INSERT INTO upload_links (key, user_id, created_at) VALUES (?1, ?2, 1000)", `u/${who.id}/broll/incoming-broll_up_1`, who.id),
    sql("INSERT INTO templates (id, user_id, name, style_json, created_at, updated_at) VALUES (?1, ?2, ?3, '{\"zoom\":1}', 1000, 1000)", `template-${who.id}`, who.id, `Template of ${who.id}`),
    sql("INSERT INTO social_accounts (id, user_id, platform, external_id, name, sealed, created_at, checked_at) VALUES (?1, ?2, 'youtube', 'UC1', ?3, 'v1.x.y', 1000, 1000)", `social-${who.id}`, who.id, `Channel of ${who.id}`),
    sql("INSERT INTO social_posts (id, user_id, account_id, platform, job_id, clip, title, text, options_json, state, post_at, next_at, created_at, updated_at) VALUES (?1, ?2, ?3, 'youtube', ?4, 1, ?5, '', '{}', 'posted', 1000, 1000, 1000, 1000)", `post-${who.id}`, who.id, `social-${who.id}`, job, `Post of ${who.id}`),
    sql("INSERT INTO social_states (hash, user_id, platform, verifier, expires_at) VALUES (?1, ?2, 'youtube', 'x', 9999999999)", `state-${who.id}`, who.id),
    sql("INSERT INTO social_uploads (platform, external_id, user_id, at) VALUES ('youtube', 'UC1', ?1, 1000)", who.id),
    sql("INSERT INTO test_outbox (email, kind, token) VALUES (?1, 'reset', 'x')", who.email),
    sql("INSERT INTO email_tokens (token_hash, user_id, kind, created_at, expires_at) VALUES (?1, ?2, 'reset', 1000, 2000)", `token-hash-${who.id}`, who.id),
  ]);
  return { ...who, job, files };
}

const rowsOf = async (table: string, who: Account) =>
  (await env.DB.prepare(`SELECT COUNT(*) AS n FROM ${table} WHERE ${ERASED[table]} = ?1`).bind(ERASED[table] === "email" ? who.email : who.id).first<{ n: number }>())!.n;
const keys = async (who: Account) => (await env.FILES.list({ prefix: `u/${who.id}/` })).objects.map((object) => object.key).sort();

const remove = (who: Account) => call("DELETE", "/api/me", {}, { cookie: who.cookie });
const exportOf = (who: Account | null, headers: Record<string, string> = {}) => call("POST", "/api/me/export", undefined, { cookie: who?.cookie, headers });

describe("account deletion", () => {
  it("has a decision for every table", async () => {
    expect(await tables()).toEqual([...Object.keys(ERASED), ...KEPT].sort());
  });

  it("leaves no row of theirs, no file and no address, and touches nobody else", async () => {
    const who = await lived();
    const other = await lived();
    for (const table of Object.keys(ERASED)) expect(await rowsOf(table, who), table).toBeGreaterThan(0);

    expect((await remove(who)).status).toBe(200);

    for (const table of Object.keys(ERASED)) {
      expect(await rowsOf(table, who), table).toBe(0);
      expect(await rowsOf(table, other), table).toBeGreaterThan(0);
    }
    // Staff notes about them are gone; the money stays.
    const { results: kept } = await env.DB.prepare("SELECT delta, detail_json FROM credit_ledger WHERE user_id = ?1 ORDER BY id").bind(who.id).all();
    expect(kept.map((row) => row.delta)).toEqual([100, 50, 1]);
    expect(JSON.stringify(kept)).not.toContain("Note about");
    const notes = await env.DB.prepare("SELECT code, note FROM invites WHERE note IS NOT NULL").all<{ code: string; note: string }>();
    expect(notes.results.map((row) => row.note)).not.toContain(`Note about ${who.id}`);
    expect(notes.results.map((row) => row.note)).toContain(`Note about ${other.id}`);

    expect(await keys(who)).toEqual([]);
    expect(await keys(other)).toEqual([...other.files].sort());
    // Not `invites`: the tests' helper names each code after the address; real codes are random.
    for (const table of (await tables()).filter((name) => name !== "invites")) {
      const { results } = await env.DB.prepare(`SELECT * FROM ${table}`).all();
      expect(JSON.stringify(results), table).not.toContain(who.email);
    }
  });
});

describe("data export", () => {
  it("gives the person's own data and files, without secrets or our costs", async () => {
    const who = await lived();
    const other = await lived();

    const response = await exportOf(who);
    expect(response.status).toBe(200);
    expect(response.headers.get("content-disposition")).toContain("attachment");
    expect(response.headers.get("cache-control")).toBe("no-store");
    const data = await read(response);

    expect(data.account).toMatchObject({ id: who.id, email: who.email, inviteCode: `code-${who.email}` });
    expect(data.signedInSessions).toHaveLength(1);
    expect(data.emailedLinks.map((link: { kind: string }) => link.kind).sort()).toEqual(["reset", "verify"]);
    expect(data.credits).toMatchObject({ balance: 151, held: 0 });
    expect(data.credits.entries.map((entry: { credits: number }) => entry.credits)).toEqual([100, 50, 1]);
    expect(data.credits.entries[2].reason).toBe(`Note about ${who.id}`);
    expect(data.uploads).toMatchObject([{ name: "talk.mp4", bytes: 5 }]);
    expect(data.brandKit).toMatchObject({ colours: ["#ff8800"], font: "Inter Bold", logo: null });
    expect(data.templates).toMatchObject([{ name: `Template of ${who.id}`, style: { zoom: 1 }, isDefault: false }]);
    expect(data.jobs).toMatchObject([
      { id: who.job, status: "done", source: { type: "upload", file: `uploads/up-${who.id}/talk.mp4`, title: `Title of ${who.id}` }, clips: [{ n: 1, title: `Clip of ${who.id}` }] },
    ]);
    expect(data.activity.map((entry: { action: string }) => entry.action)).toContain("signin");
    expect(data.edits).toMatchObject([{ jobId: who.job, clip: 1, rev: 1, document: { words: `Words of ${who.id}` }, steps: [{ by: "person", label: `Step of ${who.id}`, undone: false }] }]);
    expect(data.unreadVideos).toMatchObject([{ videoHash: `video-${who.id}` }]);
    expect(data.files.map((file: { path: string }) => file.path).sort()).toEqual(who.files.map((key) => key.slice(`u/${who.id}/`.length)).sort());

    const whole = JSON.stringify(data);
    for (const mine of [other.id, other.email]) expect(whole).not.toContain(mine);
    for (const secret of ["scrypt$", `token-hash-${who.id}`, "987654", "password", "cost", who.cookie.split("=")[1]!]) expect(whole).not.toContain(secret);
    const audited = await env.DB.prepare("SELECT COUNT(*) AS n FROM audit WHERE user_id = ?1 AND action = 'data_export'").bind(who.id).first<{ n: number }>();
    expect(audited!.n).toBe(1);
  });

  it("is only for someone signed in, asking from our own pages", async () => {
    expect((await exportOf(null)).status).toBe(401);
    const who = await account();
    expect((await exportOf(who, { origin: "https://evil.example" })).status).toBe(403);
    // A link on another site cannot use up the hour's exports: there is no GET.
    expect((await call("GET", "/api/me/export", undefined, { cookie: who.cookie })).status).toBe(404);
  });

  it("is limited to five an hour for each account", async () => {
    const who = await account();
    const other = await account();
    for (let at = 0; at < 5; at++) expect((await exportOf(who)).status).toBe(200);
    expect((await exportOf(who)).status).toBe(429);
    expect((await exportOf(other)).status).toBe(200);
  });
});
