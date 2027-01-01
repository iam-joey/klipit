// Once a minute: the posts whose time has come go up, and those the platform is working on are asked about. Every step
// that cannot be taken back is written down first, and one worker at a time holds an account (a lease), so a worker that
// dies leaves its post to the next one.
import { raise } from "../alerts";
import { randomHex, seal, unseal } from "../crypto";
import { alertEmail } from "../emails";
import { now, type Env } from "../env";
import { errorInfo, scrub } from "../scrub";
import { accessToken, CONNECTORS, enabledPlatforms, markBroken, type AccountRow } from "./accounts";
import { Later, Reconnect, Rejected, Unsure, type Options, type Progress, type Video } from "./platform";
import { A_DAY, uploadsSql, YOUTUBE_A_DAY_IN_ALL, type PostRow } from "./posts";
import { attempt, unattempt } from "../ratelimit";
import { wasDeleted } from "../tombstones";

/** Longer than a worker can run, so that two are never on one post. */
const LEASE_SECONDS = 20 * 60;
/** A post that has not begun this long after its time (posting was off, say) is not posted late. */
const LATE_SECONDS = 2 * 24 * 60 * 60;
/** No further post is begun after this long. */
const RUN_MS = 8 * 60_000;
const MOST_A_RUN = 10;
/** The waits after a passing trouble, as in the autopilot: 1, 5, 15 minutes, 1 hour, 2 hours. */
const WAITS = [60, 5 * 60, 15 * 60, 60 * 60, 2 * 60 * 60];
/** Accounts are looked at again this often: YouTube wants what is kept of it refreshed within 30 days. */
const CHECK_SECONDS = 14 * 24 * 60 * 60;

/** The post was removed while we worked: stop, and do nothing further. */
class Gone extends Error {}

type Row = PostRow & { progress: string | null; lease: string };

function videoOf(env: Env, post: Row): Video {
  const key = async (column: "video_key" | "thumb_key") =>
    (await env.DB.prepare(`SELECT ${column} AS key FROM clips WHERE job_id = ?1 AND n = ?2 AND user_id = ?3`).bind(post.job_id, post.clip, post.user_id).first<{ key: string }>())?.key;
  const gone = () => new Rejected("The clip's files have been deleted.");
  async function object(options?: R2GetOptions): Promise<R2ObjectBody> {
    const name = await key("video_key");
    const found = name ? await env.FILES.get(name, options) : null;
    if (!found) throw gone();
    return found as R2ObjectBody;
  }
  return {
    async size() {
      const name = await key("video_key");
      const found = name ? await env.FILES.head(name) : null;
      if (!found) throw gone();
      return found.size;
    },
    from: async (offset) => (await object(offset ? { range: { offset } } : undefined)).body,
    part: async (offset, length) => (await object({ range: { offset, length } })).arrayBuffer(),
    async cover() {
      const name = await key("thumb_key");
      const found = name ? await env.FILES.get(name) : null;
      return found ? found.arrayBuffer() : null;
    },
  };
}

/** Changes the post only while we hold it. */
async function set(env: Env, post: Row, changes: Record<string, string | number | null>): Promise<void> {
  const columns = Object.keys(changes);
  const done = await env.DB.prepare(`UPDATE social_posts SET ${columns.map((column, at) => `${column} = ?${at + 4}`).join(", ")}, updated_at = ?3 WHERE id = ?1 AND lease = ?2`)
    .bind(post.id, post.lease, now(), ...columns.map((column) => changes[column]!))
    .run();
  if (!done.meta.changes) throw new Gone();
}

const finished = (state: "posted" | "failed" | "unsure", note: string | null, url: string | null = null) => ({
  state,
  note,
  url,
  finished_at: now(),
  lease_until: 0,
});

async function advance(env: Env, post: Row): Promise<void> {
  if (await wasDeleted(env, post.user_id)) return set(env, post, finished("failed", "The account was deleted."));
  const account = await env.DB.prepare("SELECT * FROM social_accounts WHERE id = ?1 AND user_id = ?2").bind(post.account_id, post.user_id).first<AccountRow>();
  if (!account) return set(env, post, finished("failed", "The account was disconnected."));
  const platform = CONNECTORS[post.platform];
  const bound = `post:${post.id}`;
  const saved = post.progress ? await unseal(env.POSTING_TOKEN_KEY!, bound, post.progress) : null;
  // Progress that cannot be read: something may have gone out, so nothing is sent again.
  if (post.progress && !saved) return set(env, post, finished("unsure", "What was already sent cannot be read."));
  const progress = (saved ? JSON.parse(saved) : {}) as Progress;
  const save = async () => set(env, post, { progress: await seal(env.POSTING_TOKEN_KEY!, bound, JSON.stringify(progress)) });
  const begin = async () => {
    // YouTube's quota is all users' together. Counted apart from the accounts, so that deleting one gives none back.
    const shared = post.platform === "youtube" ? await attempt(env.DB, "uploads:youtube", YOUTUBE_A_DAY_IN_ALL, 24 * 60 * 60) : undefined;
    if (shared === null || (shared && shared.count >= YOUTUBE_A_DAY_IN_ALL * 0.8)) {
      await raise(env, "youtube_quota", 24 * 60 * 60, { uploads: shared?.count ?? YOUTUBE_A_DAY_IN_ALL }, () =>
        alertEmail(env.APP_URL, "YouTube's uploads for the day are nearly used up", [`At most ${YOUTUBE_A_DAY_IN_ALL} videos go to YouTube in 24 hours, everybody together. Later ones wait.`]),
      );
    }
    if (shared === null) throw new Later("Today's uploads to YouTube are used up.", 6 * 60 * 60);
    const giveBack = async () => void (shared && (await unattempt(env.DB, shared.id)));
    const counted = await env.DB.prepare(
      `INSERT INTO social_uploads (platform, external_id, user_id, at)
       SELECT ?1, ?2, ?3, ?4 WHERE ${uploadsSql("?1", "?2", "?3", "?4")} < ?5 RETURNING rowid AS id`,
    )
      .bind(post.platform, account.external_id, post.user_id, now(), A_DAY[post.platform])
      .first<{ id: number }>();
    if (!counted) {
      await giveBack();
      throw new Later("The day's uploads for this account are used up.", 6 * 60 * 60);
    }
    return async () => {
      await env.DB.prepare("DELETE FROM social_uploads WHERE rowid = ?1").bind(counted.id).run();
      await giveBack();
    };
  };
  if (post.state === "waiting" && !post.progress && now() - post.post_at > LATE_SECONDS) {
    return set(env, post, finished("failed", "It could not be posted in time."));
  }
  try {
    if (account.broken) throw new Reconnect("The account has to be connected again.");
    if (post.state === "waiting") await set(env, post, { state: "sending" });
    const step = await platform.step({
      env,
      token: await accessToken(env, account),
      externalId: account.external_id,
      title: post.title,
      text: post.text,
      options: JSON.parse(post.options_json) as Options,
      progress,
      video: videoOf(env, post),
      now: now(),
      save,
      begin,
    });
    if (step.done) await set(env, post, { ...finished("posted", step.note ?? null, step.url), progress: null });
    else await set(env, post, { state: "processing", next_at: now() + step.wait, attempts: 0, note: null, lease_until: 0 });
  } catch (error) {
    if (error instanceof Gone) throw error;
    // Said and written as the platform's words only; a bug's message is scrubbed.
    console.warn("post", post.platform, scrub(error instanceof Error ? error.message : error, env));
    // Whether the platform may have what it needs to publish: then "failed, try again" could post it twice.
    const maybeOut = progress.sent === true || (post.platform === "youtube" && progress.videoId !== undefined);
    const giveUp = (note: string) => set(env, post, maybeOut ? finished("unsure", `${note} Look on ${platform.label} whether it is there.`) : finished("failed", note));
    if (error instanceof Rejected) return set(env, post, finished("failed", error.message));
    if (error instanceof Unsure) return set(env, post, finished("unsure", `${error.message} Look on ${platform.label} whether it is there.`));
    if (error instanceof Reconnect) {
      await markBroken(env, account);
      return giveUp(`${platform.label} no longer takes this login. Connect the account again.`);
    }
    const words = error instanceof Later ? error.message : "Something went wrong on our side.";
    const attempts = post.attempts + 1;
    if (attempts > WAITS.length) return giveUp(words);
    const wait = Math.max(WAITS[attempts - 1]!, error instanceof Later ? error.seconds : 0);
    // With nothing out that could publish it, it waits again, and so can be cancelled.
    await set(env, post, { ...(maybeOut ? {} : { state: "waiting" }), attempts, next_at: now() + wait, note: `${words} Trying again.`, lease_until: 0 });
    if (!(error instanceof Later)) throw error;
  }
}

/** Takes the post for ourselves; false when another worker has it, or another post of the same account. */
async function claim(env: Env, id: string, lease: string): Promise<Row | null> {
  const at = now();
  const taken = await env.DB.prepare(
    `UPDATE social_posts SET lease = ?2, lease_until = ?3 WHERE id = ?1 AND lease_until <= ?4 AND next_at <= ?4
       AND state IN ('waiting', 'sending', 'processing')
       AND EXISTS (SELECT 1 FROM users u WHERE u.id = social_posts.user_id AND u.disabled = 0)
       AND NOT EXISTS (SELECT 1 FROM social_posts other WHERE other.account_id = social_posts.account_id AND other.lease_until > ?4)`,
  )
    .bind(id, lease, at + LEASE_SECONDS, at)
    .run();
  if (!taken.meta.changes) return null;
  return env.DB.prepare("SELECT * FROM social_posts WHERE id = ?1").bind(id).first<Row>();
}

/** Looks at a few accounts not looked at for a while: a login the platform dropped is found, and names stay true. */
async function checkAccounts(env: Env, platforms: string): Promise<void> {
  const { results } = await env.DB.prepare(
    `SELECT * FROM social_accounts WHERE broken = 0 AND checked_at < ?1 AND platform IN (SELECT value FROM json_each(?2)) ORDER BY checked_at LIMIT 5`,
  )
    .bind(now() - CHECK_SECONDS, platforms)
    .all<AccountRow>();
  for (const account of results) {
    try {
      const name = await CONNECTORS[account.platform].check(env, await accessToken(env, account), account.external_id);
      await env.DB.prepare("UPDATE social_accounts SET name = ?2, checked_at = ?3 WHERE id = ?1").bind(account.id, name, now()).run();
    } catch (error) {
      if (error instanceof Reconnect) await markBroken(env, account);
      // Tried again tomorrow.
      else await env.DB.prepare("UPDATE social_accounts SET checked_at = ?2 WHERE id = ?1").bind(account.id, now() - CHECK_SECONDS + 24 * 60 * 60).run();
    }
  }
}

export async function postDue(env: Env): Promise<void> {
  const platforms = enabledPlatforms(env);
  if (!platforms.length || env.POSTING_PAUSED === "1") return;
  const began = Date.now();
  const wanted = JSON.stringify(platforms);
  // Each account's first before anybody's second, and none of an account that is busy: one backlog holds up no one else.
  const { results: due } = await env.DB.prepare(
    `SELECT p.id FROM social_posts p JOIN users u ON u.id = p.user_id
     WHERE p.state IN ('waiting', 'sending', 'processing') AND p.next_at <= ?1 AND p.lease_until <= ?1 AND u.disabled = 0
       AND p.platform IN (SELECT value FROM json_each(?2))
       AND NOT EXISTS (SELECT 1 FROM social_posts other WHERE other.account_id = p.account_id AND other.lease_until > ?1)
     ORDER BY ROW_NUMBER() OVER (PARTITION BY p.account_id ORDER BY p.next_at, p.rowid), p.next_at, p.rowid LIMIT ${MOST_A_RUN}`,
  )
    .bind(now(), wanted)
    .all<{ id: string }>();
  const failures: unknown[] = [];
  for (const { id } of due) {
    if (Date.now() - began > RUN_MS) break;
    const post = await claim(env, id, randomHex(8));
    if (!post) continue;
    try {
      await advance(env, post);
    } catch (error) {
      if (!(error instanceof Gone)) failures.push(error);
    }
  }
  await checkAccounts(env, wanted);
  if (failures.length) {
    await raise(env, "posting", 60 * 60, { posts: failures.length }, () =>
      alertEmail(env.APP_URL, "posting clips is failing", [`${failures.length} post(s) ran into a problem of ours: ${errorInfo(failures[0], env).type}.`]),
    );
    throw failures[0];
  }
}
