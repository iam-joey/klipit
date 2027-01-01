// Saved templates: a name and a style (packages/editdoc/src/style.ts). The one marked default is put on the clips of
// videos made from then on, when they are first opened in the editor (docs/phase2-editing.md, "Templates and brand kit").
import { parseStyle, type TemplateStyle } from "../../../packages/editdoc/src/index.ts";
import { randomHex } from "./crypto";
import { editorOn } from "./edits";
import { now, type Env } from "./env";
import { badInput, json, notFound, Problem, readJson, text, type Context } from "./http";
import { limit } from "./ratelimit";
import { requireUser } from "./session";

export const MOST_TEMPLATES = 20;
const MOST_NAME = 40;

export interface Template {
  name: string;
  style: TemplateStyle;
}

interface Row {
  id: string;
  name: string;
  style_json: string;
  is_default: number;
  updated_at: number;
}

const COLUMNS = "id, name, style_json, is_default, updated_at";
const shown = (row: Row) => ({ id: row.id, name: row.name, style: JSON.parse(row.style_json) as TemplateStyle, isDefault: row.is_default === 1 });

async function person(context: Context): Promise<string> {
  const user = await requireUser(context);
  editorOn(context.env);
  return user.id;
}

/** What a new video of this person's takes with it; null when nothing is marked. */
export async function defaultTemplate(env: Env, userId: string): Promise<Template | null> {
  const row = await env.DB.prepare(`SELECT ${COLUMNS} FROM templates WHERE user_id = ?1 AND is_default = 1`).bind(userId).first<Row>();
  return row ? { name: row.name, style: shown(row).style } : null;
}

async function list(env: Env, userId: string): Promise<Response> {
  const { results } = await env.DB.prepare(`SELECT ${COLUMNS} FROM templates WHERE user_id = ?1 ORDER BY created_at, rowid`).bind(userId).all<Row>();
  return json({ templates: results.map(shown), limit: MOST_TEMPLATES });
}

function named(value: unknown): string {
  const name = text(value).replace(/[\p{Cc}\p{Cf}\s]+/gu, " ").trim();
  if (!name || [...name].length > MOST_NAME) throw badInput(`Give the template a name of at most ${MOST_NAME} characters.`);
  return name;
}

function styled(value: unknown): string {
  const parsed = parseStyle(value);
  if (!parsed.ok) throw new Problem(400, "bad_input", "Those are not settings a template can hold.", null, { errors: parsed.errors });
  return JSON.stringify(parsed.style);
}

/** Marks one as the default, or none of the person's when `on` is false and it was. */
async function mark(env: Env, userId: string, id: string, on: boolean): Promise<void> {
  const set = env.DB.prepare("UPDATE templates SET is_default = ?3 WHERE id = ?1 AND user_id = ?2").bind(id, userId, on ? 1 : 0);
  const others = env.DB.prepare("UPDATE templates SET is_default = 0 WHERE user_id = ?2 AND id <> ?1 AND is_default = 1").bind(id, userId);
  await env.DB.batch(on ? [others, set] : [set]);
}

/** `GET /api/templates` */
export async function listTemplates(context: Context): Promise<Response> {
  return list(context.env, await person(context));
}

/** `POST /api/templates {name, style, isDefault?}` */
export async function createTemplate(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request } = context;
  const body = await readJson(request);
  const name = named(body.name);
  await limit(env.DB, `templates:write:${userId}`, 200, 60 * 60);
  const style = styled(body.style);
  const id = randomHex(16);
  // Counted inside the statement, so that requests at once cannot pass the limit together.
  const made = await env.DB.prepare(
    `INSERT INTO templates (id, user_id, name, style_json, created_at, updated_at)
     SELECT ?1, ?2, ?3, ?4, ?5, ?5 WHERE (SELECT COUNT(*) FROM templates WHERE user_id = ?2) < ${MOST_TEMPLATES}`,
  )
    .bind(id, userId, name, style, now())
    .run();
  if (!made.meta.changes) throw new Problem(409, "templates_full", `You can keep ${MOST_TEMPLATES} templates.`, "Delete one first.");
  if (body.isDefault === true) await mark(env, userId, id, true);
  return list(env, userId);
}

/** `PATCH /api/templates/:id {name?, style?, isDefault?}` */
export async function updateTemplate(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request, params } = context;
  const body = await readJson(request);
  const name = body.name === undefined ? null : named(body.name);
  const style = body.style === undefined ? null : styled(body.style);
  await limit(env.DB, `templates:write:${userId}`, 200, 60 * 60);
  const found = await env.DB.prepare("UPDATE templates SET name = COALESCE(?3, name), style_json = COALESCE(?4, style_json), updated_at = ?5 WHERE id = ?1 AND user_id = ?2")
    .bind(params.id!, userId, name, style, now())
    .run();
  if (!found.meta.changes) throw notFound();
  if (typeof body.isDefault === "boolean") await mark(env, userId, params.id!, body.isDefault);
  return list(env, userId);
}

/** `DELETE /api/templates/:id` */
export async function deleteTemplate(context: Context): Promise<Response> {
  const userId = await person(context);
  const gone = await context.env.DB.prepare("DELETE FROM templates WHERE id = ?1 AND user_id = ?2").bind(context.params.id!, userId).run();
  if (!gone.meta.changes) throw notFound();
  return list(context.env, userId);
}
