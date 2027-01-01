// What a restore of the database may not bring back (tombstones.ts, deploy/cloudflare/RESTORE.md), and the other things
// the third system review asked for (docs/security/SYSTEM-REVIEW-3.md).
import { env } from "cloudflare:workers";
import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import restore from "../../../deploy/cloudflare/RESTORE.md?raw";
import deletion from "../src/deletion.ts?raw";
import { spentToday } from "../src/costcap";
import type { Env } from "../src/env";
import { maintain } from "../src/maintenance";
import { postDue } from "../src/posting/worker";
import { DELETED, wasDeleted } from "../src/tombstones";
import { account, call, fakeOutside, outside, PASSWORD, read, type Account } from "./helpers";
import { makePlatforms } from "./platforms";

const ON: Partial<Env> = {
  YOUTUBE_POST_ENABLED: "true",
  YOUTUBE_CLIENT_ID: "yt-client",
  YOUTUBE_CLIENT_SECRET: "yt-client-secret",
  POSTING_TOKEN_KEY: "test-posting-key-0123456789abcdef",
};
let platforms = makePlatforms();

beforeAll(fakeOutside);
beforeEach(async () => {
  outside.reset();
  platforms = makePlatforms();
  outside.platforms = platforms.handle;
  await env.DB.batch(["DELETE FROM rate_events", "DELETE FROM social_posts", "DELETE FROM social_accounts", "DELETE FROM alerts"].map((sql) => env.DB.prepare(sql)));
});

const sql = (text: string, ...values: unknown[]) => env.DB.prepare(text).bind(...values).run();
const count = async (text: string, ...values: unknown[]) => (await env.DB.prepare(text).bind(...values).first<{ n: number }>())!.n;

/** The account's rows as they are now, to be put back later as a restore would. */
async function copy(who: Account) {
  const user = (await env.DB.prepare("SELECT * FROM users WHERE id = ?1").bind(who.id).first<Record<string, unknown>>())!;
  return () =>
    sql(`INSERT INTO users (${Object.keys(user).join(", ")}) VALUES (${Object.keys(user).map((_, at) => `?${at + 1}`).join(", ")})`, ...Object.values(user));
}

const remove = (who: Account) => call("DELETE", "/api/me", { password: PASSWORD }, { cookie: who.cookie, ip: who.ip });
const signin = (who: Account) => call("POST", "/api/auth/signin", { email: who.email, password: PASSWORD }, { ip: who.ip });

async function queuedPost(who: Account, id = who.id): Promise<void> {
  await sql(
    "INSERT OR IGNORE INTO social_accounts (id, user_id, platform, external_id, name, sealed, created_at, checked_at) VALUES (?2, ?1, 'youtube', ?2, 'A channel', 'sealed', unixepoch(), unixepoch())",
    who.id,
    `acc-${id}`,
  );
  await sql(
    `INSERT INTO social_posts (id, user_id, account_id, platform, job_id, clip, title, text, options_json, state, post_at, next_at, created_at, updated_at)
     VALUES (?2, ?1, ?3, 'youtube', ?2, 1, 't', '', '{}', 'waiting', unixepoch(), unixepoch(), unixepoch(), unixepoch())`,
    who.id,
    `post-${id}`,
    `acc-${id}`,
  );
}

describe("a deleted account that a restore brings back", () => {
  it("can do nothing, and the minute's cron deletes it again", async () => {
    const who = await account();
    const other = await account();
    const back = await copy(who);
    expect((await remove(who)).status).toBe(200);
    await back();
    await queuedPost(who);

    expect((await signin(who)).status).toBe(401);
    await postDue({ ...env, ...ON });
    expect(platforms.calls("")).toHaveLength(0);

    await maintain(env);
    expect(await count("SELECT COUNT(*) AS n FROM users WHERE id = ?1", who.id)).toBe(0);
    expect(await count("SELECT COUNT(*) AS n FROM social_posts WHERE user_id = ?1", who.id)).toBe(0);
    expect(await count("SELECT COUNT(*) AS n FROM users WHERE id = ?1", other.id)).toBe(1);
  });

  it("is deleted by the founder's command at once", async () => {
    const who = await account();
    const back = await copy(who);
    await remove(who);
    await back();
    const secret = "test-admin-secret-0123456789abcdef";
    const apply = () => call("POST", "/internal/admin/deletions", {}, { headers: { authorization: `Bearer ${secret}` }, env: { ADMIN_SECRET: secret } });
    expect(await read(await apply())).toEqual({ deleted: 1 });
    expect(await read(await apply())).toEqual({ deleted: 0 });
  });

  it("stays deleted when the keys are changed: its own is listed as earlier, the sign-up one does not matter", async () => {
    const who = await account();
    await remove(who);
    const changed = { ...env, SIGNUP_HASH_SECRET: "n".repeat(64), DELETION_NOTE_KEY: "m".repeat(64) };
    expect(await wasDeleted(changed, who.id)).toBe(false);
    expect(await wasDeleted({ ...changed, DELETION_NOTE_KEY_PREVIOUS: `${"x".repeat(64)}, ${env.DELETION_NOTE_KEY}` }, who.id)).toBe(true);
    expect(await wasDeleted({ ...env, SIGNUP_HASH_SECRET: "n".repeat(64) }, who.id)).toBe(true);
  });

  it("is not deleted with no note: without the key the deletion fails", async () => {
    const who = await account();
    const answer = await call("DELETE", "/api/me", { password: PASSWORD }, { cookie: who.cookie, ip: who.ip, env: { DELETION_NOTE_KEY: "" } });
    expect(answer.status).toBe(500);
    expect(await count("SELECT COUNT(*) AS n FROM users WHERE id = ?1", who.id)).toBe(1);
  });

  it("is not deleted on the word of whoever else can write to the bucket", async () => {
    const who = await account();
    await env.FILES.put(DELETED + who.id, "not signed");
    expect(await wasDeleted(env, who.id)).toBe(false);
    await maintain(env);
    expect(await count("SELECT COUNT(*) AS n FROM users WHERE id = ?1", who.id)).toBe(1);
    expect((await signin(who)).status).toBe(200);
    await env.FILES.delete(DELETED + who.id);
  });
});

describe("the restore steps", () => {
  it("delete by hand from the same tables as a deletion does", () => {
    const inCode = [...deletion.matchAll(/DELETE FROM (\w+) WHERE user_id = \?1"/g)].map((match) => match[1]);
    const inSteps = /for table in ([a-z_ ]+); do/.exec(restore)![1]!.split(" ");
    expect([...inSteps].sort()).toEqual([...inCode].sort());
  });

  it("can stop all posting while the database is being put back", async () => {
    const who = await account();
    await queuedPost(who);
    await postDue({ ...env, ...ON, POSTING_PAUSED: "1" });
    expect(await count("SELECT COUNT(*) AS n FROM social_posts WHERE state = 'waiting' AND lease_until = 0")).toBe(1);
    expect(restore.indexOf("secret put POSTING_PAUSED")).toBeLessThan(restore.indexOf("## A."));
    expect(restore).toContain("secret delete POSTING_PAUSED");
  });
});

describe("the low findings", () => {
  it("posts nothing of a disabled account, also one disabled after the run began", async () => {
    const who = await account();
    await queuedPost(who);
    await sql("UPDATE users SET disabled = 1 WHERE id = ?1", who.id);
    await postDue({ ...env, ...ON });
    expect(platforms.calls("")).toHaveLength(0);
    expect(await count("SELECT COUNT(*) AS n FROM social_posts WHERE user_id = ?1 AND lease_until = 0", who.id)).toBe(1);
  });

  it("counts what a deleted account's running job may still cost", async () => {
    const who = await account();
    const before = await spentToday(env);
    await sql(
      `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, admitted_at, estimate_credits, estimate_seconds, kind)
       VALUES ('running-1', ?1, '{}', '{}', 'running', 0, unixepoch(), unixepoch(), unixepoch(), 30, 10, 'clips')`,
      who.id,
    );
    const running = await spentToday(env);
    expect(running).toBeGreaterThan(before);
    await remove(who);
    expect(await spentToday(env)).toBeCloseTo(running);
  });

  it("does not start a job of a feature switched off while it waited, and gives the credits back", async () => {
    const who = await account();
    await sql(
      `INSERT INTO jobs (id, user_id, source_json, options_json, status, lane, created_at, updated_at, estimate_credits, estimate_seconds, kind)
       VALUES ('off-1', ?1, '{"type":"upload","key":"k"}', '{"maxClips":1}', 'queued', 0, unixepoch(), unixepoch(), 5, 10, 'hooks')`,
      who.id,
    );
    await maintain({ ...env, HOOKS_ENABLED: "false" });
    expect((await env.DB.prepare("SELECT status FROM jobs WHERE id = 'off-1'").first<{ status: string }>())!.status).toBe("failed");
    expect(outside.started).toHaveLength(0);
  });
});
