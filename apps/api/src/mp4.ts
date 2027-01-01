// What an MP4 or MOV says of its video, read from the bucket a few ranges at a time: the Worker has no ffprobe. It only
// has to tell a usable video from anything else; the engine reads the file for real.
import type { Env } from "./env";

export interface VideoInfo {
  bytes: number;
  width: number;
  height: number;
  duration: number;
  fps: number;
}

/** The longest and largest a video may be, as the engine has it (`crates/engine/src/broll/fetch.rs`). */
const MOST_SECONDS = 600;
const SIDES = { least: 16, most: 4096 };
const MOST_MOOV = 8 * 1024 * 1024;
const MOST_BOXES = 64;

interface Box {
  type: string;
  body: DataView;
}

const ascii = (view: DataView, at: number) => String.fromCharCode(view.getUint8(at), view.getUint8(at + 1), view.getUint8(at + 2), view.getUint8(at + 3));
const long = (view: DataView, at: number) => view.getUint32(at) * 2 ** 32 + view.getUint32(at + 4);

/** The boxes inside `view`; a box that says more than there is ends the list. */
function boxes(view: DataView): Box[] {
  const found: Box[] = [];
  let at = 0;
  while (at + 8 <= view.byteLength && found.length < 1000) {
    let size = view.getUint32(at);
    let head = 8;
    if (size === 1 && at + 16 <= view.byteLength) [size, head] = [long(view, at + 8), 16];
    else if (size === 0) size = view.byteLength - at;
    if (size < head || at + size > view.byteLength) break;
    found.push({ type: ascii(view, at + 4), body: new DataView(view.buffer, view.byteOffset + at + head, size - head) });
    at += size;
  }
  return found;
}

const inside = (view: DataView | undefined, type: string): DataView | undefined => (view ? boxes(view).find((box) => box.type === type)?.body : undefined);

/** Timescale and duration of `mvhd` or `mdhd`, which are laid out alike. */
function clock(view: DataView): { scale: number; duration: number } {
  const wide = view.getUint8(0) === 1;
  return wide ? { scale: view.getUint32(20), duration: long(view, 24) } : { scale: view.getUint32(12), duration: view.getUint32(16) };
}

/** The video track of `moov`, when there is one. */
function video(moov: DataView): Omit<VideoInfo, "bytes"> | null {
  for (const trak of boxes(moov).filter((box) => box.type === "trak")) {
    const media = inside(trak.body, "mdia");
    const handler = inside(media, "hdlr");
    if (!handler || ascii(handler, 8) !== "vide") continue;
    const head = inside(trak.body, "tkhd");
    const time = inside(media, "mdhd");
    if (!head || !time) return null;
    const matrix = head.getUint8(0) === 1 ? 52 : 40;
    // Turned a quarter: the picture is as wide as the track is high.
    const turned = head.getUint32(matrix) === 0 && head.getUint32(matrix + 16) === 0;
    let [width, height] = [head.getUint32(matrix + 36) / 65536, head.getUint32(matrix + 40) / 65536].map(Math.round) as [number, number];
    if (turned) [width, height] = [height, width];
    const { scale, duration } = clock(time);
    let seconds = duration / scale;
    const movie = inside(moov, "mvhd");
    if (!(seconds > 0) && movie) seconds = clock(movie).duration / clock(movie).scale;
    const times = inside(inside(inside(media, "minf"), "stbl"), "stts");
    let [samples, ticks] = [0, 0];
    for (let n = 0, at = 8; times && n < times.getUint32(4) && at + 8 <= times.byteLength; n++, at += 8) {
      samples += times.getUint32(at);
      ticks += times.getUint32(at) * times.getUint32(at + 4);
    }
    // A file written in fragments lists no samples here.
    const fps = ticks > 0 ? Math.round((samples * scale * 1000) / ticks) / 1000 : 30;
    return { width, height, duration: Math.round(seconds * 1000) / 1000, fps };
  }
  return null;
}

async function part(env: Env, key: string, offset: number, length: number): Promise<DataView | null> {
  const object = await env.FILES.get(key, { range: { offset, length } });
  if (!object) return null;
  const bytes = await object.arrayBuffer();
  return new DataView(bytes);
}

/** The video at `key`; null when it is not there or is not an MP4 or MOV video that can be used. */
export async function probeVideoFile(env: Env, key: string): Promise<VideoInfo | null> {
  const bytes = (await env.FILES.head(key))?.size ?? 0;
  try {
    let at = 0;
    for (let n = 0; n < MOST_BOXES && at + 8 <= bytes; n++) {
      const head = await part(env, key, at, Math.min(16, bytes - at));
      if (!head) return null;
      let size = head.getUint32(0);
      let start = 8;
      if (size === 1 && head.byteLength >= 16) [size, start] = [long(head, 8), 16];
      else if (size === 0) size = bytes - at;
      const type = ascii(head, 4);
      // Nothing is taken for a video that does not begin as one.
      if ((n === 0 && type !== "ftyp") || size < start || at + size > bytes) return null;
      if (type === "moov") {
        // (An empty one too: the store refuses to be asked for no bytes.)
        if (size > MOST_MOOV || size === start) return null;
        const moov = await part(env, key, at + start, size - start);
        const found = moov && video(moov);
        if (!found) return null;
        const side = (value: number) => value >= SIDES.least && value <= SIDES.most;
        const usable = side(found.width) && side(found.height) && found.duration > 0 && found.duration <= MOST_SECONDS && found.fps >= 1 && found.fps <= 240;
        return usable ? { bytes, ...found } : null;
      }
      at += size;
    }
  } catch (error) {
    // A box that says it is longer than it is: not a video we read.
    if (!(error instanceof RangeError)) throw error;
  }
  return null;
}
