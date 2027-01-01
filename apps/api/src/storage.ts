// Presigned links to the bucket. The R2 binding cannot make them, so they are signed with R2's S3 keys (aws4fetch).
// A link is a password while it lasts: never logged, never stored.
import { AwsClient } from "aws4fetch";
import { now, type Env } from "./env";

const DOWNLOAD_SECONDS = 3600;

async function presign(env: Env, method: string, key: string, query: Record<string, string>, headers: Record<string, string>, datetime?: string): Promise<string> {
  const client = new AwsClient({ accessKeyId: env.R2_ACCESS_KEY_ID, secretAccessKey: env.R2_SECRET_ACCESS_KEY, service: "s3", region: "auto" });
  const path = key.split("/").map(encodeURIComponent).join("/");
  const url = new URL(`${env.R2_S3_ENDPOINT.replace(/\/$/, "")}/${env.R2_BUCKET_NAME}/${path}`);
  for (const [name, value] of Object.entries(query)) url.searchParams.set(name, value);
  const signed = await client.sign(url.toString(), { method, headers, aws: { signQuery: true, allHeaders: true, datetime } });
  return signed.url;
}

/** Where the browser PUTs one part. The part's exact size is signed, so it cannot send more than it declared. */
export function partUrl(env: Env, key: string, r2UploadId: string, part: number, length: number, seconds: number): Promise<string> {
  const query = { partNumber: String(part), uploadId: r2UploadId, "X-Amz-Expires": String(seconds) };
  return presign(env, "PUT", key, query, { "content-length": String(length) });
}

/** Where the browser PUTs one small file whole: its type and exact size are signed. */
export function putUrl(env: Env, key: string, type: string, length: number, seconds: number): Promise<string> {
  return presign(env, "PUT", key, { "X-Amz-Expires": String(seconds) }, { "content-length": String(length), "content-type": type });
}

/**
 * A link to watch a file, or (with `saveAs`) to save it. Signed as of the last half hour, so that the link stays the
 * same between two polls and a playing video is not loaded again; it works for 30 to 60 minutes.
 */
export function downloadUrl(env: Env, key: string, saveAs?: string): Promise<string> {
  const signedAt = new Date((now() - (now() % 1800)) * 1000).toISOString().replace(/[-:]|\.\d{3}/g, "");
  const query: Record<string, string> = { "X-Amz-Expires": String(DOWNLOAD_SECONDS) };
  if (saveAs) query["response-content-disposition"] = `attachment; filename="${saveAs}"`;
  return presign(env, "GET", key, query, {}, signedAt);
}
