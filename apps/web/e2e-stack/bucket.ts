// What is in the local bucket, asked of its S3 endpoint with wrangler's made-up keys (apps/api/wrangler.toml, local_dev).
// The request is signed by hand (SigV4), so that the website needs no S3 library for a test.
import { createHash, createHmac } from "node:crypto";

const KEY = "local-access-key-id";
const SECRET = "local-secret-access-key";
const BUCKET = "clipkit-files";

const hash = (text: string) => createHash("sha256").update(text).digest("hex");
const hmac = (key: string | Buffer, text: string) => createHmac("sha256", key).update(text).digest();

/** Every key under `prefix` (at most 1000, far more than a test makes). */
export async function list(endpoint: string, prefix: string): Promise<string[]> {
  const url = new URL(`${endpoint}/${BUCKET}`);
  const query = `list-type=2&prefix=${encodeURIComponent(prefix)}`;
  const stamp = new Date().toISOString().replace(/[-:]|\.\d{3}/g, "");
  const scope = `${stamp.slice(0, 8)}/auto/s3/aws4_request`;
  const empty = hash("");
  const headers = `host:${url.host}\nx-amz-content-sha256:${empty}\nx-amz-date:${stamp}\n`;
  const signed = "host;x-amz-content-sha256;x-amz-date";
  const canonical = ["GET", url.pathname, query, headers, signed, empty].join("\n");
  const key = [stamp.slice(0, 8), "auto", "s3", "aws4_request"].reduce<string | Buffer>(hmac, `AWS4${SECRET}`);
  const signature = hmac(key, ["AWS4-HMAC-SHA256", stamp, scope, hash(canonical)].join("\n")).toString("hex");
  const answer = await fetch(`${url.href}?${query}`, {
    headers: {
      authorization: `AWS4-HMAC-SHA256 Credential=${KEY}/${scope}, SignedHeaders=${signed}, Signature=${signature}`,
      "x-amz-content-sha256": empty,
      "x-amz-date": stamp,
    },
  });
  if (!answer.ok) throw new Error(`list: ${answer.status} ${await answer.text()}`);
  return [...(await answer.text()).matchAll(/<Key>([^<]*)<\/Key>/g)].map((found) => found[1]!);
}
