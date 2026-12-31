// Once a day: the database, as SQL, gzipped and encrypted to a public key (age), into a bucket of its own. The private
// key is not here or anywhere in Cloudflare, so what is stored cannot be read with the account alone. Restoring:
// ../RESTORE.md. The bucket keeps each copy 30 days (lock and lifecycle rules, ../backup-*.json).
import { Encrypter } from "age-encryption";
import { dump } from "./dump";

export interface Env {
  DB: D1Database;
  BACKUPS: R2Bucket;
  /** `age1...`, from `node keygen.mjs`. */
  BACKUP_AGE_RECIPIENT: string;
}

/** R2 takes a multipart upload in parts of one size, the last one smaller. */
const PART = 8 * 1024 * 1024;

export const keyFor = (at: Date) => `d1/clipkit-${at.toISOString().slice(0, 10)}.sql.gz.age`;

function streamOf(lines: AsyncGenerator<string>): ReadableStream<Uint8Array> {
  const encoder = new TextEncoder();
  return new ReadableStream({
    async pull(controller) {
      const { done, value } = await lines.next();
      if (done) controller.close();
      else controller.enqueue(encoder.encode(value));
    },
  });
}

/** Writes a stream of unknown length: in one piece when small, else as a multipart upload. Gives its size. */
async function store(bucket: R2Bucket, key: string, stream: ReadableStream<Uint8Array>): Promise<number> {
  const reader = stream.getReader();
  const buffer = new Uint8Array(PART);
  let filled = 0;
  let size = 0;
  let upload: R2MultipartUpload | null = null;
  const parts: R2UploadedPart[] = [];
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      size += value.byteLength;
      for (let at = 0; at < value.byteLength; ) {
        const take = Math.min(PART - filled, value.byteLength - at);
        buffer.set(value.subarray(at, at + take), filled);
        filled += take;
        at += take;
        if (filled === PART) {
          upload ??= await bucket.createMultipartUpload(key);
          parts.push(await upload.uploadPart(parts.length + 1, buffer.slice()));
          filled = 0;
        }
      }
    }
    if (!upload) {
      await bucket.put(key, buffer.slice(0, filled));
      return size;
    }
    if (filled) parts.push(await upload.uploadPart(parts.length + 1, buffer.slice(0, filled)));
    await upload.complete(parts);
    return size;
  } catch (error) {
    await upload?.abort();
    throw error;
  }
}

export async function backup(env: Env, at = new Date()): Promise<void> {
  if (!env.BACKUP_AGE_RECIPIENT?.startsWith("age1")) throw new Error("BACKUP_AGE_RECIPIENT is not set: no backup is made");
  const key = keyFor(at);
  // One a day; an existing copy is locked anyway.
  if (await env.BACKUPS.head(key)) return console.log("backup", JSON.stringify({ key, already: true }));
  const counts: Record<string, number> = {};
  const encrypter = new Encrypter();
  encrypter.addRecipient(env.BACKUP_AGE_RECIPIENT);
  const packed = streamOf(dump(env.DB, counts)).pipeThrough(new CompressionStream("gzip"));
  const bytes = await store(env.BACKUPS, key, await encrypter.encrypt(packed as ReadableStream<Uint8Array>));
  console.log("backup", JSON.stringify({ key, bytes, rows: counts }));
}

export default {
  // A failure shows as a failed run of this Worker (set a notification on its errors).
  async scheduled(_controller, env) {
    await backup(env);
  },
  async fetch() {
    return new Response("not found", { status: 404 });
  },
} satisfies ExportedHandler<Env>;
