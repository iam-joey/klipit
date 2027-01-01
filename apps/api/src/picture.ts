// What a file that is offered as a logo really is, read from its bytes: PNG, JPEG or WebP, and its size in pixels. Only
// still pictures of those three, whole and with nothing after their end, pass; anything else (SVG, GIF, an animation, a
// file that is also something else) is null. Nothing is decoded here: the engine draws the picture only after writing it
// anew (docs/phase2-editing.md, "Templates and brand kit").

export type PictureType = "image/png" | "image/jpeg" | "image/webp";
export interface Picture {
  type: PictureType;
  width: number;
  height: number;
}

export const EXTENSIONS: Record<PictureType, string> = { "image/png": "png", "image/jpeg": "jpg", "image/webp": "webp" };
export const MOST_LOGO_BYTES = 2 * 1024 * 1024;
export const LOGO_SIDES = { least: 16, most: 4096 };

const tag = (bytes: Uint8Array, at: number, length = 4) => String.fromCharCode(...bytes.subarray(at, at + length));

function png(bytes: Uint8Array, view: DataView): Picture | null {
  if (![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a].every((byte, at) => bytes[at] === byte)) return null;
  let size: { width: number; height: number } | null = null;
  let drawn = false;
  // Chunks: length, name, data, checksum. The first is IHDR, the last IEND.
  for (let at = 8; at + 12 <= bytes.length; ) {
    const length = view.getUint32(at);
    const name = tag(bytes, at + 4);
    const next = at + 12 + length;
    if (next > bytes.length) return null;
    if (at === 8) {
      if (name !== "IHDR" || length !== 13) return null;
      size = { width: view.getUint32(at + 8), height: view.getUint32(at + 12) };
    } else if (name === "acTL" || name === "IHDR") return null;
    if (name === "IDAT") drawn = true;
    if (name === "IEND") return next === bytes.length && drawn && size ? { type: "image/png", ...size } : null;
    at = next;
  }
  return null;
}

function jpeg(bytes: Uint8Array, view: DataView): Picture | null {
  if (bytes[0] !== 0xff || bytes[1] !== 0xd8 || bytes[bytes.length - 2] !== 0xff || bytes[bytes.length - 1] !== 0xd9) return null;
  let size: { width: number; height: number } | null = null;
  // Segments up to the scan: 0xFF, a marker, a length that counts itself.
  for (let at = 2; at + 4 <= bytes.length; ) {
    if (bytes[at] !== 0xff) return null;
    const marker = bytes[at + 1]!;
    if (marker === 0xff) {
      at += 1;
      continue;
    }
    const length = view.getUint16(at + 2);
    if (length < 2 || at + 2 + length > bytes.length) return null;
    // Start of frame: C0 to CF, but not the tables C4, C8 and CC.
    if (marker >= 0xc0 && marker <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(marker)) {
      if (size || length < 8) return null;
      size = { height: view.getUint16(at + 5), width: view.getUint16(at + 7) };
    }
    if (marker === 0xda) return size && endsAtFirstEnd(bytes, view, at + 2 + length) ? { type: "image/jpeg", ...size } : null;
    at += 2 + length;
  }
  return null;
}

/** From the first scan's data on: the first real end marker (FF D9) must be the file's last two bytes, so nothing can
 * hide after the picture. Stuffed bytes (FF 00) and restart markers (FF D0-D7) are part of a scan; other markers between
 * the scans of a progressive picture are walked by their lengths. */
function endsAtFirstEnd(bytes: Uint8Array, view: DataView, from: number): boolean {
  for (let at = from; at + 1 < bytes.length; ) {
    if (bytes[at] !== 0xff) {
      at += 1;
      continue;
    }
    const marker = bytes[at + 1]!;
    if (marker === 0x00 || marker === 0xff || (marker >= 0xd0 && marker <= 0xd7)) {
      at += marker === 0xff ? 1 : 2;
      continue;
    }
    if (marker === 0xd9) return at + 2 === bytes.length;
    if (at + 4 > bytes.length) return false;
    const length = view.getUint16(at + 2);
    if (length < 2 || at + 2 + length > bytes.length) return false;
    at += 2 + length;
  }
  return false;
}

function webp(bytes: Uint8Array, view: DataView): Picture | null {
  if (bytes.length < 30 || tag(bytes, 0) !== "RIFF" || tag(bytes, 8) !== "WEBP") return null;
  if (view.getUint32(4, true) + 8 !== bytes.length) return null;
  const chunk = tag(bytes, 12);
  const u24 = (at: number) => bytes[at]! | (bytes[at + 1]! << 8) | (bytes[at + 2]! << 16);
  const picture = (width: number, height: number): Picture => ({ type: "image/webp", width, height });
  if (chunk === "VP8 ") {
    if (bytes[23] !== 0x9d || bytes[24] !== 0x01 || bytes[25] !== 0x2a) return null;
    return picture(view.getUint16(26, true) & 0x3fff, view.getUint16(28, true) & 0x3fff);
  }
  if (chunk === "VP8L") {
    if (bytes[20] !== 0x2f) return null;
    const bits = view.getUint32(21, true);
    return picture((bits & 0x3fff) + 1, ((bits >>> 14) & 0x3fff) + 1);
  }
  // Extended: a flag says whether it moves.
  if (chunk !== "VP8X" || bytes[20]! & 0x02) return null;
  for (let at = 12; at + 8 <= bytes.length; ) {
    const name = tag(bytes, at);
    if (name === "ANIM" || name === "ANMF") return null;
    const length = view.getUint32(at + 4, true);
    at += 8 + length + (length & 1);
    if (at > bytes.length) return null;
  }
  return picture(u24(24) + 1, u24(27) + 1);
}

export function probePicture(bytes: Uint8Array): Picture | null {
  if (bytes.length < 30 || bytes.length > MOST_LOGO_BYTES) return null;
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const found = png(bytes, view) ?? jpeg(bytes, view) ?? webp(bytes, view);
  const fits = (side: number) => side >= LOGO_SIDES.least && side <= LOGO_SIDES.most;
  return found && fits(found.width) && fits(found.height) ? found : null;
}
