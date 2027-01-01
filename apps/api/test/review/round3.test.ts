// Whole-system review, round 3 (docs/security/SYSTEM-REVIEW-3.md). These state what must hold; they fail until fixed.
import { env } from "cloudflare:workers";
import { beforeAll, describe, expect, it } from "vitest";
import restore from "../../../../deploy/cloudflare/RESTORE.md?raw";
import { account, fakeOutside } from "../helpers";

beforeAll(fakeOutside);

const sql = (text: string, ...values: unknown[]) => env.DB.prepare(text).bind(...values).run();

/** An account with what the features added since the restore steps were written keep: a connected channel, a post waiting, a template, a brand kit. */
async function lived(): Promise<string> {
  const { id } = await account();
  await sql(
    "INSERT INTO social_accounts (id, user_id, platform, external_id, name, sealed, created_at, checked_at) VALUES (?2, ?1, 'facebook', 'page-1', 'A page', 'sealed', unixepoch(), unixepoch())",
    id,
    `acc-${id}`,
  );
  await sql(
    `INSERT INTO social_posts (id, user_id, account_id, platform, job_id, clip, title, text, options_json, state, post_at, next_at, created_at, updated_at)
     VALUES (?2, ?1, ?3, 'facebook', 'a-job', 1, 't', '', '{}', 'waiting', unixepoch(), unixepoch(), unixepoch(), unixepoch())`,
    id,
    `post-${id}`,
    `acc-${id}`,
  );
  await sql("INSERT INTO templates (id, user_id, name, style_json, created_at, updated_at) VALUES (?2, ?1, 'Mine', '{}', unixepoch(), unixepoch())", id, `tpl-${id}`);
  await sql("INSERT INTO brand_kits (user_id, colours_json, updated_at) VALUES (?1, '[]', unixepoch())", id);
  return id;
}

/** Section A of RESTORE.md (Time Travel), which section B sends its reader back to. */
const sectionA = restore.slice(restore.indexOf("## A."), restore.indexOf("## B."));

describe("M1: the restore steps know the tables there are", () => {
  it("can delete again an account that was deleted since the restored moment", async () => {
    const id = await lived();
    const listed = /for table in ([a-z_ ]+); do/.exec(sectionA)?.[1]?.split(" ") ?? [];
    expect(listed.length).toBeGreaterThan(0);
    for (const table of listed) await sql(`DELETE FROM ${table} WHERE user_id = ?1`, id);
    // Step 5's last command. It must go through, and leave nothing of the person behind.
    await expect(sql("DELETE FROM users WHERE id = ?1", id)).resolves.toBeDefined();
  });

  it("lets nothing queued before the restore be posted on its own", async () => {
    const id = await lived();
    // Either posting is switched off before the database is touched, or a step run right after leaves nothing the cron would send.
    const switchedOff = /_POST_ENABLED/.test(restore.slice(0, restore.indexOf("## A.")));
    const step3 = /\n3\. \*\*[\s\S]*?```sh\n([\s\S]*?)```/.exec(sectionA)?.[1] ?? "";
    expect(step3).toContain("DELETE FROM sessions");
    for (const [, commands] of step3.matchAll(/--command "([^"]+)"/g)) {
      for (const command of commands!.split(";").filter((one) => one.trim())) await sql(command);
    }
    const queued = await env.DB.prepare("SELECT COUNT(*) AS n FROM social_posts WHERE user_id = ?1 AND state IN ('waiting', 'sending', 'processing')").bind(id).first<{ n: number }>();
    expect(switchedOff || queued!.n === 0).toBe(true);
  });
});
