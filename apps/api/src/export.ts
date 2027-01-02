// `POST /api/me/export`: what Clipkit holds about the signed-in person, as one JSON file (GDPR articles 15 and 20). Every
// query and the file listing go by their own id. Left out on purpose: the hashes of passwords, cookies and emailed links,
// and what a job cost us. A new table with a `user_id` belongs here and in deletion.ts (test/privacy.test.ts).
import { audit } from "./audit";
import { balances } from "./credits";
import { now, type Env } from "./env";
import { json, type Context } from "./http";
import { limit } from "./ratelimit";
import { requireUser } from "./session";

const EXPORTS_AN_HOUR = 5;
/** Documents beyond this are named without their content (each can be read in the editor). */
const MOST_EDIT_BYTES = 10_000_000;

type Row = Record<string, unknown>;

const date = (seconds: unknown) => (typeof seconds === "number" ? new Date(seconds * 1000).toISOString() : null);
const parsed = (text: unknown): Row => (typeof text === "string" ? (JSON.parse(text) as Row) : {});

/** Every file in the person's folder of the bucket, named from inside it. */
async function listFiles(env: Env, prefix: string) {
  const files: { path: string; bytes: number; savedAt: string }[] = [];
  let cursor: string | undefined;
  do {
    const page = await env.FILES.list({ prefix, cursor });
    for (const object of page.objects) files.push({ path: object.key.slice(prefix.length), bytes: object.size, savedAt: object.uploaded.toISOString() });
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
  return files;
}

export async function exportMe(context: Context): Promise<Response> {
  const user = await requireUser(context);
  const { env } = context;
  await limit(env.DB, `export:user:${user.id}`, EXPORTS_AN_HOUR, 60 * 60);
  const results = await env.DB.batch<Row>(
    [
      "SELECT created_at, verified_at, invite_code, email_ready FROM users WHERE id = ?1",
      "SELECT created_at, expires_at FROM sessions WHERE user_id = ?1 ORDER BY created_at",
      "SELECT kind, created_at, expires_at, used_at FROM email_tokens WHERE user_id = ?1 ORDER BY created_at",
      // `reason`: what our staff wrote when giving or correcting credits.
      "SELECT created_at, delta, kind, job_id, json_extract(detail_json, '$.reason') AS reason FROM credit_ledger WHERE user_id = ?1 ORDER BY id",
      "SELECT id, name, size, type, status, duration_seconds, created_at FROM uploads WHERE user_id = ?1 ORDER BY created_at",
      `SELECT id, kind, status, source_json, options_json, error_json, estimate_credits, created_at, started_at, finished_at, purged_at, seen_at
       FROM jobs WHERE user_id = ?1 ORDER BY created_at, rowid`,
      "SELECT job_id, n, title, seconds, reason FROM clips WHERE user_id = ?1 ORDER BY job_id, n",
      "SELECT at, action FROM audit WHERE user_id = ?1 ORDER BY id",
      "SELECT video, at FROM probe_failures WHERE user_id = ?1 ORDER BY at",
      "SELECT credits, price_cents, currency, created_at FROM checkouts WHERE user_id = ?1 ORDER BY created_at",
      "SELECT id, credits, total_cents, refunded_cents, currency, created_at FROM payments WHERE user_id = ?1 ORDER BY created_at",
      // The documents of the editor, newest first, up to `MOST_EDIT_BYTES` of them.
      `SELECT id, job_id, clip, rev, updated_at, CASE WHEN SUM(length(doc_json)) OVER (ORDER BY updated_at DESC, id) <= ${MOST_EDIT_BYTES}
         THEN doc_json END AS doc, suggestion_json, hooks_json FROM edits WHERE user_id = ?1`,
      "SELECT edit_id, seq, by, label, undone, created_at FROM edit_steps WHERE user_id = ?1 ORDER BY edit_id, seq",
      "SELECT colours_json, font, logo_type, logo_width, logo_height, logo_bytes, updated_at FROM brand_kits WHERE user_id = ?1",
      "SELECT name, style_json, is_default, created_at, updated_at FROM templates WHERE user_id = ?1 ORDER BY created_at, rowid",
      "SELECT asset, status, source, page, author, bytes, duration, created_at FROM broll_clips WHERE user_id = ?1 ORDER BY created_at, rowid",
      // Without the tokens, which are the platforms' keys and not the person's data.
      "SELECT platform, external_id, name, created_at FROM social_accounts WHERE user_id = ?1 ORDER BY created_at, rowid",
      "SELECT platform, job_id, clip, title, text, options_json, state, post_at, url, created_at FROM social_posts WHERE user_id = ?1 ORDER BY created_at, rowid",
    ].map((sql) => env.DB.prepare(sql).bind(user.id)),
  );
  const [account, sessions, links, ledger, uploads, jobs, clips, activity, unread, checkouts, payments, edits, editSteps, brand, templates, broll, social, posts] = results.map((result) => result.results);
  const { free, held } = await balances(env, user.id);
  const prefix = `u/${user.id}/`;
  const body = {
    exportedAt: date(now()),
    account: {
      id: user.id,
      email: user.email,
      createdAt: date(account![0]?.created_at),
      confirmedAt: date(account![0]?.verified_at),
      inviteCode: account![0]?.invite_code ?? null,
      emailWhenAVideoIsReady: account![0]?.email_ready === 1,
    },
    signedInSessions: sessions!.map((row) => ({ createdAt: date(row.created_at), expiresAt: date(row.expires_at) })),
    emailedLinks: links!.map((row) => ({ kind: row.kind, createdAt: date(row.created_at), expiresAt: date(row.expires_at), usedAt: date(row.used_at) })),
    credits: {
      balance: free + held,
      held,
      entries: ledger!.map((row) => ({ at: date(row.created_at), credits: row.delta, kind: row.kind, jobId: row.job_id, reason: row.reason })),
    },
    // Card details and invoices are with Dodo Payments, the seller; they are not here.
    checkouts: checkouts!.map((row) => ({ at: date(row.created_at), credits: row.credits, priceCents: row.price_cents, currency: row.currency })),
    payments: payments!.map((row) => ({
      id: row.id,
      at: date(row.created_at),
      credits: row.credits,
      paidCents: row.total_cents,
      refundedCents: row.refunded_cents,
      currency: row.currency,
    })),
    edits: edits!.map((row) => ({
      id: row.id,
      jobId: row.job_id,
      clip: row.clip,
      rev: row.rev,
      updatedAt: date(row.updated_at),
      document: row.doc === null ? undefined : parsed(row.doc),
      // A change the AI suggested that was never applied.
      aiSuggestion: row.suggestion_json === null ? undefined : parsed(row.suggestion_json),
      // The opening lines, titles and thumbnail words suggested for the clip.
      suggestedHooks: row.hooks_json === null ? undefined : parsed(row.hooks_json),
      steps: editSteps!
        .filter((step) => step.edit_id === row.id)
        .map((step) => ({ by: step.by, label: step.label, undone: Boolean(step.undone), at: date(step.created_at) })),
    })),
    // The logo itself is among the files.
    brandKit: brand!.map((row) => ({
      colours: JSON.parse(row.colours_json as string) as unknown,
      font: row.font,
      logo: row.logo_type === null ? null : { type: row.logo_type, width: row.logo_width, height: row.logo_height, bytes: row.logo_bytes },
      updatedAt: date(row.updated_at),
    }))[0],
    templates: templates!.map((row) => ({
      name: row.name,
      style: parsed(row.style_json),
      isDefault: Boolean(row.is_default),
      createdAt: date(row.created_at),
      updatedAt: date(row.updated_at),
    })),
    // The videos themselves are among the files.
    broll: broll!.map((row) => ({
      asset: row.asset,
      status: row.status,
      source: row.source,
      page: row.page,
      author: row.author,
      bytes: row.bytes,
      durationSeconds: row.duration,
      createdAt: date(row.created_at),
    })),
    connectedAccounts: social!.map((row) => ({ platform: row.platform, id: row.external_id, name: row.name, connectedAt: date(row.created_at) })),
    posts: posts!.map((row) => {
      const options = parsed(row.options_json);
      return {
        platform: row.platform,
        jobId: row.job_id,
        clip: row.clip,
        title: row.title,
        text: row.text,
        hashtags: options.hashtags,
        privacy: options.privacy,
        state: row.state,
        postAt: date(row.post_at),
        url: row.url,
        createdAt: date(row.created_at),
      };
    }),
    uploads: uploads!.map((row) => ({
      id: row.id,
      name: row.name,
      bytes: row.size,
      type: row.type,
      status: row.status,
      durationSeconds: row.duration_seconds,
      createdAt: date(row.created_at),
    })),
    jobs: jobs!.map((row) => {
      const source = parsed(row.source_json);
      return {
        id: row.id,
        status: row.status,
        source: {
          type: source.type,
          url: source.url,
          file: typeof source.key === "string" ? source.key.slice(prefix.length) : undefined,
          // A video joined from several uploads: which.
          files: Array.isArray(source.takes) ? source.takes.map((key) => String(key).slice(prefix.length)) : undefined,
          title: source.title,
        },
        // What the AI was asked to change (a job of the editor).
        instruction: (source.ai as { instruction?: unknown } | undefined)?.instruction,
        // What was typed for a faceless video's script.
        idea: (source.faceless as { idea?: unknown } | undefined)?.idea,
        // "Edit my video": how it was asked to be cut.
        kind: row.kind,
        autoEdit: source.auto,
        options: parsed(row.options_json),
        template: (source.template as { name?: unknown } | undefined)?.name,
        errorCode: parsed(row.error_json).code ?? null,
        estimatedCredits: row.estimate_credits,
        createdAt: date(row.created_at),
        startedAt: date(row.started_at),
        finishedAt: date(row.finished_at),
        lastOpenedAt: date(row.seen_at),
        filesDeletedAt: date(row.purged_at),
        clips: clips!.filter((clip) => clip.job_id === row.id).map((clip) => ({ n: clip.n, title: clip.title, seconds: clip.seconds })),
      };
    }),
    activity: activity!.map((row) => ({ at: date(row.at), action: row.action })),
    // Videos that could not be read lately, by a hash of which.
    unreadVideos: unread!.map((row) => ({ videoHash: row.video, at: date(row.at) })),
    files: await listFiles(env, prefix),
  };
  await audit(env, "data_export", user.id);
  return json(body, 200, { "content-disposition": 'attachment; filename="clipkit-data.json"' });
}
