// The stock video services (docs/integrations/broll.md), asked by the API when a person searches by hand. The engine's
// `broll` step asks them itself. A search answer is kept a day, which Pixabay requires. Pixabay's key is in the address,
// so no address and no error of a fetch is ever logged.
import { now, type Env } from "./env";
import { attempt } from "./ratelimit";

export type StockName = "pexels" | "pixabay";

export interface StockFile {
  url: string;
  width: number;
  height: number;
  size: number;
}

export interface StockVideo {
  source: StockName;
  id: number;
  /** Its page on the service and who made it, for the credit. */
  page: string;
  author: string;
  words: string;
  duration: number;
  files: StockFile[];
}

const KEPT_SECONDS = 24 * 60 * 60;
/** The most one stock video may be. */
export const MOST_STOCK_BYTES = 80 * 1024 * 1024;
const MOST_REDIRECTS = 2;
const HOSTS = ["cdn.pixabay.com", "videos.pexels.com", "player.vimeo.com"];
export const HOMES: Record<StockName, string> = { pexels: "https://www.pexels.com/", pixabay: "https://pixabay.com/" };
/** What each service allows (Pixabay 100 a minute; Pexels 200 an hour), with room to spare. */
const RATES: Record<StockName, [number, number]> = { pixabay: [80, 60], pexels: [180, 60 * 60] };

/** What may be sent to a service: up to five words of letters and digits; null when there is nothing. As the engine does. */
export function plainQuery(asked: string): string | null {
  const query = asked.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean).slice(0, 5).join(" ");
  return query && [...query].length <= 50 ? query : null;
}

/** Seen characters only, and not long. */
export const plain = (value: unknown, most: number): string =>
  typeof value === "string" ? [...value.replace(/[\p{Cc}\p{Cf}]+/gu, " ").replace(/\s+/g, " ").trim()].slice(0, most).join("") : "";

/** The page of a video, only when it is one on the service itself. */
export const stockPage = (value: unknown, source: StockName): string => {
  const url = plain(value, 300);
  return url.startsWith(HOMES[source]) ? url : "";
};

const object = (value: unknown): Record<string, unknown> => (typeof value === "object" && value !== null ? (value as Record<string, unknown>) : {});
const list = (value: unknown): unknown[] => (Array.isArray(value) ? value : []);
const side = (value: unknown): value is number => Number.isInteger(value) && (value as number) > 0 && (value as number) <= 16_384;

function file(value: unknown, url: string): StockFile[] {
  const one = object(value);
  const link = one[url];
  if (typeof link !== "string" || !link || !side(one.width) || !side(one.height)) return [];
  return [{ url: link, width: one.width, height: one.height, size: typeof one.size === "number" ? one.size : 0 }];
}

async function ask(env: Env, source: StockName, query: string): Promise<StockVideo[]> {
  const url = new URL(source === "pexels" ? "https://api.pexels.com/v1/videos/search" : "https://pixabay.com/api/videos/");
  const params: Record<string, string> =
    source === "pexels" ? { query, orientation: "portrait", per_page: "15" } : { key: env.PIXABAY_KEY!, q: query, safesearch: "true", per_page: "20" };
  for (const [name, value] of Object.entries(params)) url.searchParams.set(name, value);
  const response = await fetch(url, { headers: source === "pexels" ? { authorization: env.PEXELS_KEY! } : {}, signal: AbortSignal.timeout(20_000) });
  if (!response.ok) {
    await response.body?.cancel();
    throw new Error(`HTTP ${response.status}`);
  }
  const reply = object(await response.json());
  const videos = list(source === "pexels" ? reply.videos : reply.hits).map(object);
  return videos.flatMap((video) => {
    const { id, duration } = video;
    if (!Number.isSafeInteger(id) || (id as number) < 0 || typeof duration !== "number") return [];
    const page = stockPage(source === "pexels" ? video.url : video.pageURL, source);
    const sizes = object(video.videos);
    return [
      {
        source,
        id: id as number,
        page,
        author: plain(source === "pexels" ? object(video.user).name : video.user, 80),
        // The page's address is the only description Pexels gives of a video.
        words: source === "pexels" ? plain(page.replace(`${HOMES.pexels}video/`, "").replace(/[-/]/g, " "), 300) : plain(video.tags, 300),
        duration,
        files:
          source === "pexels"
            ? list(video.video_files).filter((one) => object(one).file_type === "video/mp4").flatMap((one) => file(one, "link"))
            : ["large", "medium", "small", "tiny"].flatMap((size) => file(sizes[size], "url")),
      },
    ];
  });
}

/** The services with a key. */
export const services = (env: Env): StockName[] => [...(env.PEXELS_KEY ? ["pexels" as const] : []), ...(env.PIXABAY_KEY ? ["pixabay" as const] : [])];

async function kept(env: Env, source: StockName, query: string): Promise<StockVideo[] | null> {
  const row = await env.DB.prepare("SELECT found_json FROM stock_searches WHERE source = ?1 AND query = ?2 AND at > ?3")
    .bind(source, query, now() - KEPT_SECONDS)
    .first<{ found_json: string }>();
  return row ? (JSON.parse(row.found_json) as StockVideo[]) : null;
}

/** What the services find for `query`, each asked at most once a day. A service that fails or is busy is passed over. */
export async function searchStock(env: Env, query: string): Promise<StockVideo[]> {
  const found = await Promise.all(
    services(env).map(async (source) => {
      const before = await kept(env, source, query);
      if (before) return before;
      const [most, seconds] = RATES[source];
      if ((await attempt(env.DB, `stock:${source}`, most, seconds)) === null) return [];
      let videos: StockVideo[];
      try {
        videos = await ask(env, source, query);
      } catch {
        console.warn("a stock search failed", source);
        return [];
      }
      await env.DB.prepare(
        "INSERT INTO stock_searches (source, query, found_json, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(source, query) DO UPDATE SET found_json = excluded.found_json, at = excluded.at",
      )
        .bind(source, query, JSON.stringify(videos), now())
        .run();
      return videos;
    }),
  );
  return found.flat();
}

/** A video of a search made in the last day. */
export async function foundVideo(env: Env, source: string, query: string, id: number): Promise<StockVideo | null> {
  if (source !== "pexels" && source !== "pixabay") return null;
  return (await kept(env, source, query))?.find((video) => video.id === id) ?? null;
}

/** Whether `url` is on one of the services' file hosts, written exactly: no user, no port. */
export function permitted(url: string): boolean {
  return url.length <= 2000 && !/[\\\s\p{Cc}]/u.test(url) && HOSTS.some((host) => url.startsWith(`https://${host}/`));
}

const area = (one: StockFile) => one.width * one.height;
const usable = (video: StockVideo) => video.files.filter((one) => permitted(one.url) && one.size <= MOST_STOCK_BYTES);

/** The size to keep for a 1080 by 1920 frame: the smallest that is hardly enlarged, else the one enlarged least. */
export function keptFile(video: StockVideo): StockFile | undefined {
  const enlarged = (one: StockFile) => Math.max(1080 / one.width, 1920 / one.height);
  const fit = usable(video).filter((one) => enlarged(one) <= 2);
  const sharp = fit.filter((one) => enlarged(one) <= 1.25).sort((a, b) => area(a) - area(b))[0];
  return sharp ?? fit.sort((a, b) => enlarged(a) - enlarged(b))[0];
}

/** The smallest size, to look at. */
export const previewFile = (video: StockVideo): StockFile | undefined => usable(video).sort((a, b) => area(a) - area(b))[0];

/**
 * The file itself from the service, redirects only among its file hosts; null when it cannot be had or is not an MP4.
 * `range`: a part of it, as a browser's player asks.
 */
export async function stockDownload(url: string, range?: string): Promise<{ body: ReadableStream; length: number; range: string | null } | null> {
  try {
    for (let hop = 0; hop <= MOST_REDIRECTS && permitted(url); hop++) {
      const response = await fetch(url, { redirect: "manual", headers: range ? { range } : {}, signal: AbortSignal.timeout(120_000) });
      if (response.status >= 300 && response.status < 400) {
        url = response.headers.get("location") ?? "";
        await response.body?.cancel();
        continue;
      }
      const length = Number(response.headers.get("content-length"));
      const type = response.headers.get("content-type")?.split(";")[0];
      const part = range && response.status === 206 ? response.headers.get("content-range") : null;
      if ((response.status === 200 || part) && type === "video/mp4" && Number.isInteger(length) && length > 0 && length <= MOST_STOCK_BYTES && response.body) {
        return { body: response.body, length, range: part };
      }
      await response.body?.cancel();
      return null;
    }
  } catch {
    console.warn("a stock video could not be had");
  }
  return null;
}
