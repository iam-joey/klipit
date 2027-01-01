import { randomBytes, scrypt, timingSafeEqual } from "node:crypto";

export const randomHex = (bytes: number): string => randomBytes(bytes).toString("hex");

const encoder = new TextEncoder();

export async function sha256Hex(value: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", encoder.encode(value));
  return Buffer.from(digest).toString("hex");
}

// scrypt, one of OWASP's settings that fits a Worker (docs/integrations/cloudflare.md says why).
const N = 2 ** 14;
const R = 8;
const P = 5;
const KEY_BYTES = 32;

function derive(password: string, salt: Buffer, n: number, r: number, p: number): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    scrypt(password, salt, KEY_BYTES, { N: n, r, p, maxmem: 64 * 1024 * 1024 }, (error, key) => (error ? reject(error) : resolve(key)));
  });
}

/** `scrypt$N$r$p$salt$hash`: the settings travel with each hash, so they can be raised later. */
export async function hashPassword(password: string): Promise<string> {
  const salt = randomBytes(16);
  const key = await derive(password, salt, N, R, P);
  return ["scrypt", N, R, P, salt.toString("base64url"), key.toString("base64url")].join("$");
}

export async function verifyPassword(password: string, stored: string): Promise<boolean> {
  const [name, n, r, p, salt, hash] = stored.split("$");
  if (name !== "scrypt" || !salt || !hash) return false;
  const expected = Buffer.from(hash, "base64url");
  const key = await derive(password, Buffer.from(salt, "base64url"), Number(n), Number(r), Number(p));
  return key.length === expected.length && timingSafeEqual(key, expected);
}

/** Whether two secrets are the same, in a time that tells nothing about either. */
export async function sameSecret(a: string, b: string): Promise<boolean> {
  return timingSafeEqual(Buffer.from(await sha256Hex(a)), Buffer.from(await sha256Hex(b)));
}

async function hmacKey(secret: string, usage: "sign" | "verify"): Promise<CryptoKey> {
  return crypto.subtle.importKey("raw", encoder.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, [usage]);
}

export async function hmacHex(secret: string, body: string): Promise<string> {
  const signature = await crypto.subtle.sign("HMAC", await hmacKey(secret, "sign"), encoder.encode(body));
  return Buffer.from(signature).toString("hex");
}

/** Whether `hex` is the HMAC-SHA256 of `body`; compared in constant time. */
export async function hmacMatches(secret: string, body: Uint8Array, hex: string): Promise<boolean> {
  if (!secret || !/^[0-9a-f]{64}$/.test(hex)) return false;
  return crypto.subtle.verify("HMAC", await hmacKey(secret, "verify"), Buffer.from(hex, "hex"), body);
}

// Encryption of what is kept at rest and must be read again (the posting tokens): AES-256-GCM under a secret of ours.
// `bound` names the row, so that what is sealed for one cannot be opened as another's.

async function sealingKey(secret: string): Promise<CryptoKey> {
  return crypto.subtle.importKey("raw", await crypto.subtle.digest("SHA-256", encoder.encode(secret)), "AES-GCM", false, ["encrypt", "decrypt"]);
}

export async function seal(secret: string, bound: string, value: string): Promise<string> {
  const iv = randomBytes(12);
  const sealed = await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: encoder.encode(bound) }, await sealingKey(secret), encoder.encode(value));
  return ["v1", iv.toString("base64url"), Buffer.from(sealed).toString("base64url")].join(".");
}

/** Null when it was not sealed by this secret for this row. */
export async function unseal(secret: string, bound: string, sealed: string): Promise<string | null> {
  const [version, iv, body] = sealed.split(".");
  if (version !== "v1" || !iv || !body) return null;
  try {
    const opened = await crypto.subtle.decrypt(
      { name: "AES-GCM", iv: Buffer.from(iv, "base64url"), additionalData: encoder.encode(bound) },
      await sealingKey(secret),
      Buffer.from(body, "base64url"),
    );
    return new TextDecoder().decode(opened);
  } catch {
    return null;
  }
}
