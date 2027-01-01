import { sha256Hex } from "./crypto";
import { now } from "./env";
import { Problem } from "./http";

/**
 * Counts attempts per key in a sliding window. The attempt is written first and counted in the same transaction, so many
 * requests at the same moment cannot all slip through. A refused attempt is not kept.
 * Gives the row's id (to forget the attempt) and how many there now are, or null when over the limit.
 */
export async function attempt(db: D1Database, name: string, max: number, windowSeconds: number): Promise<{ id: number; count: number } | null> {
  // Addresses are kept only as hashes.
  const key = await sha256Hex(name);
  const at = now();
  const [added, counted] = await db.batch<{ n: number }>([
    db.prepare("INSERT INTO rate_events (key, at) VALUES (?1, ?2)").bind(key, at),
    db.prepare("SELECT COUNT(*) AS n FROM rate_events WHERE key = ?1 AND at > ?2").bind(key, at - windowSeconds),
  ]);
  const id = added!.meta.last_row_id;
  const count = counted!.results[0]!.n;
  if (count <= max) return { id, count };
  await unattempt(db, id);
  return null;
}

/** How many attempts are kept under a name in the window. */
export async function recent(db: D1Database, name: string, windowSeconds: number): Promise<number> {
  const row = await db.prepare("SELECT COUNT(*) AS n FROM rate_events WHERE key = ?1 AND at > ?2").bind(await sha256Hex(name), now() - windowSeconds).first<{ n: number }>();
  return row!.n;
}

export const tooMany = () =>
  new Problem(429, "busy", "Too many attempts.", "Wait a few minutes and try again.", {}, { "retry-after": "300" });

export async function limit(db: D1Database, key: string, max: number, windowSeconds: number): Promise<void> {
  if ((await attempt(db, key, max, windowSeconds)) === null) throw tooMany();
}

/** Forgets every attempt under a name (a correct password clears the failures). */
export async function forget(db: D1Database, name: string): Promise<D1PreparedStatement> {
  return db.prepare("DELETE FROM rate_events WHERE key = ?1").bind(await sha256Hex(name));
}

/** Takes one attempt back. */
export async function unattempt(db: D1Database, id: number): Promise<void> {
  await db.prepare("DELETE FROM rate_events WHERE id = ?1").bind(id).run();
}
