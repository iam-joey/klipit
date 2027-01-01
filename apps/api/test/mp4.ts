// The least of an MP4 that says what a video is, for tests: no picture is in it.
const u32 = (...values: number[]) => {
  const out = new Uint8Array(values.length * 4);
  values.forEach((value, at) => new DataView(out.buffer).setUint32(at * 4, value >>> 0));
  return out;
};
const joined = (parts: Uint8Array[]) => {
  const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
};
const text = (value: string) => new TextEncoder().encode(value);
const box = (type: string, ...parts: Uint8Array[]) => {
  const body = joined(parts);
  return joined([u32(body.length + 8), text(type), body]);
};

export function mp4({ width = 1080, height = 1920, seconds = 6, fps = 30, turned = false, sound = false, note = "" } = {}): Uint8Array {
  const one = 65536;
  const matrix = turned ? u32(0, one, 0, -one, 0, 0, 0, 0, 1 << 30) : u32(one, 0, 0, 0, one, 0, 0, 0, 1 << 30);
  const [w, h] = turned ? [height, width] : [width, height];
  const clock = (scale: number) => u32(0, 0, 0, scale, Math.round(seconds * scale), 0);
  const samples = Math.round(seconds * fps);
  const trak = box(
    "trak",
    box("tkhd", u32(0, 0, 0, 1, 0, 0, 0, 0, 0, 0), matrix, u32(w * one, h * one)),
    box("mdia", box("mdhd", clock(30_000)), box("hdlr", u32(0, 0), text(sound ? "soun" : "vide"), u32(0, 0, 0)), box("minf", box("stbl", box("stts", u32(0, 1, samples, Math.round(30_000 / fps)))))),
  );
  // The description after the data, where phones put it.
  return joined([box("ftyp", text("isom"), u32(0), text("isom")), box("mdat", text(`not a picture ${note}`)), box("moov", box("mvhd", clock(1000)), trak)]);
}

export async function sha256(bytes: Uint8Array): Promise<string> {
  return [...new Uint8Array(await crypto.subtle.digest("SHA-256", bytes))].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}
