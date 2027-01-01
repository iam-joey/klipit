/**
 * An address with nothing in it that names a person or a video. Another host's is cut to the host: the storage's paths name the account and
 * the file. The site's own loses the query (one-time tokens), the fragment, and the ids of videos, uploads, edits and scripts: the editor's address is given as its route.
 */
export function cleanAddress(url: string): string {
  const bare = url.split(/[?#]/)[0];
  if (!URL.canParse(bare, location.origin)) return "";
  const { origin } = new URL(bare, location.origin);
  if (origin !== location.origin) return origin;
  return bare
    .replace(/\/(jobs|uploads|edits|posts)\/(?!estimate$)[^/]+/, "/$1/:id")
    .replace(/\/social\/accounts\/[^/]+/, "/social/accounts/:id")
    .replace(/\/(faceless\/scripts|faceless)\/(?!scripts$|videos$)[^/]+/, "/$1/:id")
    .replace(/\/edit\/.*/, "/edit/:jobId/:clip");
}

// The same rules as apps/api/src/scrub.ts, for text the website sends away. Too much is taken out rather than too little.
const FILE_NAME = /[^\n:="`/\\{}<>|]*?[^\s:="`/\\{}<>|]\.(?:mp4|mov|webm|mkv|avi|m4v|mp3|m4a|wav|aac|flac|jpe?g|png|gif|heic|srt|vtt|txt|json|pdf|zip)\b/giu;

const PATTERNS: [RegExp, (...found: string[]) => string][] = [
  // A link keeps only its host.
  [/\b([a-z][a-z0-9+.-]*):\/\/(?:[^\s"'`<>/?#@]*@)?([^\s"'`<>/?#]*)[^\s"'`<>]*/gi, (_all, scheme, host) => `${scheme}://${host}`],
  [/[^\s"'`<>(),;:=[\]{}@]{1,64}(?:@|%40)[^\s"'`<>(),;:=[\]{}%@]{1,255}\.\p{L}{2,}/gu, () => "[email]"],
  [/\bBearer\s+[^\s,;"']+/gi, () => "Bearer [redacted]"],
  [/\b(authorization|cookie|password|token|api[_-]?key|signature|sig|x-amz-[a-z-]+)(["']?\s*[=:]\s*)(?!Bearer )[^\s,;&"']+/gi, (_all, name, is) => `${name}${is}[redacted]`],
  // What is quoted is often what was typed. A plain name of one word (a property) is left, as it says where.
  [/(?<![\p{L}\p{N}])(["'`])((?:(?!\1)[^\n])*)\1/gu, (all, quote, inside) => (/^[A-Za-z_$][\w$]{0,30}$/.test(inside) ? all : `${quote}…${quote}`)],
  [FILE_NAME, () => "[file]"],
  [/[A-Za-z0-9_-]{40,}/g, (all) => (/\d/.test(all) ? "[token]" : all)],
];

/** An error's message with addresses, links, secrets and file names taken out. */
export function cleanText(text: string): string {
  return PATTERNS.reduce((out, [pattern, put]) => out.replace(pattern, put), text.slice(0, 2000)).slice(0, 500);
}
