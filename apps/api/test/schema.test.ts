import { env } from "cloudflare:workers";
import { describe, expect, it } from "vitest";
import worker from "../src/index";
import { hashPassword, verifyPassword } from "../src/crypto";

const addUser = (id: string) =>
  env.DB.prepare("INSERT INTO users (id, email, password_hash, created_at) VALUES (?1, ?2, 'x', 0)").bind(id, `${id}@example.com`).run();

const entry = (user: string, delta: number, key: string) =>
  env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES (?1, ?2, 'grant', ?3, 0)").bind(user, delta, key).run();

describe("the ledger", () => {
  it("never goes below zero, writes each key once, and is append only", async () => {
    await addUser("ledger");
    await entry("ledger", 10, "a");
    await expect(entry("ledger", -11, "b")).rejects.toThrow("insufficient_credits");
    await entry("ledger", -10, "b");
    await expect(entry("ledger", 5, "a")).rejects.toThrow("append_only");
    await expect(env.DB.prepare("DELETE FROM credit_ledger").run()).rejects.toThrow("append_only");
    for (const row of ["'ledger', 99, 'grant', 'a'", "'ledger', 99, 'grant', 'other'"]) {
      const id = row.endsWith("'other'") ? "(SELECT MIN(id) FROM credit_ledger)" : "NULL";
      const sql = `INSERT OR REPLACE INTO credit_ledger (id, user_id, delta, kind, key, created_at) VALUES (${id}, ${row}, 0)`;
      await expect(env.DB.prepare(sql).run()).rejects.toThrow("append_only");
    }
    const kept = await env.DB.prepare("SELECT delta FROM credit_ledger WHERE user_id = 'ledger' ORDER BY id").all<{ delta: number }>();
    expect(kept.results.map((row) => row.delta)).toEqual([10, -10]);
    await expect(env.DB.prepare("UPDATE credit_ledger SET delta = 99").run()).rejects.toThrow("append_only");
    // Only a note's `reason` can be taken away (account deletion); not rewritten, and nothing along with it.
    await expect(env.DB.prepare(`UPDATE credit_ledger SET detail_json = '{"reason":"other"}'`).run()).rejects.toThrow("append_only");
    await expect(env.DB.prepare("UPDATE credit_ledger SET user_id = 'x', detail_json = json_remove(detail_json, '$.reason')").run()).rejects.toThrow("append_only");
  });

  it("a batch that would overdraw leaves nothing behind", async () => {
    await addUser("batch");
    const insert = (key: string, delta: number) =>
      env.DB.prepare("INSERT INTO credit_ledger (user_id, delta, kind, key, created_at) VALUES ('batch', ?1, 'grant', ?2, 0)").bind(delta, key);
    await expect(env.DB.batch([insert("batch:a", 3), insert("batch:b", -4)])).rejects.toThrow("insufficient_credits");
    const row = await env.DB.prepare("SELECT COUNT(*) AS n FROM credit_ledger WHERE user_id = 'batch'").first<{ n: number }>();
    expect(row!.n).toBe(0);
  });
});

describe("the worker", () => {
  it("hashes passwords with scrypt inside workerd", async () => {
    const stored = await hashPassword("correct horse battery");
    expect(stored.startsWith("scrypt$16384$8$5$")).toBe(true);
    expect(await verifyPassword("correct horse battery", stored)).toBe(true);
    expect(await verifyPassword("correct horse batterz", stored)).toBe(false);
    expect(await hashPassword("correct horse battery")).not.toBe(stored);
  });

  it("answers in the Problem shape", async () => {
    const context = { waitUntil() {}, passThroughOnException() {}, props: {} } as unknown as ExecutionContext;
    const response = await worker.fetch(new Request("https://api.test/api/nope"), env, context);
    expect(response.status).toBe(404);
    expect(await response.json()).toMatchObject({ code: "not_found", fix: null });
  });
});
