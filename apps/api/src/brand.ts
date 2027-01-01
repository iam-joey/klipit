// The brand kit: a logo, a few colours and a font of ours (docs/phase2-editing.md, "Templates and brand kit"). The logo
// goes from the browser to a place of its own in the bucket, is looked at there (picture.ts), and only what was looked at
// is kept, under a name no upload link reaches.
import fonts from "../../../packages/captions/fonts/fonts.json";
import { logoPatch, type LogoPlace } from "../../../packages/editdoc/src/index.ts";
import { randomHex } from "./crypto";
import { change, commit, editorOn } from "./edits";
import { now, type Env } from "./env";
import { badInput, json, Problem, readJson, text, type Context } from "./http";
import { EXTENSIONS, LOGO_SIDES, MOST_LOGO_BYTES, probePicture, type PictureType } from "./picture";
import { attempt, limit } from "./ratelimit";
import { requireUser } from "./session";
import { downloadUrl, putUrl } from "./storage";

/** The fonts that come with Clipkit; a person cannot bring their own. */
export const FONTS = Object.keys(fonts);
const MOST_COLOURS = 4;
const LOGOS_A_DAY = 10;
const UPLOAD_SECONDS = 10 * 60;
const DAY = 24 * 60 * 60;

/** The one place an upload of this person's lands: a link used again only writes over it. */
const uploadKey = (userId: string) => `u/${userId}/brand/upload`;

interface Kit {
  colours_json: string;
  font: string | null;
  logo_key: string | null;
  logo_type: PictureType | null;
  logo_width: number | null;
  logo_height: number | null;
  logo_bytes: number | null;
  pending_type: PictureType | null;
  pending_size: number | null;
}

const find = (env: Env, userId: string) => env.DB.prepare("SELECT * FROM brand_kits WHERE user_id = ?1").bind(userId).first<Kit>();
const ensure = (env: Env, userId: string) =>
  env.DB.prepare("INSERT INTO brand_kits (user_id, updated_at) VALUES (?1, ?2) ON CONFLICT(user_id) DO NOTHING").bind(userId, now()).run();

async function view(env: Env, userId: string): Promise<Response> {
  const kit = await find(env, userId);
  return json({
    colours: kit ? (JSON.parse(kit.colours_json) as string[]) : [],
    font: kit?.font ?? null,
    fonts: FONTS,
    logo: kit?.logo_key
      ? { url: await downloadUrl(env, kit.logo_key), type: kit.logo_type, width: kit.logo_width, height: kit.logo_height, bytes: kit.logo_bytes }
      : null,
  });
}

/** The signed-in person, on a website with an editor. */
async function person(context: Context): Promise<string> {
  const user = await requireUser(context);
  editorOn(context.env);
  return user.id;
}

/** `GET /api/brand` */
export async function getBrand(context: Context): Promise<Response> {
  return view(context.env, await person(context));
}

/** `PATCH /api/brand {colours?, font?}`; `font: null` takes it away. */
export async function setBrand(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request } = context;
  const body = await readJson(request);
  const { colours, font } = body;
  if (colours !== undefined && (!Array.isArray(colours) || colours.length > MOST_COLOURS || !colours.every((colour) => typeof colour === "string" && /^#[0-9a-fA-F]{6}$/.test(colour)))) {
    throw badInput(`Give at most ${MOST_COLOURS} colours, each like #ff8800.`);
  }
  if (font !== undefined && font !== null && !FONTS.includes(font as string)) throw badInput("Choose one of Clipkit's fonts.");
  await limit(env.DB, `brand:write:${userId}`, 200, 60 * 60);
  await ensure(env, userId);
  const list = colours === undefined ? null : JSON.stringify([...new Set((colours as string[]).map((colour) => colour.toLowerCase()))]);
  await env.DB.prepare(
    "UPDATE brand_kits SET colours_json = COALESCE(?2, colours_json), font = CASE WHEN ?3 THEN ?4 ELSE font END, updated_at = ?5 WHERE user_id = ?1",
  )
    .bind(userId, list, font === undefined ? 0 : 1, (font as string | null | undefined) ?? null, now())
    .run();
  return view(env, userId);
}

const unusable = () =>
  new Problem(
    400,
    "bad_input",
    "That picture cannot be used.",
    `Choose a PNG, JPEG or WebP picture (not animated), at most ${MOST_LOGO_BYTES / 1024 / 1024} MB and ${LOGO_SIDES.least} to ${LOGO_SIDES.most} pixels on each side.`,
  );

/** `POST /api/brand/logo {type, size}` → `{url, headers}`: where to PUT the file, then `POST /api/brand/logo/complete`. */
export async function uploadLogo(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env, request } = context;
  const body = await readJson(request);
  const type = text(body.type);
  const size = body.size;
  if (!Object.hasOwn(EXTENSIONS, type) || typeof size !== "number" || !Number.isInteger(size) || size <= 0 || size > MOST_LOGO_BYTES) throw unusable();
  if ((await attempt(env.DB, `brand:logo:${userId}`, LOGOS_A_DAY, DAY)) === null) {
    throw new Problem(429, "busy", "You have changed your logo many times today.", "Try again tomorrow.");
  }
  await ensure(env, userId);
  await env.DB.prepare("UPDATE brand_kits SET pending_type = ?2, pending_size = ?3, pending_at = ?4 WHERE user_id = ?1").bind(userId, type, size, now()).run();
  return json({ url: await putUrl(env, uploadKey(userId), type, size, UPLOAD_SECONDS), headers: { "content-type": type } });
}

/** `POST /api/brand/logo/complete`: looks at what arrived and keeps it, or throws it away. */
export async function completeLogo(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env } = context;
  const kit = await find(env, userId);
  const missing = () => new Problem(400, "upload_incomplete", "The upload is not complete.", "Upload the picture again.");
  if (!kit?.pending_type) throw missing();
  const from = uploadKey(userId);
  const object = await env.FILES.get(from);
  if (!object) throw missing();
  let bytes: Uint8Array | null = null;
  if (object.size === kit.pending_size && object.size <= MOST_LOGO_BYTES) bytes = new Uint8Array(await object.arrayBuffer());
  else await object.body.cancel();
  const picture = bytes && probePicture(bytes);
  if (!picture || picture.type !== kit.pending_type) {
    await env.FILES.delete(from);
    throw unusable();
  }
  // What was looked at is what is written: the upload's place can be written to again by its link.
  const key = `u/${userId}/brand/logo-${randomHex(8)}.${EXTENSIONS[picture.type]}`;
  await env.FILES.put(key, bytes!, { httpMetadata: { contentType: picture.type } });
  const kept = await env.DB.prepare(
    `UPDATE brand_kits SET logo_key = ?2, logo_type = ?3, logo_width = ?4, logo_height = ?5, logo_bytes = ?6, pending_type = NULL, pending_size = NULL, updated_at = ?7
     WHERE user_id = ?1 AND pending_type IS NOT NULL`,
  )
    .bind(userId, key, picture.type, picture.width, picture.height, bytes!.length, now())
    .run();
  // (Completed twice at once, or the account deleted meanwhile: nothing names this one.)
  await env.FILES.delete(kept.meta.changes ? [from, ...(kit.logo_key ? [kit.logo_key] : [])] : [key]);
  return view(env, userId);
}

/** `DELETE /api/brand/logo` */
export async function removeLogo(context: Context): Promise<Response> {
  const userId = await person(context);
  const { env } = context;
  const kit = await find(env, userId);
  await env.DB.prepare(
    "UPDATE brand_kits SET logo_key = NULL, logo_type = NULL, logo_width = NULL, logo_height = NULL, logo_bytes = NULL, pending_type = NULL, pending_size = NULL, updated_at = ?2 WHERE user_id = ?1",
  )
    .bind(userId, now())
    .run();
  await env.FILES.delete([uploadKey(userId), ...(kit?.logo_key ? [kit.logo_key] : [])]);
  return view(env, userId);
}

const PLACES: LogoPlace[] = ["top_left", "top_right", "bottom_left", "bottom_right", "bottom_centre"];

/**
 * `POST /api/edits/:id/logo {rev, place?, size?, opacity?}` puts the person's logo on the whole video, or moves the one
 * there is; taking it off is a PATCH. The file is the one that was looked at and kept, never one a request names.
 */
export async function addLogo(context: Context): Promise<Response> {
  const { userId, edit, body, doc } = await change(context);
  const { env } = context;
  const { place, size, opacity } = body;
  const number = (value: unknown) => value === undefined || (typeof value === "number" && Number.isFinite(value));
  if ((place !== undefined && !PLACES.includes(place as LogoPlace)) || !number(size) || !number(opacity)) {
    throw badInput(`Give a place (${PLACES.join(", ")}), and size and opacity as numbers.`);
  }
  const kit = await find(env, userId);
  if (!kit?.logo_key || !kit.logo_width || !kit.logo_height) throw new Problem(409, "no_logo", "You have no logo yet.", "Add your logo first.");
  const patch = logoPatch(doc, { width: kit.logo_width, height: kit.logo_height }, { place: place as LogoPlace | undefined, size: size as number | undefined, opacity: opacity as number | undefined });
  return commit(env, userId, edit, doc, patch, "person", "Logo added");
}

/** For the cron: what was uploaded and not kept goes after a day, when its link has long run out. */
export async function sweepLogoUploads(env: Env): Promise<void> {
  const before = now() - DAY;
  const { results } = await env.DB.prepare("SELECT user_id FROM brand_kits WHERE pending_at < ?1 LIMIT 100").bind(before).all<{ user_id: string }>();
  for (const { user_id } of results) {
    await env.FILES.delete(uploadKey(user_id));
    await env.DB.prepare("UPDATE brand_kits SET pending_type = NULL, pending_size = NULL, pending_at = NULL WHERE user_id = ?1 AND pending_at < ?2")
      .bind(user_id, before)
      .run();
  }
}
