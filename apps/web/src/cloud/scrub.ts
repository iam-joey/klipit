/**
 * An address with nothing in it that names a person or a video. Another host's is cut to the host: the storage's paths name the account and
 * the file. The site's own loses the query (one-time tokens), the fragment, and the ids of videos and uploads.
 */
export function cleanAddress(url: string): string {
  const bare = url.split(/[?#]/)[0];
  if (!URL.canParse(bare, location.origin)) return "";
  const { origin } = new URL(bare, location.origin);
  return origin === location.origin ? bare.replace(/\/(jobs|uploads)\/(?!estimate$)[^/]+/, "/$1/:id") : origin;
}
