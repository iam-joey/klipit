// What the checks last found (table `checks`): the engine answering, the probes of videos, the once-a-minute cron.
import { now, type Env } from "./env";

export interface Check {
  at: number;
  fails: number;
}

export type Name = "engine" | "probe" | "cron";
export type Checks = Partial<Record<Name, Check>>;

export async function readChecks(env: Env): Promise<Checks> {
  const { results } = await env.DB.prepare("SELECT name, at, fails FROM checks").all<Check & { name: string }>();
  return Object.fromEntries(results.map(({ name, at, fails }) => [name, { at, fails }]));
}

/** One more look at `name`: a failure adds to the run of them, a success ends it. */
export async function note(env: Env, name: Name, ok: boolean): Promise<void> {
  await env.DB.prepare(
    `INSERT INTO checks (name, at, fails) VALUES (?1, ?2, ?3)
     ON CONFLICT(name) DO UPDATE SET at = excluded.at, fails = CASE WHEN excluded.fails = 0 THEN 0 ELSE checks.fails + 1 END`,
  )
    .bind(name, now(), ok ? 0 : 1)
    .run();
}
